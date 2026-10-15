// Book → print PDF. Every photo is its own placed image (and, in "mask" mode, sits inside a clipping
// path), page colours are plain vector rectangles, and each page carries TrimBox/BleedBox — so the file
// opens cleanly in Illustrator/InDesign/Affinity for further tweaks.
import fsp from 'node:fs/promises';
import path from 'node:path';
import sharp from 'sharp';
import { PDFDocument, rgb, pushGraphicsState, popGraphicsState, rectangle, clip, endPath } from 'pdf-lib';
import { pageFrames, pageStyle, visiblePart, photoRect, PT_PER_MM } from '../shared/geometry.js';
import { bookDir } from './books.js';
import { decodable } from './images.js';
import { driveOriginal, hasOriginal, originalPath } from './drive.js';
import { driveMount } from './config.js';
import { pool } from './jobs.js';

export const PRESETS = {
  print: { dpi: 300, quality: 90, label: 'Print' },
  preview: { dpi: 110, quality: 72, label: 'Preview' },
};

const hex = (h) => {
  const m = /^#?([\da-f]{6})$/i.exec(h || '') ? h.replace('#', '') : 'ffffff';
  return rgb(parseInt(m.slice(0, 2), 16) / 255, parseInt(m.slice(2, 4), 16) / 255, parseInt(m.slice(4, 6), 16) / 255);
};

const fileSafe = (s) => s.replace(/[\/\\:*?"<>|]+/g, '-').trim();

export async function exportBook(book, opts, job) {
  const preset = PRESETS[opts.quality] || PRESETS.print;
  const dpi = +opts.dpi || preset.dpi;
  const mask = opts.mode === 'mask';
  const pageIdx = Array.isArray(opts.pages) && opts.pages.length ? opts.pages : book.pages.map((_, i) => i);
  const pages = pageIdx.map((i) => book.pages[i]).filter(Boolean);
  const { w: W, h: H } = book.size;
  const b = book.bleed || 0;
  const k = PT_PER_MM;
  const warnings = [];

  // 1 — make sure every original is on this Mac.
  const used = [...new Set(pages.flatMap((p) => p.slots.map((s) => s.photo)).filter(Boolean))];
  const needDownload = used.map((id) => book.photos[id]).filter((p) => p?.type === 'drive' && !hasOriginal(p.driveId));
  const slotsTotal = pages.reduce((n, p) => n + p.slots.filter((s) => s.photo).length, 0);
  job.set({ total: needDownload.length + slotsTotal + 1, done: 0, detail: needDownload.length ? `Downloading ${needDownload.length} originals from Google Drive` : 'Preparing' });

  await pool(needDownload, 3, async (p) => {
    try { await driveOriginal(p.driveId); job.tick(`Downloaded ${p.name}`); }
    catch (e) { warnings.push(`${p.name}: ${e.message}`); job.tick(); }
  });

  const sources = new Map();
  async function source(id) {
    if (sources.has(id)) return sources.get(id);
    const p = book.photos[id];
    let file = null;
    if (p?.type === 'drive') file = hasOriginal(p.driveId) ? originalPath(p.driveId) : null;
    else if (p?.path) file = await fsp.access(p.path).then(() => p.path, () => null);
    let out = null;
    if (file) {
      const dec = await decodable(file);
      const m = await sharp(dec).metadata();
      const swap = (m.orientation || 1) >= 5;
      out = { file: dec, w: swap ? m.height : m.width, h: swap ? m.width : m.height };
    } else warnings.push(`Missing photo: ${p?.name || id}${p?.path ? ` (${p.path})` : ''}`);
    sources.set(id, out);
    return out;
  }

  // 2 — lay out pages.
  const pdf = await PDFDocument.create();
  pdf.setTitle(book.name);
  pdf.setCreator('Folio photo book maker');
  pdf.setProducer('Folio');

  for (const [n, page] of pages.entries()) {
    const pg = pdf.addPage([(W + 2 * b) * k, (H + 2 * b) * k]);
    pg.setBleedBox(0, 0, (W + 2 * b) * k, (H + 2 * b) * k);
    pg.setTrimBox(b * k, b * k, W * k, H * k);
    const st = pageStyle(book, page);
    pg.drawRectangle({ x: 0, y: 0, width: (W + 2 * b) * k, height: (H + 2 * b) * k, color: hex(st.background) });

    const frames = pageFrames(book, page);
    // PDF y goes up from the bottom of the bleed box.
    const box = (r) => ({ x: (r.x + b) * k, y: (H + b - r.y - r.h) * k, width: r.w * k, height: r.h * k });

    for (const [i, frame] of frames.entries()) {
      const slot = page.slots[i];
      if (!slot?.photo) continue;
      const src = await source(slot.photo);
      if (!src) { job.tick(); continue; }
      const aspect = src.w / src.h;
      const name = book.photos[slot.photo]?.name || '';
      job.set({ detail: `Page ${n + 1} of ${pages.length} · ${name}` });

      let img, at;
      if (mask) {
        const r = photoRect(frame, aspect, slot);
        const tw = Math.max(1, Math.min(src.w, Math.round((r.w / 25.4) * dpi)));
        img = await sharp(src.file).rotate().resize(tw).jpeg({ quality: preset.quality, mozjpeg: true, chromaSubsampling: '4:4:4' }).toBuffer();
        at = box(r);
      } else {
        const v = visiblePart(frame, aspect, slot);
        if (!v) { job.tick(); continue; }
        const left = Math.max(0, Math.round(v.crop.x * src.w));
        const top = Math.max(0, Math.round(v.crop.y * src.h));
        const cw = Math.max(1, Math.min(src.w - left, Math.round(v.crop.w * src.w)));
        const ch = Math.max(1, Math.min(src.h - top, Math.round(v.crop.h * src.h)));
        const tw = Math.min(cw, Math.round((v.page.w / 25.4) * dpi));
        const th = Math.min(ch, Math.round((v.page.h / 25.4) * dpi));
        img = await sharp(src.file).rotate().extract({ left, top, width: cw, height: ch })
          .resize(tw, th, { fit: 'fill' }).jpeg({ quality: preset.quality, mozjpeg: true, chromaSubsampling: '4:4:4' }).toBuffer();
        at = box(v.page);
        const eff = Math.round(cw / (v.page.w / 25.4));
        if (eff < 150 && opts.quality !== 'preview') warnings.push(`Page ${n + 1}: ${name} prints at ~${eff} DPI (may look soft)`);
      }
      const embedded = await pdf.embedJpg(img);
      if (mask) {
        const c = box(frame);
        pg.pushOperators(pushGraphicsState(), rectangle(c.x, c.y, c.width, c.height), clip(), endPath());
        pg.drawImage(embedded, at);
        pg.pushOperators(popGraphicsState());
      } else pg.drawImage(embedded, at);
      job.tick();
    }
  }

  // 3 — write it.
  job.set({ detail: 'Writing PDF' });
  const bytes = await pdf.save({ useObjectStreams: true });
  const stamp = new Date().toISOString().slice(0, 16).replace('T', ' ').replace(':', '.');
  const fname = fileSafe(`${book.name} — ${preset.label} ${stamp}.pdf`);
  let dir = path.join(bookDir(book.id), 'exports');
  if (opts.dest === 'drive') {
    const m = driveMount();
    if (!m) throw new Error('Google Drive for desktop is not mounted on this Mac');
    dir = path.join(m, 'Photo Books', fileSafe(book.name));
  }
  await fsp.mkdir(dir, { recursive: true });
  const file = path.join(dir, fname);
  await fsp.writeFile(file, bytes);
  job.tick('Done');
  return { file, name: fname, bytes: bytes.length, pages: pages.length, warnings, dest: opts.dest || 'book' };
}
