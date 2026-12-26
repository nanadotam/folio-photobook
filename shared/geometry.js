// Shared by the editor (browser) and the PDF exporter (server), so what you see is what prints.
// rust/geometry.rs is a port of the maths below; `npm test` + `cargo test` check that both agree.
// Everything here works in millimetres, origin top-left of the TRIM box (the finished page edge).

import layoutData from './layouts.json' with { type: 'json' };
import lookData from './looks.json' with { type: 'json' };

export const LOOKS = lookData.looks;
export const FONTS = lookData.fonts;
export const EXTRA_PAGES = lookData.extras;

export const MM_PER = { mm: 1, cm: 10, in: 25.4 };
export const toMM = (v, unit) => v * MM_PER[unit];
export const fromMM = (mm, unit) => mm / MM_PER[unit];
export const PT_PER_MM = 72 / 25.4;

// Portrait dimensions; landscape just swaps them.
export const PAGE_SIZES = [
  { id: 'a3', name: 'A3', w: 297, h: 420 },
  { id: 'a4', name: 'A4', w: 210, h: 297 },
  { id: 'a5', name: 'A5', w: 148, h: 210 },
  { id: 'a6', name: 'A6', w: 105, h: 148 },
  { id: 'letter', name: 'US Letter', w: 215.9, h: 279.4 },
  { id: 'sq20', name: 'Square 20 cm', w: 200, h: 200 },
  { id: 'sq30', name: 'Square 30 cm', w: 300, h: 300 },
  { id: 'sq8', name: 'Square 8 in', w: 203.2, h: 203.2 },
  { id: 'sq12', name: 'Square 12 in', w: 304.8, h: 304.8 },
  { id: 'in8x10', name: '8 × 10 in', w: 203.2, h: 254 },
  { id: 'in9x12', name: '9 × 12 in', w: 228.6, h: 304.8 },
];

export function sizeLabel(size) {
  const preset = PAGE_SIZES.find((p) => p.id === size.preset);
  const unit = size.unit || 'mm';
  const f = (v) => +fromMM(v, unit).toFixed(unit === 'mm' ? 0 : 2);
  const dims = `${f(size.w)} × ${f(size.h)} ${unit}`;
  return preset ? `${preset.name} · ${orientation(size)}` : `Custom · ${dims}`;
}

export const orientation = (size) => (size.w > size.h ? 'landscape' : size.w < size.h ? 'portrait' : 'square');

export function makeSize(presetId, orient = 'portrait', unit = 'mm') {
  const p = PAGE_SIZES.find((s) => s.id === presetId) || PAGE_SIZES[1];
  const [a, b] = [Math.min(p.w, p.h), Math.max(p.w, p.h)];
  return orient === 'landscape' ? { preset: p.id, w: b, h: a, unit } : { preset: p.id, w: a, h: b, unit };
}

/* ───────────────────────── Layouts ─────────────────────────
   A layout is a split tree: a leaf is one photo frame, a node splits its cell into a row ('h') or a
   column ('v') of weighted parts. Page-level `kind` decides margins:
     bleed     – no margin, no gap: photos run off the page edge (printed into the bleed)
     margin    – book margin + gap (classic bordered)
     gallery   – generous white space around the arrangement
     polaroid  – margin with a deep bottom edge
   A leaf can carry `aspect` (w/h) to stay that shape, centred in its cell; `empty` leaves are white space.
   `gapK` lets a borderless layout keep a share of the book's gap. The list lives in layouts.json. */

export const LAYOUTS = layoutData;

export const layoutById = (id) => LAYOUTS.find((l) => l.id === id) || LAYOUTS[0];

export function slotCount(layout) {
  const count = (n) => (n.split ? n.parts.reduce((s, p) => s + count(p.node), 0) : n.empty ? 0 : 1);
  return count(layout.tree);
}

/** Effective margin/gap/background for a page (page overrides → layout kind → book defaults). */
export function pageStyle(book, page) {
  const layout = layoutById(page.layout);
  const d = book.defaults;
  const short = Math.min(book.size.w, book.size.h);
  const base = {
    bleed: { margin: 0, gap: d.gap * (layout.gapK || 0) },
    margin: { margin: d.margin, gap: d.gap },
    gallery: { margin: Math.max(d.margin * 1.8, short * 0.14), gap: d.gap * 1.5 },
    polaroid: { margin: d.margin * 1.4, gap: d.gap },
  }[layout.kind];
  return {
    margin: page.margin ?? base.margin,
    gap: page.gap ?? base.gap,
    background: page.background ?? d.background,
    mat: layout.kind === 'bleed' ? null : page.mat ?? d.mat ?? null,
    bottomExtra: layout.kind === 'polaroid' ? (page.margin ?? base.margin) * 2.6 : 0,
  };
}

/**
 * Frames for a page, in mm, trim-relative. Frames touching a page edge are pushed out by `bleed`
 * so photos print right to the edge after trimming. With a mat (a paper border, as on a polaroid) the
 * photo sits inside `mat`, the paper's rectangle. Returns [{ x, y, w, h, edge, mat? }].
 */
export function pageFrames(book, page) {
  const { w: W, h: H } = book.size;
  const bleed = book.bleed || 0;
  const layout = layoutById(page.layout);
  const st = pageStyle(book, page);
  const out = [];
  const area = { x: st.margin, y: st.margin, w: W - 2 * st.margin, h: H - 2 * st.margin - st.bottomExtra };
  if (area.w <= 1 || area.h <= 1) return out;

  (function place(node, cell) {
    if (node.split) {
      const horiz = node.split === 'h';
      const total = node.parts.reduce((s, p) => s + p.f, 0);
      const span = (horiz ? cell.w : cell.h) - st.gap * (node.parts.length - 1);
      let at = horiz ? cell.x : cell.y;
      for (const p of node.parts) {
        const len = (span * p.f) / total;
        place(p.node, horiz ? { x: at, y: cell.y, w: len, h: cell.h } : { x: cell.x, y: at, w: cell.w, h: len });
        at += len + st.gap;
      }
      return;
    }
    if (node.empty) return;
    let r = { ...cell };
    if (node.aspect) {
      const fit = cell.w / cell.h > node.aspect ? { h: cell.h, w: cell.h * node.aspect } : { w: cell.w, h: cell.w / node.aspect };
      r = { x: cell.x + (cell.w - fit.w) / 2, y: cell.y + (cell.h - fit.h) / 2, ...fit };
    }
    out.push(r);
  })(layout.tree, area);

  const eps = 0.01;
  return out.map((r) => {
    if (st.mat) {
      const { side, bottom } = st.mat;
      return { x: r.x + side, y: r.y + side, w: Math.max(1, r.w - 2 * side), h: Math.max(1, r.h - side - bottom), edge: {}, mat: r };
    }
    const edge = { l: r.x <= eps, t: r.y <= eps, r: r.x + r.w >= W - eps, b: r.y + r.h >= H - eps };
    const x = edge.l ? r.x - bleed : r.x;
    const y = edge.t ? r.y - bleed : r.y;
    return { x, y, w: r.x + r.w + (edge.r ? bleed : 0) - x, h: r.y + r.h + (edge.b ? bleed : 0) - y, edge };
  });
}

/* ───────────────────────── Photo placement inside a frame ─────────────────────────
   slot = { photo, fit: 'fill'|'fit', zoom, x, y, turn }
   turn: quarter turns clockwise; pass turnedAspect() as the aspect, (x, y) are on the turned photo.
   fill: photo covers the frame; zoom ≥ 1 enlarges; (x, y) is the photo point (0–1) held at the frame centre.
   fit:  whole photo visible, centred; zoom ≤ 1 shrinks it inside the frame. */

export const turnedAspect = (aspect, slot) => ((slot?.turn || 0) % 2 ? 1 / aspect : aspect);

export function clampFocus(frame, aspect, slot) {
  const d = drawSize(frame, aspect, slot);
  const lim = (v, half) => (half >= 0.5 ? 0.5 : Math.min(1 - half, Math.max(half, v)));
  return { x: lim(slot.x ?? 0.5, frame.w / 2 / d.w), y: lim(slot.y ?? 0.5, frame.h / 2 / d.h) };
}

function drawSize(frame, aspect, slot) {
  const cover = slot.fit !== 'fit';
  const wide = frame.w / frame.h > aspect;
  let w, h;
  if (wide === cover) { w = frame.w; h = frame.w / aspect; } else { h = frame.h; w = frame.h * aspect; }
  const z = cover ? Math.max(1, slot.zoom || 1) : Math.min(1, Math.max(0.1, slot.zoom || 1));
  return { w: w * z, h: h * z };
}

/** Where the whole photo is drawn (mm). It may overhang the frame; the frame clips it. */
export function photoRect(frame, aspect, slot) {
  const d = drawSize(frame, aspect, slot);
  if (slot.fit === 'fit') return { x: frame.x + (frame.w - d.w) / 2, y: frame.y + (frame.h - d.h) / 2, ...d };
  const f = clampFocus(frame, aspect, slot);
  return { x: frame.x + frame.w / 2 - f.x * d.w, y: frame.y + frame.h / 2 - f.y * d.h, ...d };
}

/** The visible part of the photo: its rect on the page (mm) and the matching crop of the source (0–1). */
export function visiblePart(frame, aspect, slot) {
  const p = photoRect(frame, aspect, slot);
  const x0 = Math.max(p.x, frame.x), y0 = Math.max(p.y, frame.y);
  const x1 = Math.min(p.x + p.w, frame.x + frame.w), y1 = Math.min(p.y + p.h, frame.y + frame.h);
  if (x1 <= x0 || y1 <= y0) return null;
  return {
    page: { x: x0, y: y0, w: x1 - x0, h: y1 - y0 },
    crop: { x: (x0 - p.x) / p.w, y: (y0 - p.y) / p.h, w: (x1 - x0) / p.w, h: (y1 - y0) / p.h },
  };
}

/** Effective print resolution of a placed photo. */
export function effectiveDpi(frame, aspect, slot, pxW) {
  const v = visiblePart(frame, aspect, slot);
  if (!v || !pxW) return null;
  return Math.round((v.crop.w * pxW) / (v.page.w / 25.4));
}

/* ───────────────────────── Words and colour blocks ─────────────────────────
   Positions are fractions of the page, so they survive a change of book size.
   text  = { id, text, x, y, size, font, color, align, rot, lh, bg }
     (x, y) is the anchor: left/centre/right end of the block by `align`, vertical middle. size = em / page height.
   block = { x, y, w, h, color }; edges on the page edge run into the bleed. */
export const newText = (patch = {}) => ({ id: uid(), text: 'Your words', x: 0.5, y: 0.5, size: 0.04, font: 'Inter', color: '#1b1e1c', align: 'center', rot: 0, lh: 1.2, ...patch });

export function blockRect(book, b) {
  const { w: W, h: H } = book.size, bl = book.bleed || 0, e = 1e-6;
  const x0 = b.x <= e ? -bl : b.x * W, y0 = b.y <= e ? -bl : b.y * H;
  const x1 = b.x + b.w >= 1 - e ? W + bl : (b.x + b.w) * W, y1 = b.y + b.h >= 1 - e ? H + bl : (b.y + b.h) * H;
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

/* ───────────────────────── Book helpers ───────────────────────── */

export const uid = () => Math.random().toString(36).slice(2, 10);

export function newPage(layoutId = 'full-bleed', photos = []) {
  const n = slotCount(layoutById(layoutId));
  return { id: uid(), layout: layoutId, slots: Array.from({ length: n }, (_, i) => emptySlot(photos[i])) };
}
export const emptySlot = (photo = null) => ({ photo, fit: 'fill', zoom: 1, x: 0.5, y: 0.5 });

/** Switch layout, keeping photos in order (extras are kept hidden at the end so nothing is lost). */
export function setLayout(page, layoutId) {
  const n = slotCount(layoutById(layoutId));
  const filled = page.slots.filter((s) => s.photo);
  const slots = Array.from({ length: n }, (_, i) => filled[i] ? { ...filled[i] } : emptySlot());
  return { ...page, layout: layoutId, slots, overflow: filled.slice(n).map((s) => s.photo) };
}

/** Resize the book. Margins/gaps scale with the page when `scaleSpacing` (A5 → A4 keeps the same look). */
export function resizeBook(book, size, scaleSpacing = true) {
  const k = Math.sqrt((size.w * size.h) / (book.size.w * book.size.h));
  const s = (v) => (v == null || !scaleSpacing ? v : +(v * k).toFixed(2));
  return {
    ...book,
    size,
    defaults: { ...book.defaults, margin: s(book.defaults.margin), gap: s(book.defaults.gap),
      ...(book.defaults.mat ? { mat: { ...book.defaults.mat, side: s(book.defaults.mat.side), bottom: s(book.defaults.mat.bottom) } } : {}) },
    pages: book.pages.map((p) => ({ ...p, margin: s(p.margin), gap: s(p.gap) })),
  };
}

export function newBook(name, size) {
  return {
    version: 1,
    name,
    size,
    bleed: 3,
    defaults: { margin: 12, gap: 4, background: '#ffffff' },
    sources: [],
    photos: {},
    pages: [newPage('full-bleed')],
  };
}

/** A look's cover (or any of its pages) as a small book, for previews. */
export function lookPreview(look, size, words = {}) {
  const k = Math.sqrt((size.w * size.h) / (210 * 297));
  const w = { title: words.title || look.title, sub: words.sub || look.sub, section: 'January' };
  const say = (t) => t.replace(/\{(title|sub|section)\}/g, (_, x) => w[x]).replaceAll('{year}', words.year || new Date().getFullYear());
  const page = (p) => ({ ...newPage(p.layout), ...p, id: uid(), texts: (p.texts || []).map((t) => ({ ...t, id: uid(), text: say(t.text) })) });
  const inside = Object.entries(look.layouts).sort((a, b) => b[1] - a[1]).map(([id]) => page({ layout: id }));
  return {
    size, bleed: 0, photos: {}, pages: [page(look.cover), ...inside.slice(0, 3)],
    defaults: { margin: look.margin * k, gap: look.gap * k, background: look.background, mat: look.mat ? { ...look.mat, side: look.mat.side * k, bottom: look.mat.bottom * k } : null },
  };
}
