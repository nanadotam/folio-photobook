use std::{path::PathBuf, sync::LazyLock};

pub static HOME: LazyLock<PathBuf> = LazyLock::new(|| PathBuf::from(std::env::var("HOME").expect("HOME")));
/// Books: each is a folder with book.json, imported/ and exports/.
pub static BOOKS: LazyLock<PathBuf> =
    LazyLock::new(|| std::env::var("PHOTOBOOK_HOME").map(PathBuf::from).unwrap_or_else(|_| HOME.join("PhotoBooks")));
/// Previews, Drive downloads, HEIC conversions. Shared between books, safe to delete.
pub static CACHE: LazyLock<PathBuf> = LazyLock::new(|| {
    let c = BOOKS.join(".cache");
    for d in ["thumbs", "drive", "heic", "lists", "info"] { std::fs::create_dir_all(c.join(d)).expect("cache folder"); }
    c
});

/// GOOGLE_API_KEY from the environment, or from .env.local beside the project or in ~/PhotoBooks.
pub static DRIVE_KEY: LazyLock<Option<String>> = LazyLock::new(|| {
    if let Ok(k) = std::env::var("GOOGLE_API_KEY") { return Some(k); }
    [PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".env.local"), BOOKS.join(".env.local")].iter().find_map(|f| {
        std::fs::read_to_string(f).ok()?.lines()
            .find_map(|l| l.trim().strip_prefix("GOOGLE_API_KEY=").map(|v| v.trim_matches(['"', '\'', ' ']).to_string()))
    }).filter(|k| !k.is_empty())
});

/// Google Drive for desktop, if it is running: exports can be saved there without uploading anything ourselves.
pub fn drive_mount() -> Option<PathBuf> {
    let rd = std::fs::read_dir(HOME.join("Library/CloudStorage")).ok()?;
    rd.flatten().filter(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        n.starts_with("GoogleDrive-") && !n.contains('(')
    }).map(|e| e.path().join("My Drive")).find(|p| p.exists())
}

pub fn is_image(p: &str) -> bool {
    let ext = p.rsplit('.').next().unwrap_or("").to_lowercase();
    p.contains('.') && ["jpg", "jpeg", "png", "webp", "heic", "heif", "tif", "tiff", "avif", "gif"].contains(&ext.as_str())
}

pub fn hash(s: &str) -> String {
    use sha1::{Digest, Sha1};
    Sha1::digest(s.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}
