// Shared by the editor (browser) and the PDF exporter (server), so what you see is what prints.
// Everything here works in millimetres, origin top-left of the TRIM box (the finished page edge).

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
   A leaf can carry `aspect` (w/h) to stay that shape, centred in its cell. */

const L = (aspect) => (aspect ? { aspect } : {});
const row = (...parts) => ({ split: 'h', parts: parts.map(norm) });
const col = (...parts) => ({ split: 'v', parts: parts.map(norm) });
const w = (f, node = L()) => ({ f, node });
function norm(p) { return p && p.node ? p : { f: 1, node: p || L() }; }
const grid = (cols, rows) => col(...Array.from({ length: rows }, () => row(...Array.from({ length: cols }, () => L()))));

export const LAYOUTS = [
  // one photo
  { id: 'full-bleed', name: 'Full bleed', kind: 'bleed', tree: L() },
  { id: 'single', name: 'Bordered', kind: 'margin', tree: L() },
  { id: 'gallery', name: 'Gallery', kind: 'gallery', tree: L() },
  { id: 'centred-square', name: 'Centred square', kind: 'gallery', tree: L(1) },
  { id: 'centred-45', name: 'Centred 4:5', kind: 'gallery', tree: L(4 / 5) },
  { id: 'centred-32', name: 'Centred 3:2', kind: 'gallery', tree: L(3 / 2) },
  { id: 'polaroid', name: 'Polaroid', kind: 'polaroid', tree: L() },
  { id: 'top-bleed', name: 'Top two-thirds', kind: 'bleed', tree: col(w(2), w(1, { empty: true })) },
  { id: 'half-left', name: 'Half page', kind: 'bleed', tree: row(w(1), w(1, { empty: true })) },
  // two
  { id: 'two-cols-bleed', name: 'Side by side, borderless', kind: 'bleed', tree: row(L(), L()) },
  { id: 'two-cols', name: 'Side by side', kind: 'margin', tree: row(L(), L()) },
  { id: 'two-rows-bleed', name: 'Stacked, borderless', kind: 'bleed', tree: col(L(), L()) },
  { id: 'two-rows', name: 'Stacked', kind: 'margin', tree: col(L(), L()) },
  { id: 'hero-side', name: 'Large and small', kind: 'margin', tree: row(w(2), w(1)) },
  { id: 'two-squares', name: 'Two squares', kind: 'gallery', tree: row(L(1), L(1)) },
  // three
  { id: 'hero-left-2', name: 'Feature + two', kind: 'margin', tree: row(w(2), w(1, col(L(), L()))) },
  { id: 'hero-left-2-bleed', name: 'Feature + two, borderless', kind: 'bleed', tree: row(w(2), w(1, col(L(), L()))) },
  { id: 'hero-top-2', name: 'Wide top + two', kind: 'margin', tree: col(w(3, L()), w(2, row(L(), L()))) },
  { id: 'three-cols', name: 'Three columns', kind: 'margin', tree: row(L(), L(), L()) },
  { id: 'three-rows', name: 'Three rows', kind: 'margin', tree: col(L(), L(), L()) },
  { id: 'triptych', name: 'Triptych', kind: 'gallery', tree: row(L(3 / 4), L(3 / 4), L(3 / 4)) },
  // four
  { id: 'grid-2x2-bleed', name: 'Grid, borderless', kind: 'bleed', tree: grid(2, 2) },
  { id: 'grid-2x2', name: 'Grid', kind: 'margin', tree: grid(2, 2) },
  { id: 'hero-top-3', name: 'Feature + strip', kind: 'margin', tree: col(w(2, L()), w(1, row(L(), L(), L()))) },
  { id: 'hero-left-3', name: 'Feature + column', kind: 'margin', tree: row(w(2, L()), w(1, col(L(), L(), L()))) },
  { id: 'film-strip', name: 'Film strip', kind: 'gallery', tree: col(L(3 / 2), L(3 / 2), L(3 / 2), L(3 / 2)) },
  // five +
  { id: 'mosaic-5', name: 'Mosaic', kind: 'margin', tree: row(w(1, L()), w(1, col(row(L(), L()), row(L(), L())))) },
  { id: 'grid-3x2', name: 'Six, 3 across', kind: 'margin', tree: grid(3, 2) },
  { id: 'grid-2x3', name: 'Six, 2 across', kind: 'margin', tree: grid(2, 3) },
  { id: 'grid-2x3-bleed', name: 'Six, borderless', kind: 'bleed', tree: grid(2, 3) },
  { id: 'grid-3x3', name: 'Nine', kind: 'margin', tree: grid(3, 3) },
  { id: 'contact-3x4', name: 'Contact sheet', kind: 'gallery', tree: grid(3, 4) },
  { id: 'grid-4x4', name: 'Sixteen', kind: 'margin', tree: grid(4, 4) },
  { id: 'blank', name: 'Blank page', kind: 'margin', tree: { empty: true } },
];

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
    bleed: { margin: 0, gap: 0 },
    margin: { margin: d.margin, gap: d.gap },
    gallery: { margin: Math.max(d.margin * 1.8, short * 0.14), gap: d.gap * 1.5 },
    polaroid: { margin: d.margin * 1.4, gap: d.gap },
  }[layout.kind];
  return {
    margin: page.margin ?? base.margin,
    gap: page.gap ?? base.gap,
    background: page.background ?? d.background,
    bottomExtra: layout.kind === 'polaroid' ? (page.margin ?? base.margin) * 2.6 : 0,
  };
}

/**
 * Frames for a page, in mm, trim-relative. Frames touching a page edge are pushed out by `bleed`
 * so photos print right to the edge after trimming. Returns [{ x, y, w, h, edge }].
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
    const edge = { l: r.x <= eps, t: r.y <= eps, r: r.x + r.w >= W - eps, b: r.y + r.h >= H - eps };
    const x = edge.l ? r.x - bleed : r.x;
    const y = edge.t ? r.y - bleed : r.y;
    return { x, y, w: r.x + r.w + (edge.r ? bleed : 0) - x, h: r.y + r.h + (edge.b ? bleed : 0) - y, edge };
  });
}

/* ───────────────────────── Photo placement inside a frame ─────────────────────────
   slot = { photo, fit: 'fill'|'fit', zoom, x, y }
   fill: photo covers the frame; zoom ≥ 1 enlarges; (x, y) is the photo point (0–1) held at the frame centre.
   fit:  whole photo visible, centred; zoom ≤ 1 shrinks it inside the frame. */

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
    defaults: { ...book.defaults, margin: s(book.defaults.margin), gap: s(book.defaults.gap) },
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
