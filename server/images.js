// Reading photos from this Mac: listing folders, previews, pixel sizes. HEIC goes through macOS `sips`
// because sharp's prebuilt libvips can't decode it.
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import sharp from 'sharp';
import { CACHE_DIR, IMAGE_EXT } from './config.js';

const run = promisify(execFile);
sharp.concurrency(2);
export const hash = (s) => createHash('sha1').update(s).digest('hex').slice(0, 16);
export const localId = (p) => 'l:' + hash(p);

/** Images in a folder (optionally its subfolders), newest structure first by name. */
export async function listFolder(dir, recursive = true, limit = 8000) {
  const out = [];
  async function walk(d, depth) {
    let entries;
    try { entries = await fsp.readdir(d, { withFileTypes: true }); } catch { return; }
    entries.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
    for (const e of entries) {
      if (out.length >= limit) return;
      if (e.name.startsWith('.')) continue;
      const p = path.join(d, e.name);
      if (e.isDirectory()) { if (recursive && depth < 6) await walk(p, depth + 1); }
      else if (IMAGE_EXT.test(e.name)) {
        const st = await fsp.stat(p).catch(() => null);
        if (st) out.push({ id: localId(p), type: 'local', path: p, name: e.name, folder: path.relative(dir, d), mtime: st.mtimeMs, bytes: st.size });
      }
    }
  }
  await walk(dir, 0);
  return out;
}

const isHeic = (p) => /\.(heic|heif)$/i.test(p);

/** A path sharp can read. HEIC is converted once to a full-size JPEG in the cache. */
export async function decodable(p) {
  if (!isHeic(p)) return p;
  const st = await fsp.stat(p);
  const out = path.join(CACHE_DIR, 'heic', hash(p + st.mtimeMs) + '.jpg');
  if (!fs.existsSync(out)) await run('sips', ['-s', 'format', 'jpeg', '-s', 'formatOptions', '95', p, '--out', out]);
  return out;
}

/** Oriented pixel size. */
export async function pixelSize(p) {
  const m = await sharp(await decodable(p)).metadata();
  const swap = (m.orientation || 1) >= 5;
  return { w: swap ? m.height : m.width, h: swap ? m.width : m.height };
}

const inflight = new Map();
/** Cached JPEG preview, longest side `size`. Returns the cache path. */
export async function localThumb(p, size) {
  const st = await fsp.stat(p);
  const out = path.join(CACHE_DIR, 'thumbs', `l-${hash(p + st.mtimeMs)}-${size}.jpg`);
  if (fs.existsSync(out)) return out;
  if (inflight.has(out)) return inflight.get(out);
  const job = (async () => {
    let src = p;
    if (isHeic(p)) {
      // Quick path: let sips make the small preview directly instead of converting the whole photo.
      const tmp = out + '.tmp.jpg';
      await run('sips', ['-s', 'format', 'jpeg', '-Z', String(size), p, '--out', tmp]);
      src = tmp;
    }
    await sharp(src).rotate().resize(size, size, { fit: 'inside', withoutEnlargement: true }).jpeg({ quality: 78, mozjpeg: true }).toFile(out + '.part');
    await fsp.rename(out + '.part', out);
    if (src !== p) fsp.rm(src).catch(() => {});
    return out;
  })().finally(() => inflight.delete(out));
  inflight.set(out, job);
  return job;
}

/** Make a JPEG preview of an already-local file (used for Drive originals when Google has no thumbnail). */
export async function thumbFromFile(src, out, size) {
  await sharp(await decodable(src)).rotate().resize(size, size, { fit: 'inside', withoutEnlargement: true }).jpeg({ quality: 78 }).toFile(out);
  return out;
}
