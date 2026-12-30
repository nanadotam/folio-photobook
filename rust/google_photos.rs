//! Google Photos, through its Picker: you sign in, choose photos in Google's own window, and those are copied to this
//! Mac. Google Photos has no API-key access, so this needs an OAuth client (GOOGLE_OAUTH_CLIENT_ID / _SECRET) that
//! allows http://localhost:4848/api/google-photos/callback. The sign-in is used once and never saved.
use crate::{config::*, jobs::Job, photos};
use anyhow::{bail, Context, Result};
use futures_util::{stream, StreamExt};
use serde_json::{json, Value};
use std::{fs, io::Read, path::Path, sync::{LazyLock, Mutex}, time::{Duration, Instant, SystemTime}};
use tokio::{io::AsyncWriteExt, sync::oneshot};

const API: &str = "https://photospicker.googleapis.com/v1";
const SCOPE: &str = "https://www.googleapis.com/auth/photospicker.mediaitems.readonly";
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder().local_address(std::net::IpAddr::from([0u8,0,0,0])).connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(60)).build().unwrap()
});

struct Session { token: String, id: String, every: Duration, until: Instant }
struct Waiting { state: String, verifier: String, tx: oneshot::Sender<Result<Session>> }
/// One sign-in at a time; starting another cancels the last.
static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);

pub fn configured() -> bool { client().is_some() }
fn client() -> Option<(String, String)> { secret("GOOGLE_OAUTH_CLIENT_ID").zip(secret("GOOGLE_OAUTH_CLIENT_SECRET")) }
fn redirect() -> String { format!("http://localhost:{}/api/google-photos/callback", port()) }

fn random() -> Result<String> {
    let mut b = [0u8; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}
/// base64url(SHA-256(verifier)): lets Google check that whoever finishes the sign-in is who started it.
fn challenge(verifier: &str) -> String {
    use sha2::{Digest, Sha256};
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let d = Sha256::digest(verifier.as_bytes());
    d.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..=c.len()).map(move |i| A[(n >> (18 - 6 * i) & 63) as usize] as char)
    }).collect()
}

pub struct Ticket(oneshot::Receiver<Result<Session>>);

/// The Google page to open, and a ticket for the job that waits for the photos.
pub fn begin() -> Result<(String, Ticket)> {
    let (id, _) = client().context("Google Photos isn’t set up: add GOOGLE_OAUTH_CLIENT_ID and GOOGLE_OAUTH_CLIENT_SECRET to .env.local")?;
    let (state, verifier) = (random()?, random()?);
    let url = reqwest::Url::parse_with_params("https://accounts.google.com/o/oauth2/v2/auth", &[
        ("client_id", id.as_str()), ("redirect_uri", &redirect()), ("response_type", "code"), ("scope", SCOPE), ("state", &state),
        ("code_challenge", &challenge(&verifier)), ("code_challenge_method", "S256"), ("access_type", "online"), ("prompt", "select_account"),
    ])?;
    let (tx, rx) = oneshot::channel();
    *WAITING.lock().unwrap() = Some(Waiting { state, verifier, tx });
    Ok((url.into(), Ticket(rx)))
}

/// Google sends the browser back here. Returns where to send it next: the photo picker.
pub async fn callback(state: &str, code: Option<&str>) -> Result<String> {
    // Only the sign-in this app started counts, and only once.
    let w = { let mut g = WAITING.lock().unwrap(); if g.as_ref().is_some_and(|w| w.state == state) { g.take() } else { None } }
        .context("That sign-in has expired. Start again from Folio.")?;
    let r = async {
        let code = code.context("Google sign-in was cancelled")?;
        let (id, secret) = client().context("Google Photos isn’t set up")?;
        let t: Value = HTTP.post("https://oauth2.googleapis.com/token").form(&[("code", code), ("client_id", &id), ("client_secret", &secret),
            ("redirect_uri", &redirect()), ("grant_type", "authorization_code"), ("code_verifier", &w.verifier)]).send().await?.json().await?;
        let Some(token) = t["access_token"].as_str() else { bail!("Google sign-in failed: {}", t["error_description"].as_str().or(t["error"].as_str()).unwrap_or("no reason given")) };
        let s = answer(HTTP.post(format!("{API}/sessions")).bearer_auth(token).json(&json!({}))).await?;
        let secs = |v: &Value, or: f64| Duration::from_secs_f64(v.as_str().and_then(|s| s.trim_end_matches('s').parse::<f64>().ok()).unwrap_or(or).clamp(1.0, 3600.0));
        let url = s["pickerUri"].as_str().context("Google Photos didn’t open a picker")?.to_string();
        Ok((Session { token: token.into(), id: s["id"].as_str().context("no session")?.into(), every: secs(&s["pollingConfig"]["pollInterval"], 5.0).min(Duration::from_secs(10)), until: Instant::now() + secs(&s["pollingConfig"]["timeoutIn"], 1800.0) }, url))
    }.await;
    match r {
        Ok((s, url)) => { let _ = w.tx.send(Ok(s)); Ok(format!("{url}/autoclose")) }
        Err(e) => { let m = format!("{e:#}"); let _ = w.tx.send(Err(e)); bail!(m) }
    }
}

async fn answer(r: reqwest::RequestBuilder) -> Result<Value> {
    let r = r.send().await?;
    let code = r.status();
    let v: Value = r.json().await.unwrap_or_default();
    if !code.is_success() { bail!("Google Photos said {code}: {}", v["error"]["message"].as_str().unwrap_or("")); }
    Ok(v)
}

/// Wait for the photos to be chosen, then copy them into a folder in Pictures.
pub async fn collect(t: Ticket, job: Job) -> Result<Value> {
    job.start(0, "Sign in and choose photos in the Google window");
    let s = match tokio::time::timeout(Duration::from_secs(600), t.0).await {
        Ok(Ok(s)) => s?,
        Ok(Err(_)) => bail!("Cancelled: a newer Google Photos sign-in was started"),
        Err(_) => bail!("Nobody signed in to Google Photos, so this stopped waiting"),
    };
    job.start(0, "Choose your photos, then press Done in the Google window");
    let session = format!("{API}/sessions/{}", s.id);
    loop {
        if Instant::now() > s.until { bail!("No photos were chosen in time"); }
        tokio::time::sleep(s.every).await;
        // A dropped connection while someone is choosing shouldn't lose their choice.
        match answer(HTTP.get(&session).bearer_auth(&s.token)).await {
            Ok(v) if v["mediaItemsSet"] == true => break,
            Ok(_) => {}
            Err(e) if e.to_string().contains("said 4") => return Err(e),
            Err(_) => {}
        }
    }
    let (mut items, mut page) = (vec![], String::new());
    loop {
        let mut q = vec![("sessionId", s.id.as_str()), ("pageSize", "100")];
        if !page.is_empty() { q.push(("pageToken", &page)); }
        let v = answer(HTTP.get(format!("{API}/mediaItems")).query(&q).bearer_auth(&s.token)).await?;
        items.extend(v["mediaItems"].as_array().cloned().unwrap_or_default());
        match v["nextPageToken"].as_str().filter(|t| !t.is_empty()) { Some(t) => page = t.into(), None => break }
    }
    let chosen = items.len();
    items.retain(|i| i["type"] == "PHOTO" || i["mediaFile"]["mimeType"].as_str().is_some_and(|m| m.starts_with("image/")));
    if items.is_empty() { bail!("{}", if chosen > 0 { "Those were all videos" } else { "No photos were chosen" }); }
    let videos = chosen - items.len();

    let name = format!("Google Photos {}", chrono::Local::now().format("%Y-%m-%d %H.%M.%S"));
    let dir = HOME.join("Pictures/Folio").join(&name);
    fs::create_dir_all(&dir)?;
    job.start(items.len(), "Copying photos to this Mac");
    let files = file_names(&items);
    let failed = stream::iter(items.iter().cloned().zip(files)).map(|(i, f): (Value, String)| {
        let (job, out, token) = (job.clone(), dir.join(&f), s.token.clone());
        async move {
            let mut r = Ok(());
            for wait in [0, 2, 6, 15, 30, 60, 90, 120] {
                tokio::time::sleep(Duration::from_secs(wait)).await;
                r = save(&i, &out, &token).await;
                if r.is_ok() { break; }
            }
            job.tick(&f);
            r.err().map(|e| eprintln!("{f}: {e:#}")).is_some() as usize
        }
    }).buffer_unordered(5).fold(0, |a, b| async move { a + b }).await;
    let _ = HTTP.delete(&session).bearer_auth(&s.token).send().await;
    if failed == items.len() { let _ = fs::remove_dir(&dir); bail!("None of the photos could be copied. Check the connection and try again."); }
    Ok(json!({ "type": "local", "path": dir, "name": name, "failed": failed, "videos": videos, "photos": photos::list_folder(&dir, false) }))
}

/// Safe, unique file names: phones reuse IMG_0001 and Google passes names through as they were.
fn file_names(items: &[Value]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    items.iter().map(|i| {
        let ext = match i["mediaFile"]["mimeType"].as_str().unwrap_or("") { "image/heic" | "image/heif" => "heic", "image/png" => "png", "image/webp" => "webp", "image/gif" => "gif", "image/avif" => "avif", "image/tiff" => "tiff", _ => "jpg" };
        let raw = i["mediaFile"]["filename"].as_str().unwrap_or("photo");
        let safe: String = raw.chars().map(|c| if c.is_control() || "/\\:".contains(c) { '-' } else { c }).collect();
        let safe = safe.trim_start_matches('.').to_string();
        let (stem, ext) = if is_image(&safe) { safe.rsplit_once('.').map(|(a, b)| (a.to_string(), b.to_string())).unwrap() } else { (safe, ext.to_string()) };
        let stem: String = if stem.is_empty() { "photo".into() } else { stem.chars().take(80).collect() };
        (1..).map(|n| if n == 1 { format!("{stem}.{ext}") } else { format!("{stem}-{n}.{ext}") }).find(|n| seen.insert(n.to_lowercase())).unwrap()
    }).collect()
}

async fn save(i: &Value, out: &Path, token: &str) -> Result<()> {
    let base = i["mediaFile"]["baseUrl"].as_str().context("no address")?;
    let url = reqwest::Url::parse(&format!("{base}=d"))?; // =d: the original, with its details
    // The sign-in goes only to Google.
    if url.scheme() != "https" || !url.host_str().is_some_and(|h| h.ends_with(".googleusercontent.com") || h.ends_with(".google.com") || h.ends_with(".googleapis.com")) { bail!("unexpected address"); }
    let r = HTTP.get(url).bearer_auth(token).send().await.map_err(|e| e.without_url())?;
    if !r.status().is_success() { bail!("Google Photos said {}", r.status()); }
    let tmp = out.with_file_name(format!(".{}", out.file_name().unwrap().to_string_lossy()));
    let want = r.content_length();
    let (mut f, mut got, mut s) = (tokio::fs::File::create(&tmp).await?, 0u64, r.bytes_stream());
    while let Some(c) = s.next().await { let c = c.map_err(|e| e.without_url())?; got += c.len() as u64; f.write_all(&c).await?; }
    f.flush().await?;
    if want.is_some_and(|w| w != got) { bail!("cut short"); }
    // Date the file by when the photo was taken, for pictures with no date inside.
    if let Some(t) = i["createTime"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()) {
        let _ = f.into_std().await.set_modified(SystemTime::from(t));
    }
    fs::rename(&tmp, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn challenge_matches_the_standard() { // RFC 7636, appendix B
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }
    #[test]
    fn names_are_safe_and_unique() {
        let i = |n: &str, m: &str| json!({ "mediaFile": { "filename": n, "mimeType": m } });
        let n = file_names(&[i("IMG_1.HEIC", "image/heic"), i("img_1.heic", "image/heic"), i("../../x.jpg", "image/jpeg"), i("", "image/png"), i("noext", "image/webp")]);
        assert_eq!(n, ["IMG_1.HEIC", "img_1-2.heic", "-..-x.jpg", "photo.png", "noext.webp"]);
    }
}
