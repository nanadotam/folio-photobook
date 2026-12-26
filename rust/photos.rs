//! Reading photos: folder listings, decoding, previews, and what the auto-builder needs to know about each picture.
use crate::{config::*, drive};
use anyhow::{anyhow, bail, Context, Result};
use fast_image_resize::{ResizeOptions, Resizer};
use image::{metadata::Orientation, DynamicImage, ImageDecoder, ImageReader, RgbImage};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io::{BufReader, Cursor, Read}, path::{Path, PathBuf}, process::Command, sync::{Arc, LazyLock}, time::UNIX_EPOCH};
use tokio::sync::{Mutex, Semaphore};

/// Decoding is the memory-hungry part (a 24 MP photo is ~72 MB), so only a few run at once.
pub static HEAVY: LazyLock<Semaphore> =
    LazyLock::new(|| Semaphore::new(std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 4)));

pub struct Pic { pub img: RgbImage, pub icc: Option<Vec<u8>> }

fn mtime_ms(p: &Path) -> i64 {
    fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64)
}

/// HEIC and AVIF start with an `ftyp` box. Checked by content: Drive downloads have no file extension.
fn needs_sips(p: &Path) -> bool {
    let mut b = [0u8; 12];
    fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b[4..8] == b"ftyp"
}

fn sips(src: &Path, out: &Path, max: Option<u32>) -> Result<()> {
    let tmp = out.with_extension(format!("{}.{:?}.part.jpg", std::process::id(), std::thread::current().id()));
    let mut c = Command::new("/usr/bin/sips");
    c.args(["-s", "format", "jpeg", "-s", "formatOptions", if max.is_some() { "88" } else { "96" }]);
    if let Some(m) = max { c.args(["-Z", &m.to_string()]); }
    let o = c.arg(src).arg("--out").arg(&tmp).output().context("sips")?;
    if !o.status.success() || !tmp.exists() { bail!("macOS could not read {}", src.display()); }
    fs::rename(&tmp, out)?;
    Ok(())
}

/// A JPEG/PNG/… path the decoder can read; HEIC is converted once, full size, into the cache.
fn decodable(p: &Path) -> Result<PathBuf> {
    if !needs_sips(p) { return Ok(p.to_path_buf()); }
    let out = CACHE.join("heic").join(format!("{}.jpg", hash(&format!("{}{}", p.display(), mtime_ms(p)))));
    if !out.exists() { sips(p, &out, None)?; }
    Ok(out)
}

fn decode(p: &Path) -> Result<Pic> {
    let rd = ImageReader::new(BufReader::new(fs::File::open(p)?)).with_guessed_format()?;
    let mut dec = rd.into_decoder().with_context(|| format!("Can’t read {}", p.display()))?;
    // Keep the photo's own colour profile (iPhones shoot Display P3) so colours don't go dull.
    let icc = dec.icc_profile().ok().flatten().filter(|c| c.len() > 128 && &c[16..20] == b"RGB ");
    let o = dec.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(dec)?;
    img.apply_orientation(o);
    Ok(Pic { img: img.into_rgb8(), icc })
}
pub fn open(p: &Path) -> Result<Pic> { decode(&decodable(p)?) }

/// Pixel size the right way up, from the file header where possible.
pub fn pixel_size(p: &Path) -> Result<(u32, u32)> {
    if needs_sips(p) {
        let o = Command::new("/usr/bin/sips").args(["-g", "pixelWidth", "-g", "pixelHeight", "-g", "orientation"]).arg(p).output()?;
        let s = String::from_utf8_lossy(&o.stdout).to_string();
        let g = |k: &str| s.lines().find_map(|l| l.trim().strip_prefix(k)?.trim_start_matches(':').trim().parse::<u32>().ok());
        return Ok((g("pixelWidth").context("size")?, g("pixelHeight").context("size")?));
    }
    let mut dec = ImageReader::new(BufReader::new(fs::File::open(p)?)).with_guessed_format()?.into_decoder()?;
    let (w, h) = dec.dimensions();
    let o = dec.orientation().unwrap_or(Orientation::NoTransforms).to_exif();
    Ok(if o >= 5 { (h, w) } else { (w, h) })
}

/// Crop (in pixels) and scale in one step.
pub fn resize(src: RgbImage, crop: (f64, f64, f64, f64), w: u32, h: u32) -> Result<RgbImage> {
    // Rounding can put a crop a hair past the edge, which the resizer refuses: keep it just inside.
    let (sw, sh) = (src.width() as f64, src.height() as f64);
    let (l, t) = (crop.0.clamp(0.0, sw - 1.0), crop.1.clamp(0.0, sh - 1.0));
    let crop = (l, t, crop.2.min(sw - l - 1e-6).max(0.5), crop.3.min(sh - t - 1e-6).max(0.5));
    let src = DynamicImage::ImageRgb8(src);
    let mut dst = DynamicImage::new_rgb8(w.max(1), h.max(1));
    Resizer::new().resize(&src, &mut dst, &ResizeOptions::new().crop(crop.0, crop.1, crop.2, crop.3))?;
    Ok(dst.into_rgb8())
}

pub fn jpeg(img: &RgbImage, q: u8, icc: Option<&[u8]>, full_chroma: bool) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut e = jpeg_encoder::Encoder::new(&mut out, q);
    e.set_sampling_factor(if full_chroma { jpeg_encoder::SamplingFactor::F_1_1 } else { jpeg_encoder::SamplingFactor::F_2_2 });
    e.set_optimized_huffman_tables(true);
    if let Some(p) = icc { e.add_icc_profile(p).map_err(|e| anyhow!("{e:?}"))?; }
    e.encode(img.as_raw(), img.width() as u16, img.height() as u16, jpeg_encoder::ColorType::Rgb).map_err(|e| anyhow!("{e:?}"))?;
    Ok(out)
}

pub fn write_atomic(out: &Path, data: &[u8]) -> Result<()> {
    let tmp = out.with_extension(format!("{}.{:?}.part", std::process::id(), std::thread::current().id()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, out)?;
    Ok(())
}

/// Make a JPEG preview, longest side `size`.
pub fn make_thumb(src: &Path, out: &Path, size: u32) -> Result<()> {
    if needs_sips(src) { return sips(src, out, Some(size)); }
    let Pic { img, icc } = decode(src)?;
    let (w, h) = img.dimensions();
    let k = (size as f64 / w.max(h) as f64).min(1.0);
    let small = resize(img, (0.0, 0.0, w as f64, h as f64), (w as f64 * k).round() as u32, (h as f64 * k).round() as u32)?;
    write_atomic(out, &jpeg(&small, 80, icc.as_deref(), false)?)
}

/// How to put `img` the way round of `guide`, a small picture known to be right: 0–3 quarter turns clockwise, plus 4
/// if it has to be mirrored first (selfies with "Mirror Front Camera" on). Google's larger previews ignore the
/// orientation of some iPhone photos; its small ones don't.
pub fn way_round(img: &RgbImage, guide: &RgbImage) -> u8 {
    use image::imageops::{resize as rs, FilterType::Triangle};
    let small = |i: &RgbImage| rs(&rs(i, 96, 96, Triangle), 24, 24, Triangle);
    let (a, g) = (small(img), small(guide));
    let (ar, gr) = (img.width() as f64 / img.height() as f64, guide.width() as f64 / guide.height() as f64);
    let diff = |i: &RgbImage| i.as_raw().iter().zip(g.as_raw()).map(|(x, y)| x.abs_diff(*y) as f64).sum::<f64>() / g.as_raw().len() as f64;
    let all: Vec<f64> = (0..8).map(|t| diff(&turn(a.clone(), t))).collect();
    // A turned shape rules an answer out; otherwise the picture has to match clearly better to be changed.
    let fits = |t: u8| ((if t % 2 == 1 { 1.0 / ar } else { ar }) / gr).ln().abs() < 0.12;
    let best = (0..8u8).filter(|t| fits(*t)).min_by(|x, y| all[*x as usize].total_cmp(&all[*y as usize])).unwrap_or(0);
    if best != 0 && (!fits(0) || all[best as usize] < all[0] * 0.6) { best } else { 0 }
}
pub fn turn(mut img: RgbImage, t: u8) -> RgbImage {
    if t & 4 != 0 { image::imageops::flip_horizontal_in_place(&mut img); }
    match t % 4 { 1 => image::imageops::rotate90(&img), 2 => image::imageops::rotate180(&img), 3 => image::imageops::rotate270(&img), _ => img }
}
/// Rewrite a preview the right way up if it doesn't match the small one.
pub fn straighten(file: &Path, guide: &Path) -> Result<()> {
    let p = decode(file)?;
    let t = way_round(&p.img, &decode(guide)?.img);
    if t != 0 { write_atomic(file, &jpeg(&turn(p.img, t), 86, p.icc.as_deref(), false)?)?; }
    Ok(())
}

/// One lock per output file, so two requests for the same preview do the work once.
static BUSY: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = LazyLock::new(Default::default);
pub async fn once<F, Fut>(out: PathBuf, work: F) -> Result<PathBuf>
where F: FnOnce(PathBuf) -> Fut, Fut: std::future::Future<Output = Result<()>> {
    if out.exists() { return Ok(out); }
    let lock = BUSY.lock().await.entry(out.clone()).or_default().clone();
    let r = {
        let _g = lock.lock().await;
        if out.exists() { Ok(()) } else { work(out.clone()).await }
    };
    BUSY.lock().await.remove(&out);
    r.map(|_| out)
}

pub async fn heavy<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let _p = HEAVY.acquire().await?;
    tokio::task::spawn_blocking(f).await?
}

pub async fn local_thumb(p: &Path, size: u32) -> Result<PathBuf> {
    if !p.exists() { bail!("Photo not found: {}", p.display()); }
    let out = CACHE.join("thumbs").join(format!("l-{}-{size}.jpg", hash(&format!("{}{}", p.display(), mtime_ms(p)))));
    let p = p.to_path_buf();
    once(out, |out| heavy(move || make_thumb(&p, &out, size))).await
}

/* ── listings ── */

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Px { pub w: u32, pub h: u32 }

/// A photo as the library panel sees it.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Item {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "driveId", default, skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<String>,
    #[serde(default)]
    pub mtime: f64,
    /// True when mtime is when the picture was taken, not when the file was saved.
    #[serde(default)]
    pub dated: bool,
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub px: Option<Px>,
}
impl Item {
    pub async fn thumb(&self, size: u32) -> Result<PathBuf> {
        match (&self.drive_id, &self.path) {
            (Some(d), _) if self.kind == "drive" => drive::thumb(d, size).await,
            (_, Some(p)) => local_thumb(Path::new(p), size).await,
            _ => bail!("{} has no file", self.name),
        }
    }
}
pub fn local_id(p: &Path) -> String { format!("l:{}", hash(&p.to_string_lossy())) }

/// "IMG_9" before "IMG_10".
fn natural(s: &str) -> Vec<(String, u64)> {
    let (mut out, mut num, mut txt) = (vec![], String::new(), String::new());
    for c in s.to_lowercase().chars() {
        if c.is_ascii_digit() { num.push(c); continue; }
        if !num.is_empty() { out.push((std::mem::take(&mut txt), num.parse().unwrap_or(u64::MAX))); num.clear(); }
        txt.push(c);
    }
    out.push((txt, num.parse().unwrap_or(0)));
    out
}

pub fn list_folder(root: &Path, recursive: bool) -> Vec<Item> {
    fn walk(root: &Path, dir: &Path, depth: u8, deep: bool, out: &mut Vec<Item>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut es: Vec<_> = rd.flatten().collect();
        es.sort_by_cached_key(|e| natural(&e.file_name().to_string_lossy()));
        for e in es {
            let name = e.file_name().to_string_lossy().to_string();
            if out.len() >= 8000 { return; }
            if name.starts_with('.') { continue; }
            let p = e.path();
            if p.is_dir() { if deep && depth < 6 { walk(root, &p, depth + 1, deep, out); } continue; }
            if !is_image(&name) { continue; }
            out.push(Item {
                id: local_id(&p), kind: "local".into(), name, path: Some(p.to_string_lossy().into()), drive_id: None,
                folder: dir.strip_prefix(root).unwrap_or(dir).to_string_lossy().into(),
                mtime: mtime_ms(&p) as f64, dated: false, bytes: e.metadata().map_or(0, |m| m.len()), px: None,
            });
        }
    }
    let mut out = vec![];
    walk(root, root, 0, recursive, &mut out);
    out
}

/* ── what the auto-builder looks at ── */

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Info {
    pub aspect: f64,
    pub px: Option<Px>,
    /// Date taken in ms, if the photo says so.
    pub taken: Option<i64>,
    /// Faces as [x, y, w, h], 0–1 from the top left.
    pub faces: Vec<[f64; 4]>,
    pub sharp: f64,
    pub hash: u64,
}

fn exif_date(p: &Path) -> Option<i64> {
    let ex = exif::Reader::new().read_from_container(&mut BufReader::new(fs::File::open(p).ok()?)).ok()?;
    let f = ex.get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)?;
    let s = f.display_value().to_string();
    chrono::NaiveDateTime::parse_from_str(s.trim_matches('"'), "%Y-%m-%d %H:%M:%S").ok().map(|d| d.and_utc().timestamp_millis())
}

fn look_at(thumb: &Path) -> Result<Info> {
    let bytes = fs::read(thumb)?;
    let img = ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?.decode()?;
    let g = img.to_luma8();
    let (w, h) = g.dimensions();
    // Sharpness: spread of the Laplacian. Difference hash: 8×8 left-to-right brightness steps.
    let (mut sum, mut sq, mut n) = (0f64, 0f64, 0f64);
    for y in 1..h.saturating_sub(1) { for x in 1..w.saturating_sub(1) {
        let p = |x: u32, y: u32| g.get_pixel(x, y)[0] as f64;
        let l = 4.0 * p(x, y) - p(x - 1, y) - p(x + 1, y) - p(x, y - 1) - p(x, y + 1);
        sum += l; sq += l * l; n += 1.0;
    }}
    let s = image::imageops::resize(&g, 9, 8, image::imageops::FilterType::Triangle);
    let mut hash = 0u64;
    for y in 0..8 { for x in 0..8 { hash = hash << 1 | (s.get_pixel(x, y)[0] > s.get_pixel(x + 1, y)[0]) as u64; } }
    Ok(Info {
        aspect: w as f64 / h as f64, px: None, taken: None, faces: crate::faces::find(&bytes),
        sharp: if n > 0.0 { sq / n - (sum / n).powi(2) } else { 0.0 }, hash,
    })
}

pub async fn info(it: &Item) -> Result<Info> {
    let key = hash(&format!("v3{}{}{}", it.id, it.mtime, it.bytes));
    let file = CACHE.join("info").join(format!("{key}.json"));
    if let Some(i) = fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()) { return Ok(i); }
    let thumb = it.thumb(800).await?;
    let it = it.clone();
    heavy(move || {
        let mut i = look_at(&thumb)?;
        i.px = it.px.clone();
        if let Some(p) = it.path.as_deref().filter(|_| it.kind == "local") {
            i.taken = exif_date(Path::new(p));
            i.px = pixel_size(Path::new(p)).ok().map(|(w, h)| Px { w, h });
        } else if it.dated { i.taken = Some(it.mtime as i64); }
        // Drive gives some sizes before rotation: trust the picture.
        if let Some(p) = i.px.as_mut().filter(|p| (p.w >= p.h) != (i.aspect >= 1.0)) { std::mem::swap(&mut p.w, &mut p.h); }
        write_atomic(&file, &serde_json::to_vec(&i)?)?;
        Ok(i)
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_crop_up_to_the_edge_works() {
        for n in 1..400 {
            let (w, h) = (37 + n % 61, 53 + n % 47);
            let x = n as f64 / 400.0;
            // The same sums the exporter does: focus point → offset → back to pixels.
            let (cx, cw) = ((x * 0.9) / 0.9, (1.0 - x) * 1.0);
            resize(RgbImage::new(w, h), (cx * w as f64, 0.0, cw * w as f64 + 1e-9, h as f64), 5, 5).unwrap();
        }
    }
    #[test]
    fn sideways_previews_are_turned_back() {
        let guide = RgbImage::from_fn(90, 120, |x, y| image::Rgb([(x * 2) as u8, (y * 2) as u8, if x > 45 && y < 30 { 255 } else { 0 }]));
        let big = image::imageops::resize(&guide, 900, 1200, image::imageops::FilterType::Triangle);
        for t in 0..8u8 {
            let bad = turn(big.clone(), t);
            let fixed = turn(bad.clone(), way_round(&bad, &guide));
            assert_eq!(fixed.dimensions(), big.dimensions(), "{t}");
            assert_eq!(way_round(&fixed, &guide), 0, "{t}");
            let off = fixed.as_raw().iter().zip(big.as_raw()).filter(|(a, b)| a != b).count();
            assert_eq!(off, 0, "orientation {t} wasn't undone");
        }
    }
    #[test]
    fn names_sort_the_way_people_count() {
        let mut v = vec!["IMG_10.jpg", "IMG_9.jpg", "a2", "a10"];
        v.sort_by_cached_key(|s| natural(s));
        assert_eq!(v, ["a2", "a10", "IMG_9.jpg", "IMG_10.jpg"]);
    }
}
