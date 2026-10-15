// Google Drive as a free photo bucket: folders shared "Anyone with the link" + an API key (same setup as FrameTV).
// Listings and previews are cached on disk so a book still opens offline; originals download only when needed.
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import { CACHE_DIR, GOOGLE_API_KEY } from './config.js';
import { thumbFromFile } from './images.js';

const API = 'https://www.googleapis.com/drive/v3';

export function folderIdFrom(input) {
  const s = String(input).trim();
  const m = s.match(/\/folders\/([\w-]+)/) || s.match(/[?&]id=([\w-]+)/);
  if (m) return m[1];
  return /^[\w-]{15,}$/.test(s) ? s : null;
}

function need() {
  if (!GOOGLE_API_KEY) throw new Error('No GOOGLE_API_KEY in .env.local');
}

async function api(pathname, params) {
  need();
  const qs = new URLSearchParams({ key: GOOGLE_API_KEY, supportsAllDrives: 'true', includeItemsFromAllDrives: 'true', ...params });
  const res = await fetch(`${API}/${pathname}?${qs}`);
  if (!res.ok) {
    const t = await res.text();
    if (res.status === 404) throw new Error('Folder not found. Is it shared as "Anyone with the link"?');
    throw new Error(`Google Drive ${res.status}: ${t.slice(0, 200)}`);
  }
  return res.json();
}

async function children(folderId, q) {
  const files = [];
  let pageToken;
  do {
    const data = await api('files', {
      q: `'${folderId}' in parents and trashed = false and (${q})`,
      fields: 'nextPageToken,files(id,name,mimeType,size,modifiedTime,imageMediaMetadata(width,height,rotation,time))',
      pageSize: '1000', orderBy: 'name_natural', ...(pageToken ? { pageToken } : {}),
    });
    files.push(...(data.files || []));
    pageToken = data.nextPageToken;
  } while (pageToken);
  return files;
}

/** Photos in a shared folder and its subfolders. Falls back to the last saved listing when offline. */
export async function listDriveFolder(folderId, onFolder) {
  const cacheFile = path.join(CACHE_DIR, 'lists', `${folderId}.json`);
  try {
    const meta = await api(`files/${folderId}`, { fields: 'id,name' });
    const photos = [];
    const walk = async (id, rel, depth) => {
      onFolder?.(rel || meta.name);
      const kids = await children(id, "mimeType contains 'image/' or mimeType = 'application/vnd.google-apps.folder'");
      for (const f of kids) {
        if (f.mimeType === 'application/vnd.google-apps.folder') { if (depth < 5) await walk(f.id, rel ? `${rel}/${f.name}` : f.name, depth + 1); continue; }
        const m = f.imageMediaMetadata || {};
        const rot = m.rotation === 1 || m.rotation === 3;
        photos.push({
          id: 'd:' + f.id, type: 'drive', driveId: f.id, name: f.name, folder: rel, mime: f.mimeType,
          bytes: +f.size || 0, px: m.width ? { w: rot ? m.height : m.width, h: rot ? m.width : m.height } : null,
          mtime: Date.parse(m.time?.replace(/^(\d+):(\d+):(\d+)/, '$1-$2-$3') || f.modifiedTime) || 0,
        });
      }
    };
    await walk(folderId, '', 0);
    const result = { folderId, name: meta.name, photos, fetchedAt: Date.now() };
    await fsp.writeFile(cacheFile, JSON.stringify(result));
    return result;
  } catch (e) {
    if (fs.existsSync(cacheFile)) return { ...JSON.parse(await fsp.readFile(cacheFile, 'utf8')), offline: true, error: e.message };
    throw e;
  }
}

export const originalPath = (id) => path.join(CACHE_DIR, 'drive', id);
export const hasOriginal = (id) => fs.existsSync(originalPath(id));

const downloading = new Map();
/** Full-quality original, downloaded once into the cache. onProgress(bytesSoFar, totalBytes). */
export function driveOriginal(id, onProgress) {
  const out = originalPath(id);
  if (fs.existsSync(out)) return Promise.resolve(out);
  if (downloading.has(id)) return downloading.get(id);
  const p = (async () => {
    need();
    const res = await fetch(`${API}/files/${id}?alt=media&supportsAllDrives=true&key=${GOOGLE_API_KEY}`);
    if (!res.ok) throw new Error(`Download failed (${res.status}) for ${id}`);
    const total = +res.headers.get('content-length') || 0;
    const tmp = out + '.part';
    const fh = await fsp.open(tmp, 'w');
    let got = 0;
    try {
      for await (const chunk of res.body) { await fh.write(chunk); got += chunk.length; onProgress?.(got, total); }
    } finally { await fh.close(); }
    await fsp.rename(tmp, out);
    return out;
  })().finally(() => downloading.delete(id));
  downloading.set(id, p);
  return p;
}

const thumbing = new Map();
/** Preview from Google's thumbnail service (tiny download), cached on disk. */
export function driveThumb(id, size) {
  const out = path.join(CACHE_DIR, 'thumbs', `d-${id}-${size}.jpg`);
  if (fs.existsSync(out)) return Promise.resolve(out);
  if (thumbing.has(out)) return thumbing.get(out);
  const p = (async () => {
    // If the original is already here (exported before), don't touch the network.
    if (hasOriginal(id)) return thumbFromFile(originalPath(id), out, size);
    const res = await fetch(`https://drive.google.com/thumbnail?id=${id}&sz=w${size}-h${size}`, { redirect: 'follow' });
    const type = res.headers.get('content-type') || '';
    if (!res.ok || !type.startsWith('image/')) {
      // No Google thumbnail (rare: some HEIC/TIFF) — fetch the original once and make our own.
      return thumbFromFile(await driveOriginal(id), out, size);
    }
    await fsp.writeFile(out + '.part', Buffer.from(await res.arrayBuffer()));
    await fsp.rename(out + '.part', out);
    return out;
  })().finally(() => thumbing.delete(out));
  thumbing.set(out, p);
  return p;
}
