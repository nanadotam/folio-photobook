//! Folio: a photo book maker that runs on this Mac. One binary: it serves the editor, reads photos from folders and
//! shared Google Drive folders, lays books out, and writes print PDFs. It only listens on localhost.
mod auto; mod config; mod drive; mod faces; mod geometry; mod google_photos; mod jobs; mod pdf; mod photos;

use anyhow::{bail, Context, Result};
use axum::{body::Body, extract::{DefaultBodyLimit, Path as P, Query, Request}, http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri},
    middleware::{self, Next}, response::{sse::{Event, KeepAlive, Sse}, IntoResponse, Response}, routing::{get, post}, Json, Router};
use config::*;
use futures_util::{stream, Stream, StreamExt};
use photos::Item;
use serde_json::{json, Value};
use std::{collections::HashMap, convert::Infallible, fs, path::{Path, PathBuf}};
use tokio::io::AsyncWriteExt;

#[derive(rust_embed::RustEmbed)]
#[folder = "dist/"]
struct Ui;

struct Fail(StatusCode, String);
impl<E: Into<anyhow::Error>> From<E> for Fail { fn from(e: E) -> Self { Fail(StatusCode::INTERNAL_SERVER_ERROR, format!("{:#}", e.into())) } }
impl IntoResponse for Fail { fn into_response(self) -> Response { (self.0, Json(json!({ "error": self.1 }))).into_response() } }
fn bad(m: &str) -> Fail { Fail(StatusCode::BAD_REQUEST, m.into()) }
type Out = Result<Json<Value>, Fail>;
type Q = Query<HashMap<String, String>>;
fn ok(v: Value) -> Out { Ok(Json(v)) }
fn now() -> i64 { chrono::Utc::now().timestamp_millis() }

/* ── books ── */

fn book_dir(id: &str) -> Result<PathBuf> {
    if id.is_empty() || id.starts_with('.') || id.contains(['/', '\\']) { bail!("bad book id"); }
    Ok(BOOKS.join(id))
}
fn read_book(id: &str) -> Result<Value, Fail> {
    let b = fs::read(book_dir(id)?.join("book.json")).map_err(|_| Fail(StatusCode::NOT_FOUND, "That book isn’t here any more".into()))?;
    let mut v: Value = serde_json::from_slice(&b)?;
    v["id"] = json!(id);
    Ok(v)
}
fn save_book(id: &str, mut b: Value) -> Result<()> {
    let dir = book_dir(id)?;
    if !dir.exists() { bail!("That book isn’t here any more"); }
    // Refuse anything the exporter couldn't read back, rather than overwrite a good book with it.
    serde_json::from_value::<geometry::Book>(b.clone()).context("That isn’t a valid book")?;
    b["id"] = json!(id);
    b["updatedAt"] = json!(now());
    photos::write_atomic(&dir.join("book.json"), &serde_json::to_vec_pretty(&b)?)
}
fn slug(s: &str) -> String {
    let t: String = s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let t = t.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if t.is_empty() { "book".into() } else { t.chars().take(60).collect() }
}

async fn list_books() -> Out {
    let mut out = vec![];
    for e in fs::read_dir(&*BOOKS)?.flatten() {
        let id = e.file_name().to_string_lossy().to_string();
        if id.starts_with('.') { continue; }
        let Ok(b) = read_book(&id) else { continue };
        let first = &b["pages"][0];
        let used: HashMap<&str, &Value> = first["slots"].as_array().into_iter().flatten().filter_map(|s| s["photo"].as_str()).filter_map(|p| b["photos"].get(p).map(|v| (p, v))).collect();
        out.push(json!({ "id": id, "name": b["name"], "size": b["size"], "bleed": b["bleed"], "defaults": b["defaults"], "pages": b["pages"].as_array().map_or(0, |p| p.len()), "updatedAt": b["updatedAt"], "cover": first, "photos": used }));
    }
    out.sort_by_key(|b| -b["updatedAt"].as_i64().unwrap_or(0));
    ok(json!(out))
}
async fn create_book(Json(q): Json<Value>) -> Out {
    let name = q["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Untitled book");
    if q["size"]["w"].as_f64().zip(q["size"]["h"].as_f64()).is_none_or(|(w, h)| !(20.0..=2000.0).contains(&w) || !(20.0..=2000.0).contains(&h)) { return Err(bad("That page size won’t work")); }
    let base = slug(name);
    let id = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|i| !BOOKS.join(i).exists()).unwrap();
    fs::create_dir_all(BOOKS.join(&id).join("imported"))?;
    let page = json!({ "id": "first", "layout": "full-bleed", "slots": [{ "photo": null, "fit": "fill", "zoom": 1, "x": 0.5, "y": 0.5 }] });
    let b = json!({ "version": 2, "name": name, "size": q["size"], "bleed": q["bleed"].as_f64().unwrap_or(3.0), "defaults": { "margin": 12, "gap": 4, "background": "#ffffff" },
        "sources": q["sources"].as_array().cloned().unwrap_or_default(), "photos": {}, "pages": [page], "createdAt": now() });
    save_book(&id, b)?;
    Ok(Json(read_book(&id)?))
}
async fn get_book(P(id): P<String>) -> Out { Ok(Json(read_book(&id)?)) }
async fn put_book(P(id): P<String>, Json(b): Json<Value>) -> Out { save_book(&id, b)?; ok(json!({ "ok": true, "savedAt": now() })) }
/// Moved to .trash rather than deleted: a book is hours of work.
async fn delete_book(P(id): P<String>) -> Out {
    let trash = BOOKS.join(".trash");
    fs::create_dir_all(&trash)?;
    fs::rename(book_dir(&id)?, trash.join(format!("{id}-{}", now())))?;
    ok(json!({ "ok": true }))
}

/// Files dropped on the window: the browser can't say where they live, so they are copied into the book's folder.
async fn import(P(id): P<String>, h: HeaderMap, body: Body) -> Out {
    let raw = h.get("x-filename").and_then(|v| v.to_str().ok()).unwrap_or("photo.jpg");
    let name = percent_decode(raw);
    let name = Path::new(&name).file_name().and_then(|n| n.to_str()).unwrap_or("photo.jpg").to_string();
    if !is_image(&name) || name.starts_with('.') { return Err(bad("Not a photo")); }
    if !book_dir(&id)?.exists() { return Err(bad("That book isn’t here any more")); }
    let dir = book_dir(&id)?.join("imported");
    fs::create_dir_all(&dir)?;
    let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, "jpg"));
    // create_new settles the name even when two drops with the same name land together.
    let (mut f, file) = {
        let mut n = 1;
        loop {
            let p = dir.join(if n == 1 { name.clone() } else { format!("{stem}-{n}.{ext}") });
            match tokio::fs::OpenOptions::new().write(true).create_new(true).open(&p).await {
                Ok(f) => break (f, p),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => n += 1,
                Err(e) => return Err(e.into()),
            }
        }
    };
    let mut s = body.into_data_stream();
    while let Some(c) = s.next().await {
        let r = match c { Ok(c) => f.write_all(&c).await.map_err(anyhow::Error::from), Err(e) => Err(e.into()) };
        if let Err(e) = r { let _ = fs::remove_file(&file); return Err(e.into()); }
    }
    f.flush().await?;
    ok(json!({ "id": photos::local_id(&file), "type": "local", "path": file, "name": file.file_name().unwrap().to_string_lossy(), "folder": "", "mtime": now() }))
}
fn percent_decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        if b[i] == b'%' { if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) { out.push(v); i += 3; continue; } }
        out.push(b[i]); i += 1;
    }
    String::from_utf8_lossy(&out).into()
}

async fn exports(P(id): P<String>) -> Out {
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(book_dir(&id)?.join("exports")) {
        for e in rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pdf")) {
            let m = e.metadata()?;
            let at = m.modified()?.duration_since(std::time::UNIX_EPOCH)?.as_millis() as u64;
            out.push(json!({ "name": e.file_name().to_string_lossy(), "bytes": m.len(), "at": at, "file": e.path() }));
        }
    }
    out.sort_by_key(|e| std::cmp::Reverse(e["at"].as_u64()));
    ok(json!(out))
}
async fn export(P(id): P<String>, Json(o): Json<pdf::Opts>) -> Out {
    let b: geometry::Book = serde_json::from_value(read_book(&id)?)?;
    ok(jobs::spawn("export", format!("Exporting {}", b.name), move |job| pdf::export(b, o, job)))
}
async fn autobuild(Json(q): Json<auto::Req>) -> Out { ok(jobs::spawn("auto", "Building your book".into(), move |job| auto::build(q, job))) }

async fn download(Query(q): Q) -> Result<Response, Fail> {
    let gone = || Fail(StatusCode::NOT_FOUND, "File not found".into());
    let f = fs::canonicalize(q.get("file").ok_or_else(gone)?).map_err(|_| gone())?;
    let roots = [Some(BOOKS.clone()), drive_mount().map(|d| d.join("Photo Books"))];
    if f.extension().is_none_or(|e| e != "pdf") || !roots.iter().flatten().filter_map(|r| fs::canonicalize(r).ok()).any(|r| f.starts_with(r)) { return Err(gone()); }
    let name: String = f.file_name().unwrap().to_string_lossy().bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let how = if q.contains_key("view") { "inline" } else { "attachment" };
    let body = Body::from_stream(file_stream(&f).await?);
    Ok(([(header::CONTENT_TYPE, "application/pdf".to_string()), (header::CONTENT_DISPOSITION, format!("{how}; filename*=UTF-8''{name}"))], body).into_response())
}
async fn file_stream(f: &Path) -> Result<impl Stream<Item = std::io::Result<Vec<u8>>>> {
    use tokio::io::AsyncReadExt;
    let f = tokio::fs::File::open(f).await?;
    Ok(stream::unfold(f, |mut f| async move {
        let mut b = vec![0; 256 * 1024];
        match f.read(&mut b).await { Ok(0) => None, Ok(n) => { b.truncate(n); Some((Ok(b), f)) } Err(e) => Some((Err(e), f)) }
    }))
}

/* ── this Mac ── */

async fn local_list(Query(q): Q) -> Out {
    let dir = PathBuf::from(q.get("path").cloned().unwrap_or_default());
    if !dir.is_dir() { return Err(Fail(StatusCode::NOT_FOUND, format!("Folder not found: {}", dir.display()))); }
    let deep = q.get("recursive").is_none_or(|r| r != "0");
    let d = dir.clone();
    let list = tokio::task::spawn_blocking(move || photos::list_folder(&d, deep)).await?;
    ok(json!({ "path": dir, "name": dir.file_name().map(|n| n.to_string_lossy()), "photos": list }))
}
async fn pick_folder() -> Out {
    let o = tokio::process::Command::new("/usr/bin/osascript").args(["-e", "activate", "-e", "POSIX path of (choose folder with prompt \"Choose a folder of photos for your book\")"]).output().await?;
    let p = String::from_utf8_lossy(&o.stdout).trim().trim_end_matches('/').to_string();
    ok(json!({ "path": if o.status.success() && !p.is_empty() { json!(p) } else { Value::Null } }))
}
async fn meta(Query(q): Q) -> Out {
    let f = q.get("path").filter(|f| is_image(f)).cloned().ok_or_else(|| bad("Not a photo"))?;
    let (w, h) = tokio::task::spawn_blocking(move || photos::pixel_size(Path::new(&f))).await??;
    ok(json!({ "w": w, "h": h }))
}
async fn reveal(Json(q): Json<Value>) -> Out {
    let f = q["path"].as_str().ok_or_else(|| bad("No file"))?;
    tokio::process::Command::new("/usr/bin/open").arg("-R").arg(f).status().await?;
    ok(json!({ "ok": true }))
}

async fn thumb(Query(q): Q) -> Result<Response, Fail> {
    let s = q.get("s").and_then(|s| s.parse().ok()).unwrap_or(400u32).clamp(64, 2400);
    let f = if q.get("type").is_some_and(|t| t == "drive") { drive::thumb(q.get("id").map_or("", |s| s), s).await? } else {
        let p = q.get("path").filter(|p| is_image(p)).ok_or_else(|| bad("Not a photo"))?;
        photos::local_thumb(Path::new(p), s).await?
    };
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "private, max-age=604800")], tokio::fs::read(f).await?).into_response())
}

fn items(q: &Value) -> Result<Vec<Item>, Fail> { Ok(serde_json::from_value(q["items"].clone())?) }
/// Warm previews for a whole folder, so scrolling is instant and works offline afterwards.
async fn prefetch(Json(q): Json<Value>) -> Out {
    let list = items(&q)?;
    ok(jobs::spawn("prefetch", q["title"].as_str().unwrap_or("Preparing previews").into(), move |job| async move {
        job.start(list.len(), "");
        let bad = stream::iter(list).map(|it| { let job = job.clone(); async move { let r = it.thumb(360).await; job.tick(&it.name); r.is_err() as usize } }).buffer_unordered(8).fold(0, |a, b| async move { a + b }).await;
        Ok(json!({ "failed": bad }))
    }))
}

/* ── Google Drive ── */

async fn drive_list(Query(q): Q) -> Out {
    let id = q.get("folder").and_then(|f| drive::folder_id(f)).ok_or_else(|| bad("That doesn’t look like a Google Drive folder link"))?;
    ok(drive::list(&id).await?)
}
async fn drive_offline(Json(q): Json<Value>) -> Out {
    let ids: Vec<(String, String)> = items(&q)?.into_iter().filter_map(|i| Some((i.drive_id?, i.name))).filter(|i| !drive::has_original(&i.0)).collect();
    ok(jobs::spawn("download", q["title"].as_str().unwrap_or("Downloading originals").into(), move |job| async move {
        job.start(ids.len(), "");
        let n = ids.len();
        let bad = stream::iter(ids).map(|(id, name)| { let job = job.clone(); async move { let r = drive::original(&id).await; job.tick(&name); r.is_err() as usize } }).buffer_unordered(5).fold(0, |a, b| async move { a + b }).await;
        if bad > 0 { bail!("{bad} of {n} photos didn’t download. Run it again to retry just those."); }
        Ok(json!({ "downloaded": n }))
    }))
}

/* ── Google Photos ── */

async fn gp_start() -> Out {
    let (url, ticket) = google_photos::begin()?;
    let job = jobs::spawn("google-photos", "Google Photos".into(), move |job| google_photos::collect(ticket, job));
    ok(json!({ "url": url, "job": job["id"] }))
}
async fn gp_callback(Query(q): Q) -> Response {
    match google_photos::callback(q.get("state").map_or("", |s| s), q.get("code").map(|s| s.as_str())).await {
        Ok(url) => axum::response::Redirect::to(&url).into_response(),
        // Plain text, so nothing from the address can be run as a page.
        Err(e) => (StatusCode::BAD_REQUEST, format!("{e:#}\n\nYou can close this tab and go back to Folio.")).into_response(),
    }
}

async fn job_stream() -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // Subscribe before reading what's there, so nothing falls between the two.
    let rx = jobs::BUS.subscribe();
    let old: Vec<String> = jobs::JOBS.lock().unwrap().values().map(|j| j.to_string()).collect();
    let live = tokio_stream::wrappers::BroadcastStream::new(rx).filter_map(|m| async { m.ok() });
    Sse::new(stream::iter(old).chain(live).map(|m| Ok(Event::default().data(m)))).keep_alive(KeepAlive::default())
}

/* ── the editor itself ── */

async fn font(P(f): P<String>) -> Response {
    let mime = mime_guess::from_path(&f).first_or_octet_stream().to_string();
    let head = [(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "public, max-age=86400".into())];
    if let Some(d) = pdf::Fonts::get(&f) { return (head, d.data.into_owned()).into_response(); }
    let good = [".ttf", ".otf", ".woff", ".woff2"].iter().any(|e| f.to_lowercase().ends_with(e)) && !f.contains('/');
    match fs::read(HOME.join("Library/Fonts").join(&f)) { Ok(b) if good => (head, b).into_response(), _ => StatusCode::NOT_FOUND.into_response() }
}
async fn ui(uri: Uri) -> Response {
    let p = uri.path().trim_start_matches('/');
    if p.starts_with("api/") { return Fail(StatusCode::NOT_FOUND, "not found".into()).into_response(); }
    let (p, f) = match Ui::get(p) { Some(f) => (p, Some(f)), None => ("index.html", Ui::get("index.html")) };
    let Some(f) = f else { return (StatusCode::NOT_FOUND, "Run `npm run build`, then build Folio again.").into_response() };
    let cache = if p.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    ([(header::CONTENT_TYPE, mime_guess::from_path(p).first_or_octet_stream().to_string()), (header::CACHE_CONTROL, cache.into())], f.data.into_owned()).into_response()
}

/// This server can read photos and books, so only its own pages and the hosted editor may talk to it. The Host check
/// stops another site pointing its own name at 127.0.0.1.
const HOSTED: &str = "https://folio-photobook.vercel.app";
/// Google sends the browser here after signing in, so it has to accept a visit from outside. The one-time state protects it.
const GP_BACK: &str = "/api/google-photos/callback";
async fn guard(req: Request, next: Next) -> Response {
    let local = |h: &str| { let h = h.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(h, |x| x.0); h == "localhost" || h == "127.0.0.1" };
    let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let origin = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()).map(str::to_string);
    let cross = req.headers().get("sec-fetch-site").is_some_and(|v| v == "cross-site");
    let fine = match &origin { Some(o) => o == HOSTED || o.strip_prefix("http://").is_some_and(local), None => !cross || req.headers().get("sec-fetch-mode").is_some_and(|m| m == "navigate" || m == "no-cors") && req.headers().get(header::REFERER).and_then(|v| v.to_str().ok()).is_some_and(|r| r.starts_with(HOSTED)) };
    let page = !req.uri().path().starts_with("/api/") || (req.uri().path() == GP_BACK && req.method() == Method::GET);
    if !local(&host) || !(fine || page) { return Fail(StatusCode::FORBIDDEN, "not allowed".into()).into_response(); }
    let mut r = if req.method() == Method::OPTIONS { StatusCode::NO_CONTENT.into_response() } else { next.run(req).await };
    if let Some(o) = origin.filter(|_| fine).and_then(|o| HeaderValue::from_str(&o).ok()) {
        let h = r.headers_mut();
        h.insert("access-control-allow-origin", o);
        h.insert(header::VARY, HeaderValue::from_static("Origin"));
        h.insert("access-control-allow-private-network", HeaderValue::from_static("true"));
        h.insert("access-control-allow-headers", HeaderValue::from_static("Content-Type, x-filename"));
        h.insert("access-control-allow-methods", HeaderValue::from_static("GET, POST, PUT, DELETE"));
    }
    r
}

#[tokio::main]
async fn main() -> Result<()> {
    let _ = &*CACHE;
    let app = Router::new()
        .route("/api/health", get(|| async { Json(json!({ "ok": true, "engine": "rust", "booksDir": &*BOOKS, "driveKey": DRIVE_KEY.is_some(), "googlePhotos": google_photos::configured(), "driveMount": drive_mount() })) }))
        .route("/api/books", get(list_books).post(create_book))
        .route("/api/books/{id}", get(get_book).put(put_book).delete(delete_book))
        .route("/api/books/{id}/import", post(import))
        .route("/api/books/{id}/exports", get(exports))
        .route("/api/books/{id}/export", post(export))
        .route("/api/autobuild", post(autobuild))
        .route("/api/download", get(download))
        .route("/api/local/list", get(local_list))
        .route("/api/pick-folder", post(pick_folder))
        .route("/api/meta", get(meta))
        .route("/api/reveal", post(reveal))
        .route("/api/thumb", get(thumb))
        .route("/api/prefetch", post(prefetch))
        .route("/api/drive/list", get(drive_list))
        .route("/api/drive/offline", post(drive_offline))
        .route("/api/google-photos/start", post(gp_start))
        .route(GP_BACK, get(gp_callback))
        .route("/api/jobs/stream", get(job_stream))
        .route("/fonts/{file}", get(font))
        .fallback(ui)
        .layer(DefaultBodyLimit::disable())
        .layer(middleware::from_fn(guard));
    let port = port();
    let url = format!("http://localhost:{port}");
    let open = || if std::env::args().any(|a| a == "--open") { let _ = std::process::Command::new("/usr/bin/open").arg(&url).spawn(); };
    let l = match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => { println!("Something is already running at {url}"); open(); return Ok(()); }
        Err(e) => return Err(e.into()),
    };
    println!("\n  Folio is running → {url}\n  Books folder: {}\n", BOOKS.display());
    open();
    axum::serve(l, app).await?;
    Ok(())
}
