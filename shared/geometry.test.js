import fs from 'node:fs';
import test from 'node:test';
import assert from 'node:assert/strict';
import { LAYOUTS, newBook, makeSize, newPage, pageFrames, photoRect, visiblePart, effectiveDpi, resizeBook, setLayout, slotCount } from './geometry.js';

const book = newBook('t', makeSize('a4'));
const near = (a, b, e = 1e-6) => assert.ok(Math.abs(a - b) < e, `${a} ≉ ${b}`);

test('every layout produces its slot count of frames inside the bleed box', () => {
  for (const orient of ['portrait', 'landscape']) {
    const b = { ...book, size: makeSize('a4', orient) };
    for (const l of LAYOUTS) {
      const f = pageFrames(b, newPage(l.id));
      assert.equal(f.length, slotCount(l), l.id);
      for (const r of f) {
        assert.ok(r.w > 0 && r.h > 0, l.id);
        assert.ok(r.x >= -b.bleed - 1e-9 && r.x + r.w <= b.size.w + b.bleed + 1e-9, l.id);
      }
    }
  }
});

test('full bleed extends into the bleed on all sides', () => {
  const [f] = pageFrames(book, newPage('full-bleed'));
  assert.deepEqual([f.x, f.y, f.w, f.h], [-3, -3, 216, 303]);
});

test('bordered single respects margin', () => {
  const [f] = pageFrames(book, newPage('single'));
  assert.deepEqual([f.x, f.y], [12, 12]);
});

test('fill covers frame, focus clamps, crop is consistent', () => {
  const frame = { x: 0, y: 0, w: 100, h: 100 };
  const slot = { fit: 'fill', zoom: 1, x: 0, y: 0.5 };
  const r = photoRect(frame, 2, slot);          // 2:1 photo in a square
  assert.deepEqual([r.w, r.h], [200, 100]);
  near(r.x, 0);                                   // clamped to left edge, no gap
  const v = visiblePart(frame, 2, slot);
  near(v.crop.w, 0.5); near(v.crop.x, 0);
});

test('fit shows whole photo centred', () => {
  const v = visiblePart({ x: 0, y: 0, w: 100, h: 100 }, 2, { fit: 'fit', zoom: 1 });
  near(v.page.h, 50); near(v.page.y, 25); near(v.crop.w, 1);
});

test('dpi', () => {
  // 25.4 mm frame, full 300 px photo => 300 dpi
  assert.equal(effectiveDpi({ x: 0, y: 0, w: 25.4, h: 25.4 }, 1, { fit: 'fill', zoom: 1 }, 300), 300);
});

test('resize scales spacing; layout switch keeps photos', () => {
  const b2 = resizeBook(book, makeSize('a5'));
  assert.ok(b2.defaults.margin < 12);
  const p = setLayout({ ...newPage('grid-2x2', ['a', 'b', 'c']) }, 'two-cols');
  assert.deepEqual(p.slots.map((s) => s.photo), ['a', 'b']);
  assert.deepEqual(p.overflow, ['c']);
});

test('writes parity.json so `cargo test` can check the Rust port gives the same numbers', () => {
  const out = [];
  let k = 0;
  for (const mat of [null, { color: '#ffffff', side: 3, bottom: 11 }]) for (const orient of ['portrait', 'landscape']) for (const l of LAYOUTS) {
    const b = { ...book, size: makeSize('a4', orient), defaults: { ...book.defaults, mat } };
    const page = newPage(l.id);
    page.slots.forEach((s) => { k++; Object.assign(s, { fit: k % 5 ? 'fill' : 'fit', zoom: 1 + (k % 3) * 0.4, x: (k % 7) / 7, y: (k % 4) / 4 }); });
    const aspect = [1.5, 0.75, 1.78, 0.5625][k % 4];
    const frames = pageFrames(b, page);
    out.push({ size: b.size, bleed: b.bleed, defaults: b.defaults, page, aspect, frames, photos: frames.map((f, i) => photoRect(f, aspect, page.slots[i])) });
  }
  const round = (key, v) => (typeof v === 'number' ? +v.toFixed(10) : key === 'id' ? undefined : v);
  fs.writeFileSync(new URL('./parity.json', import.meta.url), JSON.stringify(out, round));
});
