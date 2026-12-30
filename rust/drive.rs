//! Google Drive folders shared as "Anyone with the link". Listings and previews are kept on disk so a book opens
//! offline; originals download only when needed.
use crate::{config::*, photos::{self, Item, Px}};
use anyhow::{anyhow, bail, Context, Result};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::{fs, path::PathBuf, sync::LazyLock, time::Duration};
use tokio::io::AsyncWriteExt;

const API: &str = "https://www.googleapis.com/drive/v3";
static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder().local_address(std::net::IpAddr::from([0u8,0,0,0])).connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(60)).build().unwrap()
});

pub fn folder_id(input: &str) -> Option<String> {
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    let s = input.trim();
    for m in ["/folders/", "?id=", "&id="] {
        if let Some(i) = s.find(m) { return Some(s[i + m.len()..].chars().take_while(|c| ok(*c)).collect()); }
    }
    (s.len() >= 15 && s.chars().all(ok)).then(|| s.to_string())
}
pub fn good_id(id: &str) -> bool { !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') }

fn key() -> Result<&'static str> { DRIVE_KEY.as_deref().context("No GOOGLE_API_KEY in .env.local") }

async fn get(path: &str, q: &[(&str, &str)]) -> Result<Value> {
    let r = HTTP.get(format!("{API}/{path}")).query(&[("key", key()?), ("supportsAllDrives", "true"), ("includeItemsFromAllDrives", "true")])
        .query(q).send().await.map_err(|e| e.without_url())?;
    let code = r.status();
    if code == 404 { bail!("Folder not found. Is it shared as “Anyone with the link”?"); }
    if !code.is_success() { bail!("Google Drive said {code}"); }
    Ok(r.json().await?)
}

async fn fetch_list(root: &str) -> Result<Value> {
    let meta = get(&format!("files/{root}"), &[("fields", "id,name")]).await?;
    let mut out: Vec<Item> = vec![];
    let mut todo = vec![(root.to_string(), String::new(), 0)];
    while let Some((id, rel, depth)) = todo.pop() {
        let mut token = String::new();
        loop {
            let q = format!("'{id}' in parents and trashed = false and (mimeType contains 'image/' or mimeType = 'application/vnd.google-apps.folder')");
            let mut a = vec![("q", q.as_str()), ("pageSize", "1000"), ("orderBy", "name_natural"),
                ("fields", "nextPageToken,files(id,name,mimeType,size,modifiedTime,imageMediaMetadata(width,height,rotation,time))")];
            if !token.is_empty() { a.push(("pageToken", &token)); }
            let d = get("files", &a).await?;
            for f in d["files"].as_array().into_iter().flatten() {
                let (fid, name) = (f["id"].as_str().unwrap_or(""), f["name"].as_str().unwrap_or(""));
                if f["mimeType"] == "application/vnd.google-apps.folder" {
                    if depth < 5 { todo.push((fid.into(), if rel.is_empty() { name.into() } else { format!("{rel}/{name}") }, depth + 1)); }
                    continue;
                }
                let m = &f["imageMediaMetadata"];
                let turned = matches!(m["rotation"].as_i64(), Some(1 | 3));
                let px = m["width"].as_u64().zip(m["height"].as_u64()).map(|(w, h)| if turned { Px { w: h as u32, h: w as u32 } } else { Px { w: w as u32, h: h as u32 } });
                let taken = m["time"].as_str().and_then(|t| chrono::NaiveDateTime::parse_from_str(t, "%Y:%m:%d %H:%M:%S").ok()).map(|d| d.and_utc().timestamp_millis());
                let saved = f["modifiedTime"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map_or(0, |d| d.timestamp_millis());
                out.push(Item {
                    id: format!("d:{fid}"), kind: "drive".into(), name: name.into(), folder: rel.clone(), path: None, drive_id: Some(fid.into()),
                    mtime: taken.unwrap_or(saved) as f64, dated: taken.is_some(), bytes: f["size"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0), px,
                });
            }
            match d["nextPageToken"].as_str() { Some(t) => token = t.into(), None => break }
        }
    }
    Ok(json!({ "folderId": root, "name": meta["name"], "photos": out }))
}

/// Photos in a shared folder and its subfolders. Falls back to the last saved listing when offline.
pub async fn list(id: &str) -> Result<Value> {
    let file = CACHE.join("lists").join(format!("{id}.json"));
    match fetch_list(id).await {
        Ok(v) => { photos::write_atomic(&file, v.to_string().as_bytes())?; Ok(v) }
        Err(e) => {
            let mut v: Value = serde_json::from_slice(&fs::read(&file).map_err(|_| anyhow!("{e:#}"))?)?;
            v["offline"] = json!(true);
            v["error"] = json!(format!("{e:#}"));
            Ok(v)
        }
    }
}

pub fn original_path(id: &str) -> PathBuf { CACHE.join("drive").join(id) }
pub fn has_original(id: &str) -> bool { original_path(id).exists() }

pub async fn original(id: &str) -> Result<PathBuf> {
    if !good_id(id) { bail!("bad Drive id"); }
    photos::once(original_path(id), |out| async move {
        let mut last = anyhow!("download failed");
        for wait in [0, 2, 6] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            match download(id, &out).await { Ok(()) => return Ok(()), Err(e) => last = e }
        }
        Err(last)
    }).await
}
async fn download(id: &str, out: &PathBuf) -> Result<()> {
    let r = HTTP.get(format!("{API}/files/{id}")).query(&[("alt", "media"), ("supportsAllDrives", "true"), ("key", key()?)]).send().await.map_err(|e| e.without_url())?;
    if !r.status().is_success() { bail!("Google Drive said {}", r.status()); }
    let want = r.content_length();
    let tmp = out.with_extension("part");
    let mut f = tokio::fs::File::create(&tmp).await?;
    let mut got = 0u64;
    let mut s = r.bytes_stream();
    while let Some(c) = s.next().await { let c = c.map_err(|e| e.without_url())?; got += c.len() as u64; f.write_all(&c).await?; }
    f.flush().await?;
    if want.is_some_and(|w| w != got) { bail!("download was cut short"); }
    tokio::fs::rename(&tmp, out).await?;
    Ok(())
}

/// Preview from Google's thumbnail service (a small download), kept on disk.
pub async fn thumb(id: &str, size: u32) -> Result<PathBuf> {
    if !good_id(id) { bail!("bad Drive id"); }
    let name = |s: u32| CACHE.join("thumbs").join(format!("d-{id}-{s}.jpg"));
    // Small previews are always upright, larger ones not: check each large one against it.
    let guide = if size > SMALL { Some(Box::pin(thumb(id, SMALL)).await) } else { None };
    let r = photos::once(name(size), |out| async move {
        // Checked before it gets its final name, so a sideways preview is never seen or kept.
        let raw = out.with_extension("raw");
        fetch_thumb(id, size, &raw).await?;
        photos::heavy(move || {
            if let Some(Ok(g)) = &guide { photos::straighten(&raw, g)?; }
            Ok(fs::rename(&raw, &out)?)
        }).await
    }).await;
    // Offline: a preview saved at another size is better than a missing photo.
    r.or_else(|e| [1600, 1200, 800, 480, 360].map(name).into_iter().find(|f| f.exists()).ok_or(e))
}
const SMALL: u32 = 360;
pub fn guide(id: &str) -> PathBuf { CACHE.join("thumbs").join(format!("d-{id}-{SMALL}.jpg")) }

async fn fetch_thumb(id: &str, size: u32, out: &std::path::Path) -> Result<()> {
    if !has_original(id) {
        let mut lost = None;
        for wait in [0, 1, 3] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            match google_thumb(id, size).await {
                Ok(Some(b)) => return photos::write_atomic(out, &b),
                Ok(None) => { lost = None; break }
                Err(e) => lost = Some(e),
            }
        }
        if let Some(e) = lost { return Err(e); }
    }
    // Already downloaded, or Google has no preview for it: make our own.
    let (src, out) = (original(id).await?, out.to_path_buf());
    photos::heavy(move || photos::make_thumb(&src, &out, size)).await
}

async fn google_thumb(id: &str, size: u32) -> Result<Option<Vec<u8>>> {
    let r = HTTP.get("https://drive.google.com/thumbnail").query(&[("id", id), ("sz", &format!("w{size}-h{size}"))]).send().await.map_err(|e| e.without_url())?;
    let code = r.status();
    if code.is_server_error() || code == 429 { bail!("Google Drive said {code}"); }
    let image = r.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("image/"));
    if !code.is_success() || !image { return Ok(None); }
    Ok(Some(r.bytes().await.map_err(|e| e.without_url())?.to_vec()))
}
