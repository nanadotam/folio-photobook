// Folio local server: serves the editor and gives it access to this Mac's folders, Google Drive, and the PDF exporter.
// Binds to localhost only. `npm run dev` runs Vite inside this process with hot reload; `npm start` serves dist/.
import http from 'node:http';
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import os from 'node:os';
import { execFile } from 'node:child_process';
import { ROOT, PORT, BOOKS_DIR, FONTS_DIR, GOOGLE_API_KEY, IMAGE_EXT, driveMount } from './config.js';
import { listBooks, createBook, loadBook, saveBook, deleteBook, importFile, bookDir } from './books.js';
import { listFolder, localThumb, pixelSize, localId } from './images.js';
import { listDriveFolder, folderIdFrom, driveThumb, driveOriginal, hasOriginal } from './drive.js';
import { exportBook } from './export.js';
import { startJob, streamJobs, pool } from './jobs.js';

const DEV = process.argv.includes('--dev');

const send = (res, code, body) => {
  res.writeHead(code, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify(body));
};
const readJson = async (req) => {
  let s = '';
  for await (const c of req) s += c;
  return s ? JSON.parse(s) : {};
};
const sendFile = (res, file, type, cache = 'no-cache', extra = {}) => {
  res.writeHead(200, { 'Content-Type': type, 'Cache-Control': cache, ...extra });
  fs.createReadStream(file).pipe(res);
};
const MIME = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.svg': 'image/svg+xml', '.woff2': 'font/woff2', '.woff': 'font/woff', '.ttf': 'font/ttf', '.otf': 'font/otf', '.png': 'image/png', '.jpg': 'image/jpeg', '.pdf': 'application/pdf', '.json': 'application/json' };

const routes = [];
const on = (method, pattern, fn) => routes.push({ method, re: new RegExp('^' + pattern.replace(/:(\w+)/g, '(?<$1>[^/]+)') + '$'), fn });

on('GET', '/api/health', async () => ({ ok: true, booksDir: BOOKS_DIR, driveKey: !!GOOGLE_API_KEY, driveMount: driveMount(), home: os.homedir() }));

/* books */
on('GET', '/api/books', () => listBooks());
on('POST', '/api/books', async (req) => { const { name, size } = await readJson(req); return createBook(name || 'Untitled book', size); });
on('GET', '/api/books/:id', (req, p) => loadBook(p.id));
on('PUT', '/api/books/:id', async (req, p) => { await saveBook(p.id, await readJson(req)); return { ok: true, savedAt: Date.now() }; });
on('DELETE', '/api/books/:id', async (req, p) => { await deleteBook(p.id); return { ok: true }; });

// Files dragged in from Finder (the browser can't tell us their path) are copied into the book's imported/ folder.
on('POST', '/api/books/:id/import', async (req, p) => {
  const name = decodeURIComponent(req.headers['x-filename'] || 'photo.jpg');
  if (!IMAGE_EXT.test(name)) throw Object.assign(new Error('Not a photo'), { code: 400 });
  const file = await importFile(p.id, name, req);
  return { id: localId(file), type: 'local', path: file, name: path.basename(file), folder: '', mtime: Date.now() };
});

on('GET', '/api/books/:id/exports', async (req, p) => {
  const dir = path.join(bookDir(p.id), 'exports');
  const names = await fsp.readdir(dir).catch(() => []);
  const out = [];
  for (const n of names.filter((n) => n.endsWith('.pdf'))) {
    const st = await fsp.stat(path.join(dir, n));
    out.push({ name: n, bytes: st.size, at: st.mtimeMs, file: path.join(dir, n) });
  }
  return out.sort((a, b) => b.at - a.at);
});
on('GET', '/api/download', (req, p, url, res) => {
  const file = url.searchParams.get('file');
  const okDir = [BOOKS_DIR, driveMount()].filter(Boolean).some((d) => file.startsWith(d + path.sep));
  if (!okDir || !file.endsWith('.pdf') || !fs.existsSync(file)) return send(res, 404, { error: 'not found' });
  const inline = url.searchParams.has('view');
  sendFile(res, file, 'application/pdf', 'no-cache', { 'Content-Disposition': `${inline ? 'inline' : 'attachment'}; filename*=UTF-8''${encodeURIComponent(path.basename(file))}` });
});

on('POST', '/api/books/:id/export', async (req, p) => {
  const opts = await readJson(req);
  const book = await loadBook(p.id);
  return startJob({ kind: 'export', title: `Exporting ${book.name}`, bookId: p.id }, (job) => exportBook(book, opts, job));
});

/* this Mac */
on('GET', '/api/local/list', async (req, p, url) => {
  const dir = url.searchParams.get('path');
  if (!dir || !fs.existsSync(dir)) throw Object.assign(new Error(`Folder not found: ${dir}`), { code: 404 });
  return { path: dir, name: path.basename(dir), photos: await listFolder(dir, url.searchParams.get('recursive') !== '0') };
});
on('POST', '/api/pick-folder', () => new Promise((ok) => {
  // Native macOS folder picker. `activate` brings the dialog in front of the browser.
  execFile('osascript', ['-e', 'activate', '-e', 'POSIX path of (choose folder with prompt "Choose a folder of photos for your book")'], (err, out) => ok({ path: err ? null : out.trim().replace(/\/$/, '') }));
}));
on('GET', '/api/meta', async (req, p, url) => {
  const file = url.searchParams.get('path');
  if (!IMAGE_EXT.test(file || '')) throw Object.assign(new Error('Not a photo'), { code: 400 });
  return pixelSize(file);
});
on('POST', '/api/reveal', async (req) => { const { path: f } = await readJson(req); execFile('open', ['-R', f]); return { ok: true }; });

/* previews */
on('GET', '/api/thumb', async (req, p, url, res) => {
  const s = Math.min(2400, Math.max(64, +url.searchParams.get('s') || 400));
  let file;
  if (url.searchParams.get('type') === 'drive') file = await driveThumb(url.searchParams.get('id'), s);
  else {
    const f = url.searchParams.get('path');
    if (!IMAGE_EXT.test(f || '')) return send(res, 400, { error: 'not a photo' });
    file = await localThumb(f, s);
  }
  sendFile(res, file, 'image/jpeg', 'private, max-age=604800');
});

// Warm previews for a whole folder in the background, with progress — makes scrolling instant and works offline after.
on('POST', '/api/prefetch', async (req) => {
  const { items = [], sizes = [360], title = 'Preparing previews' } = await readJson(req);
  return startJob({ kind: 'prefetch', title, total: items.length }, async (job) => {
    let failed = 0;
    await pool(items, 4, async (it) => {
      try { for (const s of sizes) await (it.type === 'drive' ? driveThumb(it.driveId, s) : localThumb(it.path, s)); }
      catch { failed++; }
      job.tick(it.name);
    });
    return { failed };
  });
});

/* Google Drive */
on('GET', '/api/drive/list', async (req, p, url) => {
  const id = folderIdFrom(url.searchParams.get('folder') || '');
  if (!id) throw Object.assign(new Error('That doesn’t look like a Google Drive folder link'), { code: 400 });
  return listDriveFolder(id);
});
on('POST', '/api/drive/offline', async (req) => {
  const { items = [], title = 'Downloading originals' } = await readJson(req);
  const todo = items.filter((i) => !hasOriginal(i.driveId));
  return startJob({ kind: 'download', title, total: todo.length }, async (job) => {
    await pool(todo, 3, async (it) => { await driveOriginal(it.driveId).catch(() => {}); job.tick(it.name); });
    return { downloaded: todo.length };
  });
});
on('POST', '/api/drive/status', async (req) => {
  const { ids = [] } = await readJson(req);
  return Object.fromEntries(ids.map((id) => [id, hasOriginal(id)]));
});

on('GET', '/api/jobs/stream', (req, p, url, res) => streamJobs(req, res));

/* your brand fonts, straight from ~/Library/Fonts */
on('GET', '/fonts/:file', (req, p, url, res) => {
  const f = path.join(FONTS_DIR, path.basename(decodeURIComponent(p.file)));
  if (!/\.(ttf|otf|woff2?)$/i.test(f) || !fs.existsSync(f)) { res.writeHead(404); return res.end(); }
  sendFile(res, f, MIME[path.extname(f).toLowerCase()], 'public, max-age=86400');
});

let vite;
if (DEV) {
  const { createServer } = await import('vite');
  vite = await createServer({ root: ROOT, server: { middlewareMode: true }, appType: 'spa' });
}

// The hosted copy of the editor (Vercel) talks to this server; allow it, nothing else is exposed (localhost only).
const ALLOWED = /^(https:\/\/[\w-]+\.vercel\.app|http:\/\/(localhost|127\.0\.0\.1)(:\d+)?)$/;
const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://x');
  const origin = req.headers.origin;
  if (origin && ALLOWED.test(origin)) {
    res.setHeader('Access-Control-Allow-Origin', origin);
    res.setHeader('Access-Control-Allow-Private-Network', 'true');
    res.setHeader('Access-Control-Allow-Headers', 'Content-Type, x-filename');
    res.setHeader('Access-Control-Allow-Methods', 'GET, POST, PUT, DELETE');
  }
  if (req.method === 'OPTIONS') { res.writeHead(204); return res.end(); }
  for (const r of routes) {
    const m = r.method === req.method && r.re.exec(url.pathname);
    if (!m) continue;
    try {
      const out = await r.fn(req, m.groups || {}, url, res);
      if (out !== undefined && !res.headersSent) send(res, 200, out);
    } catch (e) {
      if (!res.headersSent) send(res, e.code && e.code < 600 ? e.code : 500, { error: e.message });
      else res.end();
    }
    return;
  }
  if (url.pathname.startsWith('/api/')) return send(res, 404, { error: 'not found' });
  if (vite) return vite.middlewares(req, res);
  const dist = path.join(ROOT, 'dist');
  let file = path.join(dist, path.normalize(url.pathname));
  if (!file.startsWith(dist) || !fs.existsSync(file) || fs.statSync(file).isDirectory()) file = path.join(dist, 'index.html');
  sendFile(res, file, MIME[path.extname(file)] || 'application/octet-stream', file.includes('/assets/') ? 'public, max-age=31536000, immutable' : 'no-cache');
});

server.listen(PORT, '127.0.0.1', () => {
  console.log(`\n  Folio is running → http://localhost:${PORT}\n  Books folder: ${BOOKS_DIR}\n`);
});
