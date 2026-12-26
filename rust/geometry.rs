//! Port of shared/geometry.js: where frames and photos sit on a page, in millimetres from the top-left of the
//! trimmed page. The layout list itself is shared (layouts.json), and tests check both sides give the same numbers.
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::LazyLock};

#[derive(Deserialize, Clone, Debug)]
pub struct Node {
    split: Option<String>,
    #[serde(default)]
    parts: Vec<Part>,
    aspect: Option<f64>,
    #[serde(default)]
    empty: bool,
}
#[derive(Deserialize, Clone, Debug)]
struct Part { f: f64, node: Node }

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub gap_k: f64,
    pub tree: Node,
}
impl Layout {
    pub fn slots(&self) -> usize {
        fn n(t: &Node) -> usize {
            if t.split.is_some() { t.parts.iter().map(|p| n(&p.node)).sum() } else { !t.empty as usize }
        }
        n(&self.tree)
    }
}

pub static LAYOUTS: LazyLock<Vec<Layout>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../shared/layouts.json")).expect("layouts.json"));
pub fn layout(id: &str) -> &'static Layout { LAYOUTS.iter().find(|l| l.id == id).unwrap_or(&LAYOUTS[0]) }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Size { pub w: f64, pub h: f64 }
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Mat { pub color: String, pub side: f64, pub bottom: f64 }
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Defaults {
    pub margin: f64,
    pub gap: f64,
    pub background: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mat: Option<Mat>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Photo {
    pub id: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "driveId", default, skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<String>,
}

fn one() -> f64 { 1.0 }
fn half() -> f64 { 0.5 }
fn fill() -> String { "fill".into() }
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Slot {
    pub photo: Option<String>,
    #[serde(default = "fill")]
    pub fit: String,
    #[serde(default = "one")]
    pub zoom: f64,
    #[serde(default = "half")]
    pub x: f64,
    #[serde(default = "half")]
    pub y: f64,
    #[serde(default)]
    pub turn: u8,
}
impl Slot {
    pub fn of(photo: Option<String>) -> Self { Slot { photo, fit: fill(), zoom: 1.0, x: 0.5, y: 0.5, turn: 0 } }
}

fn centre() -> String { "center".into() }
fn lh() -> f64 { 1.2 }
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Text {
    #[serde(default)]
    pub id: String,
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub font: String,
    pub color: String,
    #[serde(default = "centre")]
    pub align: String,
    #[serde(default)]
    pub rot: f64,
    #[serde(default = "lh")]
    pub lh: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Block { pub x: f64, pub y: f64, pub w: f64, pub h: f64, pub color: String }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Page {
    #[serde(default)]
    pub id: String,
    pub layout: String,
    #[serde(default)]
    pub slots: Vec<Slot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mat: Option<Mat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<Text>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<Block>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Book {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub size: Size,
    #[serde(default)]
    pub bleed: f64,
    pub defaults: Defaults,
    #[serde(default)]
    pub photos: HashMap<String, Photo>,
    #[serde(default)]
    pub pages: Vec<Page>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Rect { pub x: f64, pub y: f64, pub w: f64, pub h: f64 }
#[derive(Clone, Copy, Debug)]
pub struct Frame { pub r: Rect, pub mat: Option<Rect> }

pub struct Style { pub margin: f64, pub gap: f64, pub background: String, pub mat: Option<Mat>, bottom_extra: f64 }

pub fn page_style(size: &Size, d: &Defaults, page: &Page) -> Style {
    let l = layout(&page.layout);
    let short = size.w.min(size.h);
    let (m, g) = match l.kind.as_str() {
        "bleed" => (0.0, d.gap * l.gap_k),
        "gallery" => ((d.margin * 1.8).max(short * 0.14), d.gap * 1.5),
        "polaroid" => (d.margin * 1.4, d.gap),
        _ => (d.margin, d.gap),
    };
    let margin = page.margin.unwrap_or(m);
    Style {
        margin,
        gap: page.gap.unwrap_or(g),
        background: page.background.clone().unwrap_or_else(|| d.background.clone()),
        mat: if l.kind == "bleed" { None } else { page.mat.clone().or_else(|| d.mat.clone()) },
        bottom_extra: if l.kind == "polaroid" { margin * 2.6 } else { 0.0 },
    }
}

fn place(n: &Node, c: Rect, gap: f64, out: &mut Vec<Rect>) {
    if let Some(split) = &n.split {
        let horiz = split == "h";
        let total: f64 = n.parts.iter().map(|p| p.f).sum();
        let span = (if horiz { c.w } else { c.h }) - gap * (n.parts.len() as f64 - 1.0);
        let mut at = if horiz { c.x } else { c.y };
        for p in &n.parts {
            let len = span * p.f / total;
            place(&p.node, if horiz { Rect { x: at, w: len, ..c } } else { Rect { y: at, h: len, ..c } }, gap, out);
            at += len + gap;
        }
        return;
    }
    if n.empty { return; }
    out.push(match n.aspect {
        Some(a) => {
            let (w, h) = if c.w / c.h > a { (c.h * a, c.h) } else { (c.w, c.w / a) };
            Rect { x: c.x + (c.w - w) / 2.0, y: c.y + (c.h - h) / 2.0, w, h }
        }
        None => c,
    });
}

pub fn page_frames(size: &Size, bleed: f64, d: &Defaults, page: &Page) -> Vec<Frame> {
    let st = page_style(size, d, page);
    let area = Rect { x: st.margin, y: st.margin, w: size.w - 2.0 * st.margin, h: size.h - 2.0 * st.margin - st.bottom_extra };
    let mut out = vec![];
    if area.w <= 1.0 || area.h <= 1.0 { return vec![]; }
    place(&layout(&page.layout).tree, area, st.gap, &mut out);
    const E: f64 = 0.01;
    out.into_iter().map(|r| {
        if let Some(m) = &st.mat {
            return Frame {
                r: Rect { x: r.x + m.side, y: r.y + m.side, w: (r.w - 2.0 * m.side).max(1.0), h: (r.h - m.side - m.bottom).max(1.0) },
                mat: Some(r),
            };
        }
        let x = if r.x <= E { r.x - bleed } else { r.x };
        let y = if r.y <= E { r.y - bleed } else { r.y };
        let w = r.x + r.w + if r.x + r.w >= size.w - E { bleed } else { 0.0 } - x;
        let h = r.y + r.h + if r.y + r.h >= size.h - E { bleed } else { 0.0 } - y;
        Frame { r: Rect { x, y, w, h }, mat: None }
    }).collect()
}

fn draw_size(f: &Rect, aspect: f64, s: &Slot) -> (f64, f64) {
    let cover = s.fit != "fit";
    let wide = f.w / f.h > aspect;
    let (w, h) = if wide == cover { (f.w, f.w / aspect) } else { (f.h * aspect, f.h) };
    let zoom = if s.zoom == 0.0 { 1.0 } else { s.zoom };
    let z = if cover { zoom.max(1.0) } else { zoom.clamp(0.1, 1.0) };
    (w * z, h * z)
}

/// Where the whole photo is drawn. It may overhang the frame, which clips it. `aspect` is after any turn.
pub fn photo_rect(f: &Rect, aspect: f64, s: &Slot) -> Rect {
    let (w, h) = draw_size(f, aspect, s);
    if s.fit == "fit" { return Rect { x: f.x + (f.w - w) / 2.0, y: f.y + (f.h - h) / 2.0, w, h }; }
    let lim = |v: f64, half: f64| if half >= 0.5 { 0.5 } else { v.max(half).min(1.0 - half) };
    let (fx, fy) = (lim(s.x, f.w / 2.0 / w), lim(s.y, f.h / 2.0 / h));
    Rect { x: f.x + f.w / 2.0 - fx * w, y: f.y + f.h / 2.0 - fy * h, w, h }
}

/// The visible part of the photo: its rect on the page and the matching crop of the source (0–1).
pub fn visible_part(f: &Rect, aspect: f64, s: &Slot) -> Option<(Rect, Rect)> {
    let p = photo_rect(f, aspect, s);
    let (x0, y0) = (p.x.max(f.x), p.y.max(f.y));
    let (x1, y1) = ((p.x + p.w).min(f.x + f.w), (p.y + p.h).min(f.y + f.h));
    if x1 <= x0 || y1 <= y0 { return None; }
    Some((
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 },
        Rect { x: (x0 - p.x) / p.w, y: (y0 - p.y) / p.h, w: (x1 - x0) / p.w, h: (y1 - y0) / p.h },
    ))
}

pub fn block_rect(size: &Size, bl: f64, b: &Block) -> Rect {
    const E: f64 = 1e-6;
    let x0 = if b.x <= E { -bl } else { b.x * size.w };
    let y0 = if b.y <= E { -bl } else { b.y * size.h };
    let x1 = if b.x + b.w >= 1.0 - E { size.w + bl } else { (b.x + b.w) * size.w };
    let y1 = if b.y + b.h >= 1.0 - E { size.h + bl } else { (b.y + b.h) * size.h };
    Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// shared/parity.json is written by `npm test` from the JavaScript side.
    #[test]
    fn matches_the_editor() {
        let v: Vec<serde_json::Value> = serde_json::from_str(include_str!("../shared/parity.json")).unwrap();
        assert!(v.len() > 100);
        let same = |a: &Rect, j: &serde_json::Value, what: &str| for (k, x) in [("x", a.x), ("y", a.y), ("w", a.w), ("h", a.h)] {
            assert!((x - j[k].as_f64().unwrap()).abs() < 1e-3, "{what} {k}: {x} vs {}", j[k]);
        };
        for c in &v {
            let size: Size = serde_json::from_value(c["size"].clone()).unwrap();
            let d: Defaults = serde_json::from_value(c["defaults"].clone()).unwrap();
            let page: Page = serde_json::from_value(c["page"].clone()).unwrap();
            let fr = page_frames(&size, c["bleed"].as_f64().unwrap(), &d, &page);
            let want = c["frames"].as_array().unwrap();
            assert_eq!(fr.len(), want.len(), "{}", page.layout);
            for (i, f) in fr.iter().enumerate() {
                same(&f.r, &want[i], &page.layout);
                let a = c["aspect"].as_f64().unwrap();
                same(&photo_rect(&f.r, a, &page.slots[i]), &c["photos"][i], &page.layout);
            }
        }
    }
}
