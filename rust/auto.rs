//! Photos in, laid-out book out. Drops near-identical shots, groups by month or by the sections it is given, then
//! tries a few hundred arrangements and keeps the one that crops least (faces above all) and repeats itself least.
use crate::{geometry::*, jobs::Job, photos::{self, Info, Item}};
use anyhow::{bail, Context, Result};
use chrono::Datelike;
use futures_util::{stream, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
struct Look {
    id: String, margin: f64, gap: f64, background: String, density: f64, title: String, sub: String,
    #[serde(default)]
    mat: Option<Mat>,
    layouts: HashMap<String, f64>,
    cover: Page, back: Page, divider: Page,
    #[serde(default)]
    stamp: Option<Text>,
}
#[derive(Deserialize)]
struct Looks { looks: Vec<Look> }

#[derive(Deserialize)]
pub struct Section { #[serde(default)] title: String, photos: Vec<String> }

#[derive(Deserialize)]
pub struct Req {
    look: String,
    size: Size,
    #[serde(default)]
    bleed: f64,
    photos: Vec<Item>,
    /// Chapters in order; without them the photos are grouped by date.
    #[serde(default)]
    sections: Vec<Section>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    sub: String,
    #[serde(default)]
    cover: Option<String>,
    #[serde(default)]
    seed: u64,
    /// Leave out near-identical shots.
    #[serde(default)]
    skip_similar: bool,
    #[serde(default)]
    dividers: bool,
    /// Photos per page, relative to the look: below 1 is airier, above 1 fuller.
    #[serde(default = "unit")]
    density: f64,
}
fn unit() -> f64 { 1.0 }

struct Rng(u64);
impl Rng {
    fn f(&mut self) -> f64 { // splitmix64
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Where to hold a photo so its faces stay in a frame of aspect `fa`, and how much that crop hurts.
fn crop(i: &Info, fa: f64) -> (f64, f64, f64) {
    let (cw, ch) = if fa > i.aspect { (1.0, i.aspect / fa) } else { (fa / i.aspect, 1.0) };
    let mut cost = 1.0 - cw * ch;
    if i.faces.is_empty() { return (0.5, 0.45, cost); }
    // Faces with some room for hair and chin.
    let (mut x0, mut y0, mut x1, mut y1) = (1f64, 1f64, 0f64, 0f64);
    for f in &i.faces {
        x0 = x0.min(f[0] - f[2] * 0.2); x1 = x1.max(f[0] + f[2] * 1.2);
        y0 = y0.min(f[1] - f[3] * 0.6); y1 = y1.max(f[1] + f[3] * 1.25);
    }
    let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(1.0), y1.min(1.0));
    let lost = (1.0 - cw / (x1 - x0)).max(0.0) + (1.0 - ch / (y1 - y0)).max(0.0);
    cost += lost * 3.0;
    let hold = |c: f64, half: f64| if half >= 0.5 { 0.5 } else { c.max(half).min(1.0 - half) };
    // Faces sit a little above the middle of the frame when there's a choice.
    (hold((x0 + x1) / 2.0, cw / 2.0), hold((y0 + y1) / 2.0 + if y1 - y0 < ch * 0.6 { ch * 0.08 } else { 0.0 }, ch / 2.0), cost)
}

/// Match photos to frames, widest to widest. Returns the slots in frame order and the cost per photo.
fn fit(frames: &[Rect], ids: &[usize], info: &[Info]) -> (Vec<(usize, f64, f64)>, f64) {
    let asp = |r: &Rect| r.w / r.h;
    let mut fo: Vec<usize> = (0..frames.len()).collect();
    fo.sort_by(|a, b| asp(&frames[*a]).total_cmp(&asp(&frames[*b])));
    let mut po = ids.to_vec();
    po.sort_by(|a, b| info[*a].aspect.total_cmp(&info[*b].aspect));
    // Among frames of the same shape, keep the photos in the order they were taken.
    let mut a = 0;
    while a < fo.len() {
        let mut b = a + 1;
        while b < fo.len() && (asp(&frames[fo[b]]) / asp(&frames[fo[a]]) - 1.0).abs() < 0.03 { b += 1; }
        po[a..b].sort_by_key(|p| ids.iter().position(|i| i == p));
        fo[a..b].sort();
        a = b;
    }
    let mut out = vec![(0, 0.5, 0.5); frames.len()];
    let mut cost = 0.0;
    for (f, p) in fo.into_iter().zip(po) {
        let r = &frames[f];
        let (x, y, c) = crop(&info[p], asp(r));
        cost += c;
        if let Some(px) = &info[p].px {
            let shown = if asp(r) > info[p].aspect { px.w as f64 } else { px.h as f64 * asp(r) };
            let dpi = shown / (r.w / 25.4);
            if dpi < 150.0 { cost += (150.0 - dpi) / 150.0 * 1.5; }
        }
        out[f] = (p, x, y);
    }
    (out, cost / ids.len() as f64)
}

/// Drop near-identical neighbours, keeping the sharpest of each run.
fn distinct(ids: Vec<usize>, info: &[Info], when: &[f64]) -> (Vec<usize>, usize) {
    let mut out: Vec<usize> = vec![];
    let mut dropped = 0;
    for i in ids {
        let same = out.iter().rposition(|&j| {
            let close = (info[i].hash ^ info[j].hash).count_ones();
            (info[i].aspect / info[j].aspect - 1.0).abs() < 0.05 && (close <= 6 || (close <= 14 && (when[i] - when[j]).abs() < 90_000.0))
        });
        match same {
            Some(k) => { dropped += 1; let j = out[k]; if (info[i].faces.len(), info[i].sharp) > (info[j].faces.len(), info[j].sharp) { out[k] = i; } }
            None => out.push(i),
        }
    }
    (out, dropped)
}

struct Choice { layout: &'static Layout, frames: Vec<Rect>, weight: f64 }
struct Try { pages: Vec<(usize, Vec<(usize, f64, f64)>)>, cost: f64 }

fn arrange(ids: &[usize], info: &[Info], ch: &[Choice], want: f64, rng: &mut Rng, recent: &mut Vec<usize>) -> Try {
    let mut t = Try { pages: vec![], cost: 0.0 };
    let mut at = 0;
    while at < ids.len() {
        let left = ids.len() - at;
        let mut best: Option<(f64, usize, Vec<(usize, f64, f64)>, f64)> = None;
        for (ci, c) in ch.iter().enumerate() {
            let k = c.frames.len();
            if k > left { continue; }
            let (slots, crop_cost) = fit(&c.frames, &ids[at..at + k], info);
            let mut cost = crop_cost * 2.2;
            for (n, r) in recent.iter().rev().take(5).enumerate() {
                if *r == ci { cost += 0.55 / (n + 1) as f64; }
                if n == 0 && ch[*r].frames.len() == k { cost += 0.12; }
            }
            cost += ((k as f64 / want).ln()).abs() * 0.16 + (1.0 - c.weight) * 0.25;
            // Don't strand one photo at the end of a chapter unless a page of its own suits it.
            if left - k == 1 { cost += 0.1; }
            let score = cost + rng.f() * 0.35;
            if best.as_ref().is_none_or(|b| score < b.0) { best = Some((score, ci, slots, cost)); }
        }
        let Some((_, ci, slots, cost)) = best else { break };
        t.cost += cost * slots.len() as f64;
        at += slots.len();
        recent.push(ci);
        t.pages.push((ci, slots));
    }
    t
}

fn uid(rng: &mut Rng) -> String { format!("{:08x}", (rng.f() * u32::MAX as f64) as u32) }

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

pub async fn build(q: Req, job: Job) -> Result<Value> {
    let looks: Looks = serde_json::from_str(include_str!("../shared/looks.json"))?;
    let look = looks.looks.into_iter().find(|l| l.id == q.look).context("No such look")?;
    if q.photos.is_empty() { bail!("Add some photos first"); }

    job.start(q.photos.len(), "Looking at your photos");
    let seen: Vec<(usize, Result<Info>)> = stream::iter(q.photos.iter().cloned().enumerate().map(|(i, it)| {
        let job = job.clone();
        async move { let r = photos::info(&it).await; job.tick(""); (i, r) }
    })).buffer_unordered(8).collect().await;
    let mut found: Vec<Option<Info>> = q.photos.iter().map(|_| None).collect();
    let mut problems = vec![];
    for (i, r) in seen { match r { Ok(v) => found[i] = Some(v), Err(e) => problems.push(format!("{}: {e:#}", q.photos[i].name)) } }
    let (items, info): (Vec<Item>, Vec<Info>) = q.photos.iter().cloned().zip(found).filter_map(|(p, i)| i.map(|i| (p, i))).unzip();
    if items.is_empty() { bail!("None of those photos could be read. {}", problems.first().cloned().unwrap_or_default()); }
    job.detail("Trying layouts");
    let mut out = tokio::task::spawn_blocking(move || compose(q, look, items, info)).await??;
    out["problems"] = json!(problems);
    Ok(out)
}

fn compose(q: Req, look: Look, items: Vec<Item>, info: Vec<Info>) -> Result<Value> {
    let when: Vec<f64> = items.iter().zip(&info).map(|(p, i)| i.taken.map_or(p.mtime, |t| t as f64)).collect();
    let date = |i: usize| chrono::DateTime::from_timestamp_millis(when[i] as i64).unwrap_or_default();

    // Chapters.
    let given = !q.sections.is_empty();
    let mut chapters: Vec<(String, Vec<usize>)> = if given {
        let at: HashMap<&str, usize> = items.iter().enumerate().map(|(i, p)| (p.id.as_str(), i)).collect();
        q.sections.iter().map(|s| (s.title.clone(), s.photos.iter().filter_map(|id| at.get(id.as_str()).copied()).collect())).collect()
    } else {
        let mut ids: Vec<usize> = (0..items.len()).collect();
        ids.sort_by(|a, b| when[*a].total_cmp(&when[*b]));
        let mut c: Vec<(String, Vec<usize>)> = vec![];
        let mut last = None;
        for i in ids {
            let m = (date(i).year(), date(i).month0());
            // A month with only a photo or two joins the one before.
            if last != Some(m) && c.last().is_none_or(|l| l.1.len() >= 4) { c.push((MONTHS[m.1 as usize].into(), vec![])); }
            last = Some(m);
            c.last_mut().unwrap().1.push(i);
        }
        c
    };
    let mut skipped = 0;
    if q.skip_similar { for c in &mut chapters { let (k, d) = distinct(std::mem::take(&mut c.1), &info, &when); c.1 = k; skipped += d; } }
    chapters.retain(|c| !c.1.is_empty());
    if chapters.is_empty() { bail!("Those chapters have no photos in them"); }

    // The look's spacing is drawn for A4.
    let k = (q.size.w * q.size.h / (210.0 * 297.0)).sqrt();
    let r2 = |v: f64| (v * k * 100.0).round() / 100.0;
    let defaults = Defaults {
        margin: r2(look.margin), gap: r2(look.gap), background: look.background.clone(),
        mat: look.mat.clone().map(|m| Mat { side: r2(m.side), bottom: r2(m.bottom), ..m }),
    };
    let blank = |l: &str| Page { id: String::new(), layout: l.into(), slots: vec![], background: None, margin: None, gap: None, mat: None, texts: vec![], blocks: vec![] };
    let frames = |p: &Page| page_frames(&q.size, 0.0, &defaults, p).into_iter().map(|f| f.r).collect::<Vec<_>>();
    let mut ch: Vec<Choice> = LAYOUTS.iter().filter_map(|l| look.layouts.get(&l.id).map(|w| Choice { layout: l, frames: frames(&blank(&l.id)), weight: *w })).collect();
    // Always able to place a last single photo.
    if !ch.iter().any(|c| c.frames.len() == 1) { ch.push(Choice { layout: layout("single"), frames: frames(&blank("single")), weight: 0.5 }); }

    let mut rng = Rng(q.seed.wrapping_mul(7919) + 17);
    let all: Vec<usize> = chapters.iter().flat_map(|c| c.1.clone()).collect();
    // A cover wants a sharp photo, with someone in it, that loses little to the crop. Different seeds pick different ones.
    let pick = |p: &Page, n: usize, avoid: &HashSet<usize>, rng: &mut Rng| -> Vec<usize> {
        let fr = frames(p);
        let mut s: Vec<(f64, usize)> = all.iter().filter(|i| !avoid.contains(i)).map(|&i| {
            let f = &info[i];
            let face = f.faces.iter().map(|b| b[2] * b[3]).sum::<f64>();
            let c = crop(f, fr[0].w / fr[0].h).2;
            (c * 2.0 - (f.sharp.max(1.0).ln() * 0.08) - if face > 0.02 && face < 0.3 { 0.5 } else { 0.0 } + rng.f() * 0.4, i)
        }).collect();
        s.sort_by(|a, b| a.0.total_cmp(&b.0));
        s.into_iter().take(n).map(|x| x.1).collect()
    };
    let cover_n = layout(&look.cover.layout).slots();
    let mut covers = if cover_n > 0 { pick(&look.cover, cover_n, &HashSet::new(), &mut rng) } else { vec![] };
    if let (Some(i), true) = (q.cover.as_ref().and_then(|c| items.iter().position(|p| &p.id == c)), cover_n > 0) { covers.retain(|x| *x != i); covers.insert(0, i); covers.truncate(cover_n); }
    let back_n = layout(&look.back.layout).slots();
    let backs = if back_n > 0 { pick(&look.back, back_n, &covers.iter().copied().collect(), &mut rng) } else { vec![] };
    // A one-photo cover shouldn't turn up again inside, unless there is almost nothing else.
    if all.len() > 8 { let used: HashSet<usize> = if cover_n == 1 { covers.iter().chain(&backs).copied().collect() } else { HashSet::new() }; for c in &mut chapters { c.1.retain(|i| !used.contains(i)); } chapters.retain(|c| !c.1.is_empty()); }

    // Outside cover, blank inside cover, …, blank inside back, outside back. Printers want a multiple of four.
    let fixed = 4 + if q.dividers { chapters.iter().filter(|c| !c.0.is_empty()).count() } else { 0 };
    let want = (look.density * q.density).max(1.0);
    let mut best: Option<(f64, Vec<Try>)> = None;
    for _ in 0..400 {
        let mut recent = vec![];
        let t: Vec<Try> = chapters.iter().map(|c| arrange(&c.1, &info, &ch, want, &mut rng, &mut recent)).collect();
        let pages: usize = t.iter().map(|t| t.pages.len()).sum::<usize>() + fixed;
        let over = pages.div_ceil(4) * 4 - pages;
        let cost = t.iter().map(|t| t.cost).sum::<f64>() / all.len() as f64 + over as f64 * 0.35;
        if best.as_ref().is_none_or(|b| cost < b.0) { best = Some((cost, t)); }
    }
    let (_, tries) = best.context("no arrangement")?;

    let year = all.iter().map(|&i| date(i).year()).max().unwrap_or(2026).to_string();
    let title = if q.title.trim().is_empty() { look.title.clone() } else { q.title.clone() }.replace("{year}", &year);
    let sub = if q.sub.trim().is_empty() { look.sub.clone() } else { q.sub.clone() }.replace("{year}", &year);
    let finish = |mut p: Page, section: &str, rng: &mut Rng| {
        p.id = uid(rng);
        for t in &mut p.texts { t.id = uid(rng); t.text = t.text.replace("{title}", &title).replace("{sub}", &sub).replace("{section}", section).replace("{year}", &year); }
        p
    };
    let slots_for = |p: &Page, ids: &[usize]| -> Vec<Slot> {
        let fr = frames(p);
        fr.iter().enumerate().map(|(n, r)| match ids.get(n) {
            Some(&i) => { let (x, y, _) = crop(&info[i], r.w / r.h); Slot { x, y, ..Slot::of(Some(items[i].id.clone())) } }
            None => Slot::of(None),
        }).collect()
    };

    let mut cover = look.cover.clone();
    cover.slots = slots_for(&cover, &covers);
    if look.mat.is_some() { cover.mat = defaults.mat.clone(); }
    let mut pages = vec![finish(cover, "", &mut rng), finish(blank("blank"), "", &mut rng)];
    for ((name, _), t) in chapters.iter().zip(tries) {
        if q.dividers && !name.is_empty() { pages.push(finish(look.divider.clone(), name, &mut rng)); }
        for (ci, slots) in t.pages {
            let mut p = blank(&ch[ci].layout.id);
            p.slots = slots.iter().map(|&(i, x, y)| Slot { x, y, ..Slot::of(Some(items[i].id.clone())) }).collect();
            if let Some(s) = &look.stamp {
                // Only when the photo itself says when it was taken.
                let first = slots.iter().find(|s| info[s.0].taken.is_some());
                if let (Some(s0), true) = (first, look.id == "film" || slots.len() == 1) {
                    let d = date(s0.0);
                    let mut t = s.clone();
                    t.text = t.text.replace("{dd}", &format!("{:02}", d.day())).replace("{mm}", &format!("{:02}", d.month())).replace("{yy}", &format!("{:02}", d.year() % 100))
                        .replace("{d}", &d.day().to_string()).replace("{month}", MONTHS[d.month0() as usize]);
                    p.texts.push(t);
                }
            }
            pages.push(finish(p, "", &mut rng));
        }
    }
    while (pages.len() + 2) % 4 != 0 { pages.push(finish(blank("blank"), "", &mut rng)); }
    pages.push(finish(blank("blank"), "", &mut rng));
    let mut back = look.back.clone();
    back.slots = slots_for(&back, &backs);
    pages.push(finish(back, "", &mut rng));

    let used: HashSet<&String> = pages.iter().flat_map(|p| &p.slots).filter_map(|s| s.photo.as_ref()).collect();
    let photos: HashMap<&String, Value> = items.iter().zip(&info).filter(|(p, _)| used.contains(&p.id)).map(|(p, i)| {
        let mut v = json!({ "id": p.id, "type": p.kind, "name": p.name, "aspect": i.aspect, "px": i.px });
        if let Some(d) = &p.drive_id { v["driveId"] = json!(d); }
        if let Some(f) = &p.path { v["path"] = json!(f); }
        (&p.id, v)
    }).collect();
    let _ = q.bleed;
    Ok(json!({ "pages": pages, "photos": photos, "defaults": defaults, "look": look.id, "seed": q.seed, "skipped": skipped, "placed": used.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(n: usize) -> (Vec<Item>, Vec<Info>) {
        (0..n).map(|i| {
            let aspect = [0.75, 1.333, 1.5, 0.5625][i % 4];
            (Item { id: format!("l:{i}"), kind: "local".into(), name: format!("{i}.jpg"), folder: String::new(), path: Some(format!("/x/{i}.jpg")), drive_id: None, mtime: 1.767e12 + i as f64 * 2e8, dated: true, bytes: 1, px: None },
             Info { aspect, px: None, taken: Some(1_767_000_000_000 + i as i64 * 200_000_000), faces: if i % 3 == 0 { vec![[0.3, 0.05, 0.2, 0.2]] } else { vec![] }, sharp: 100.0, hash: (i as u64).wrapping_mul(0x9e3779b97f4a7c15) })
        }).unzip()
    }
    fn req(look: &str, seed: u64) -> Req { serde_json::from_value(json!({ "look": look, "size": { "w": 210, "h": 297 }, "photos": [], "seed": seed, "dividers": true, "skip_similar": true })).unwrap() }
    fn look(id: &str) -> Look { serde_json::from_str::<Looks>(include_str!("../shared/looks.json")).unwrap().looks.into_iter().find(|l| l.id == id).unwrap() }

    #[test]
    fn every_look_places_every_photo_in_whole_sheets() {
        for id in ["outside", "quiet", "film", "issue", "scrap"] { for n in [1, 5, 47] {
            let (items, info) = sample(n);
            let v = compose(req(id, 3), look(id), items, info).unwrap();
            let pages = v["pages"].as_array().unwrap();
            assert_eq!(pages.len() % 4, 0, "{id} {n}");
            assert_eq!(v["placed"], n, "{id} {n}");
            for p in pages {
                let page: Page = serde_json::from_value(p.clone()).unwrap();
                assert!(LAYOUTS.iter().any(|l| l.id == page.layout), "{}", page.layout);
                assert_eq!(page.slots.len(), layout(&page.layout).slots(), "{id} {}", page.layout);
                assert!(page.texts.iter().all(|t| !t.text.contains('{')), "{id}: {:?}", page.texts);
            }
        }}
    }
    #[test]
    fn same_seed_same_book() {
        let run = |s| { let (a, b) = sample(30); compose(req("outside", s), look("outside"), a, b).unwrap()["pages"].to_string() };
        assert_eq!(run(5), run(5));
        assert_ne!(run(5), run(6));
    }
    #[test]
    fn crops_keep_a_face_at_the_edge() {
        let mut i = sample(1).1.remove(0);
        i.aspect = 1.5;
        i.faces = vec![[0.78, 0.2, 0.18, 0.25]];
        let (x, _, _) = crop(&i, 0.7);
        let half = 0.7 / 1.5 / 2.0;
        assert!(x - half <= 0.78 && x + half >= 0.96, "{x}");
    }
    #[test]
    fn near_identical_shots_collapse_to_the_sharpest() {
        let (_, mut info) = sample(3);
        for i in &mut info { i.aspect = 0.75; i.faces.clear(); i.hash = 1; }
        info[1].sharp = 500.0;
        assert_eq!(distinct(vec![0, 1, 2], &info, &[0.0, 1.0, 2.0]), (vec![1], 2));
    }
}
