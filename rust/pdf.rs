//! Book → print PDF. Every photo is its own placed image, colour blocks and words are vector shapes (words become
//! outlines, so no print shop needs the fonts), and each page carries TrimBox and BleedBox.
use crate::{config::*, drive, geometry::*, jobs::Job, photos::{self, Item}};
use anyhow::{bail, Context, Result};
use futures_util::{stream, StreamExt};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect as PdfRect, Ref, TextStr};
use rustybuzz::{ttf_parser::{GlyphId, OutlineBuilder}, Face, UnicodeBuffer};
use serde_json::{json, Value};
use std::{collections::{BTreeMap, BTreeSet, HashMap}, path::PathBuf};

const K: f64 = 72.0 / 25.4;

#[derive(rust_embed::RustEmbed)]
#[folder = "fonts/"]
pub struct Fonts;

pub fn font_file(name: &str) -> &'static str {
    #[derive(serde::Deserialize)] struct F { name: String, file: String }
    #[derive(serde::Deserialize)] struct L { fonts: Vec<F> }
    static L_: std::sync::LazyLock<Vec<F>> = std::sync::LazyLock::new(|| serde_json::from_str::<L>(include_str!("../shared/looks.json")).expect("looks.json").fonts);
    L_.iter().find(|f| f.name == name).map_or("Inter.ttf", |f| f.file.as_str())
}

fn rgb(hex: &str) -> [f32; 3] {
    let h = hex.trim_start_matches('#');
    let v = if h.len() == 6 { u32::from_str_radix(h, 16).unwrap_or(0xffffff) } else { 0xffffff };
    [(v >> 16 & 255) as f32 / 255.0, (v >> 8 & 255) as f32 / 255.0, (v & 255) as f32 / 255.0]
}
fn set_fill(c: &mut Content, hex: &str) { let [r, g, b] = rgb(hex); c.set_fill_rgb(r, g, b); }

struct Pen<'a> { c: &'a mut Content, x: f64, y: f64, k: f64, at: (f64, f64), any: bool }
impl Pen<'_> {
    fn p(&self, x: f64, y: f64) -> (f32, f32) { ((self.x + x * self.k) as f32, (self.y + y * self.k) as f32) }
}
impl OutlineBuilder for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) { let p = self.p(x as f64, y as f64); self.c.move_to(p.0, p.1); self.at = (x as f64, y as f64); self.any = true; }
    fn line_to(&mut self, x: f32, y: f32) { let p = self.p(x as f64, y as f64); self.c.line_to(p.0, p.1); self.at = (x as f64, y as f64); }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x0, y0), (x1, y1, x, y)) = (self.at, (x1 as f64, y1 as f64, x as f64, y as f64));
        self.curve(x0 + (x1 - x0) * 2.0 / 3.0, y0 + (y1 - y0) * 2.0 / 3.0, x + (x1 - x) * 2.0 / 3.0, y + (y1 - y) * 2.0 / 3.0, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) { self.curve(x1 as f64, y1 as f64, x2 as f64, y2 as f64, x as f64, y as f64); }
    fn close(&mut self) { self.c.close_path(); }
}
impl Pen<'_> {
    fn curve(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) {
        let (a, b, c) = (self.p(x1, y1), self.p(x2, y2), self.p(x, y));
        self.c.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1);
        self.at = (x, y);
    }
}

/// Same box model as the editor's CSS: lines of `size × lh`, glyphs centred in each by the font's ascent/descent.
fn draw_text(c: &mut Content, t: &Text, size: &Size, bleed: f64) -> Result<()> {
    if t.text.trim().is_empty() { return Ok(()); }
    let data = Fonts::get(font_file(&t.font)).context("font")?.data;
    let face = Face::from_slice(&data, 0).context("font")?;
    let em = t.size * size.h * K;
    let k = em / face.units_per_em() as f64;
    let line = em * t.lh;
    let runs: Vec<_> = t.text.split('\n').map(|l| {
        let mut b = UnicodeBuffer::new();
        b.push_str(l);
        let g = rustybuzz::shape(&face, &[], b);
        let w: f64 = g.glyph_positions().iter().map(|p| p.x_advance as f64).sum::<f64>() * k;
        (g, w)
    }).collect();
    let full_w = runs.iter().map(|r| r.1).fold(0.0, f64::max);
    let full_h = line * runs.len() as f64;
    let pad = if t.bg.is_some() { em * 0.22 } else { 0.0 };
    let shift = |w: f64| match t.align.as_str() { "left" => 0.0, "right" => -w, _ => -w / 2.0 };
    let (sin, cos) = (-t.rot.to_radians()).sin_cos();
    c.save_state();
    c.transform([cos as f32, sin as f32, -sin as f32, cos as f32, ((bleed + t.x * size.w) * K) as f32, ((bleed + (1.0 - t.y) * size.h) * K) as f32]);
    if let Some(bg) = &t.bg {
        set_fill(c, bg);
        let left = match t.align.as_str() { "left" => 0.0, "right" => -(full_w + 2.0 * pad), _ => -full_w / 2.0 - pad };
        c.rect(left as f32, (-full_h / 2.0) as f32, (full_w + 2.0 * pad) as f32, full_h as f32).fill_nonzero();
    }
    set_fill(c, &t.color);
    let inset = match t.align.as_str() { "left" => pad, "right" => -pad, _ => 0.0 };
    let (asc, desc) = (face.ascender() as f64 * k, -face.descender() as f64 * k);
    for (i, (g, w)) in runs.iter().enumerate() {
        let base = full_h / 2.0 - line * i as f64 - (line - (asc + desc)) / 2.0 - asc;
        let mut x = shift(*w) + inset;
        let mut any = false;
        for (gi, p) in g.glyph_infos().iter().zip(g.glyph_positions()) {
            let mut pen = Pen { c, x: x + p.x_offset as f64 * k, y: base + p.y_offset as f64 * k, k, at: (0.0, 0.0), any: false };
            face.outline_glyph(GlyphId(gi.glyph_id as u16), &mut pen);
            any |= pen.any;
            x += p.x_advance as f64 * k;
        }
        if any { c.fill_nonzero(); }
    }
    c.restore_state();
    Ok(())
}

struct Placed { page: usize, slot: usize, at: Rect, clip: Option<Rect>, w: u32, h: u32, jpeg: Vec<u8>, icc: Option<Vec<u8>>, warn: Option<String> }

fn default_dpi() -> f64 { 300.0 }
#[derive(serde::Deserialize)]
pub struct Opts {
    #[serde(default)]
    quality: String,
    #[serde(default)]
    mode: String,
    #[serde(default)]
    dest: String,
    dpi: Option<f64>,
    pages: Option<Vec<usize>>,
}

pub async fn export(book: Book, o: Opts, job: Job) -> Result<Value> {
    let preview = o.quality == "preview";
    let dpi = if preview { 110.0 } else { o.dpi.unwrap_or_else(default_dpi).clamp(72.0, 600.0) };
    let mask = o.mode == "mask";
    let idx: Vec<usize> = o.pages.filter(|p| !p.is_empty()).unwrap_or_else(|| (0..book.pages.len()).collect());
    let idx: Vec<usize> = idx.into_iter().filter(|i| *i < book.pages.len()).collect();
    if idx.is_empty() { bail!("No pages to export"); }
    let mut warnings: Vec<String> = vec![];

    // 1. Get every photo onto this Mac. A preview only needs the small versions.
    let mut slots = vec![];
    for (n, &pi) in idx.iter().enumerate() {
        let p = &book.pages[pi];
        for (si, f) in page_frames(&book.size, book.bleed, &book.defaults, p).into_iter().enumerate() {
            if let Some(s) = p.slots.get(si).filter(|s| s.photo.is_some()) { slots.push((n, si, f.r, s.clone())); }
        }
    }
    let used: BTreeSet<String> = slots.iter().filter_map(|s| s.3.photo.clone()).collect();
    let remote = used.iter().filter(|id| book.photos.get(*id).is_some_and(|p| p.kind == "drive")).count();
    job.start(used.len() + slots.len() + 1, if remote > 0 && !preview { "Getting originals from Google Drive" } else { "Getting photos ready" });
    let got: Vec<(String, Result<PathBuf>)> = stream::iter(used.into_iter().map(|id| {
        let (photo, job) = (book.photos.get(&id).cloned(), job.clone());
        async move {
            let r = async {
                let p = photo.context("not in this book any more")?;
                if preview {
                    let it = Item { id: p.id, kind: p.kind, name: p.name, folder: String::new(), path: p.path, drive_id: p.drive_id, mtime: 0.0, dated: false, bytes: 0, px: None };
                    it.thumb(1600).await
                } else if let Some(d) = p.drive_id.filter(|_| p.kind == "drive") { drive::original(&d).await }
                else { let f = PathBuf::from(p.path.unwrap_or_default()); if f.exists() { Ok(f) } else { bail!("missing: {}", f.display()) } }
            }.await;
            job.tick("");
            (id, r)
        }
    })).buffer_unordered(6).collect().await;
    let mut files: HashMap<String, PathBuf> = HashMap::new();
    for (id, r) in got {
        match r { Ok(f) => { files.insert(id, f); } Err(e) => warnings.push(format!("{}: {e:#}", book.photos.get(&id).map_or(id.as_str(), |p| p.name.as_str()))) }
    }

    // 2. Crop and scale, a few photos at a time.
    let done: Vec<Result<Option<Placed>>> = stream::iter(slots.into_iter().map(|(page, slot, frame, s)| {
        let id = s.photo.clone().unwrap_or_default();
        let (file, job) = (files.get(&id).cloned(), job.clone());
        let name = book.photos.get(&id).map(|p| p.name.clone()).unwrap_or_default();
        let guide = book.photos.get(&id).and_then(|p| p.drive_id.as_deref()).filter(|d| drive::good_id(d)).map(drive::guide);
        let total = idx.len();
        async move {
            let Some(file) = file else { job.tick(""); return Ok(None) };
            let label = name.clone();
            let r = photos::heavy(move || {
                let photos::Pic { mut img, icc } = photos::open(&file)?;
                if let Some(g) = guide.filter(|g| g.exists()) { let t = photos::way_round(&img, &photos::open(&g)?.img); img = photos::turn(img, t); }
                img = photos::turn(img, s.turn % 4);
                let (iw, ih) = (img.width() as f64, img.height() as f64);
                let Some((vis, crop)) = visible_part(&frame, iw / ih, &s) else { return Ok(None) };
                let (at, clip, crop) = if mask { (photo_rect(&frame, iw / ih, &s), Some(frame), Rect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }) } else { (vis, None, crop) };
                let (cw, ch) = (crop.w * iw, crop.h * ih);
                let k = ((at.w / 25.4 * dpi) / cw).min(1.0);
                let (w, h) = ((cw * k).round().max(1.0) as u32, (ch * k).round().max(1.0) as u32);
                let small = photos::resize(img, (crop.x * iw, crop.y * ih, cw, ch), w, h)?;
                let eff = cw / (at.w / 25.4);
                let warn = (eff < 150.0 && !preview).then(|| format!("Page {}: {name} prints at about {eff:.0} DPI, so it may look soft", page + 1));
                Ok(Some(Placed { page, slot, at, clip, w, h, jpeg: photos::jpeg(&small, if preview { 74 } else { 91 }, None, !preview)?, icc, warn }))
            }).await;
            job.tick(&format!("Page {} of {total}", page + 1));
            r.with_context(|| label)
        }
    })).buffer_unordered(8).collect().await;
    let mut placed: Vec<Placed> = vec![];
    for r in done { match r { Ok(Some(p)) => placed.push(p), Ok(None) => {}, Err(e) => warnings.push(format!("{e:#}")) } }
    placed.sort_by_key(|p| (p.page, p.slot));
    warnings.extend(placed.iter_mut().filter_map(|p| p.warn.take()));

    // 3. Write the file.
    job.detail("Writing PDF");
    let label = if preview { "Preview" } else { "Print" };
    let safe = |s: &str| s.chars().map(|c| if "/\\:*?\"<>|\n".contains(c) { '-' } else { c }).collect::<String>().trim().to_string();
    let name = format!("{} — {label} {}.pdf", safe(&book.name), chrono::Local::now().format("%Y-%m-%d %H.%M.%S"));
    let dir = if o.dest == "drive" { drive_mount().context("Google Drive for desktop isn’t running on this Mac")?.join("Photo Books").join(safe(&book.name)) } else { BOOKS.join(&book.id).join("exports") };
    let file = dir.join(&name);
    let (count, out) = (idx.len(), file.clone());
    let bytes = tokio::task::spawn_blocking(move || -> Result<usize> {
        let data = write(&book, &idx, &placed)?;
        std::fs::create_dir_all(&dir)?;
        photos::write_atomic(&out, &data)?;
        Ok(data.len())
    }).await??;
    job.tick("Done");
    Ok(json!({ "file": file, "name": name, "bytes": bytes, "pages": count, "warnings": warnings }))
}

fn write(book: &Book, idx: &[usize], placed: &[Placed]) -> Result<Vec<u8>> {
    let mut pdf = Pdf::new();
    let mut n = 0;
    let mut next = || { n += 1; Ref::new(n) };
    let (cat, tree, meta) = (next(), next(), next());
    let ids: Vec<(Ref, Ref)> = idx.iter().map(|_| (next(), next())).collect();
    pdf.catalog(cat).pages(tree);
    pdf.pages(tree).kids(ids.iter().map(|i| i.0)).count(ids.len() as i32);
    pdf.document_info(meta).title(TextStr(&book.name)).creator(TextStr("Folio"));

    let b = book.bleed;
    let (pw, ph) = ((book.size.w + 2.0 * b) * K, (book.size.h + 2.0 * b) * K);
    let full = PdfRect::new(0.0, 0.0, pw as f32, ph as f32);
    let trim = PdfRect::new((b * K) as f32, (b * K) as f32, ((book.size.w + b) * K) as f32, ((book.size.h + b) * K) as f32);
    // PDF's y goes up from the bottom of the bleed.
    let bx = |r: &Rect| [((r.x + b) * K) as f32, ((book.size.h + b - r.y - r.h) * K) as f32, (r.w * K) as f32, (r.h * K) as f32];

    let mut profiles: BTreeMap<&[u8], Ref> = BTreeMap::new();
    for icc in placed.iter().filter_map(|p| p.icc.as_deref()) {
        if !profiles.contains_key(icc) {
            let r = next();
            pdf.icc_profile(r, icc).n(3);
            profiles.insert(icc, r);
        }
    }
    for (i, (&pi, &(page_id, content_id))) in idx.iter().zip(&ids).enumerate() {
        let page = &book.pages[pi];
        let st = page_style(&book.size, &book.defaults, page);
        let mut c = Content::new();
        let area = |c: &mut Content, r: [f32; 4], col: &str| { set_fill(c, col); c.rect(r[0], r[1], r[2], r[3]).fill_nonzero(); };
        area(&mut c, [-2.0, -2.0, pw as f32 + 4.0, ph as f32 + 4.0], &st.background);
        let blocks = |c: &mut Content| for k in &page.blocks { area(c, bx(&block_rect(&book.size, b, k)), &k.color); };
        if let Some(m) = &st.mat {
            for f in page_frames(&book.size, b, &book.defaults, page) { if let Some(r) = f.mat { area(&mut c, bx(&r), &m.color); } }
        }
        let mut images = vec![];
        for p in placed.iter().filter(|p| p.page == i) {
            let id = next();
            let name = format!("Im{}", p.slot);
            let mut x = pdf.image_xobject(id, &p.jpeg);
            x.filter(Filter::DctDecode); x.width(p.w as i32).height(p.h as i32).bits_per_component(8);
            match p.icc.as_deref().and_then(|i| profiles.get(i)) { Some(r) => x.color_space().icc_based(*r), None => x.color_space().device_rgb() };
            x.finish();
            c.save_state();
            if let Some(cl) = &p.clip { let r = bx(cl); c.rect(r[0], r[1], r[2], r[3]).clip_nonzero().end_path(); }
            let r = bx(&p.at);
            c.transform([r[2], 0.0, 0.0, r[3], r[0], r[1]]).x_object(Name(name.as_bytes()));
            c.restore_state();
            images.push((name, id));
        }
        blocks(&mut c);
        for t in &page.texts { draw_text(&mut c, t, &book.size, b)?; }
        pdf.stream(content_id, &c.finish());
        let mut pg = pdf.page(page_id);
        pg.parent(tree).media_box(full).bleed_box(full).trim_box(trim).contents(content_id);
        let mut res = pg.resources();
        let mut xo = res.x_objects();
        for (name, id) in &images { xo.pair(Name(name.as_bytes()), *id); }
    }
    Ok(pdf.finish())
}
