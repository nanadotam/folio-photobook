// A book is a folder: book.json (layout + where every photo comes from), imported/ (files dropped into the app)
// and exports/ (PDFs). Nothing is uploaded anywhere.
import fs from 'node:fs';
import fsp from 'node:fs/promises';
import path from 'node:path';
import { BOOKS_DIR } from './config.js';
import { newBook } from '../shared/geometry.js';

const slug = (s) => s.toLowerCase().normalize('NFKD').replace(/[^\w\s-]/g, '').trim().replace(/[\s_]+/g, '-').slice(0, 60) || 'book';

export const bookDir = (id) => {
  const d = path.join(BOOKS_DIR, path.basename(id));
  if (!d.startsWith(BOOKS_DIR + path.sep)) throw new Error('bad book id');
  return d;
};

export async function listBooks() {
  const out = [];
  for (const e of await fsp.readdir(BOOKS_DIR, { withFileTypes: true })) {
    if (!e.isDirectory() || e.name.startsWith('.')) continue;
    try {
      const b = JSON.parse(await fsp.readFile(path.join(BOOKS_DIR, e.name, 'book.json'), 'utf8'));
      const cover = b.pages.flatMap((p) => p.slots).find((s) => s.photo)?.photo;
      out.push({ id: e.name, name: b.name, size: b.size, pages: b.pages.length, updatedAt: b.updatedAt, cover: cover ? b.photos[cover] : null, background: b.pages[0]?.background ?? b.defaults.background });
    } catch {}
  }
  return out.sort((a, b) => (b.updatedAt || 0) - (a.updatedAt || 0));
}

export async function createBook(name, size) {
  let id = slug(name), n = 2;
  while (fs.existsSync(path.join(BOOKS_DIR, id))) id = `${slug(name)}-${n++}`;
  const book = { ...newBook(name, size), id, createdAt: Date.now(), updatedAt: Date.now() };
  await fsp.mkdir(path.join(BOOKS_DIR, id, 'imported'), { recursive: true });
  await saveBook(id, book);
  return book;
}

export async function loadBook(id) {
  const b = JSON.parse(await fsp.readFile(path.join(bookDir(id), 'book.json'), 'utf8'));
  return { ...b, id };
}

export async function saveBook(id, book) {
  const file = path.join(bookDir(id), 'book.json');
  const tmp = file + '.tmp';
  await fsp.writeFile(tmp, JSON.stringify({ ...book, id, updatedAt: Date.now() }, null, 2));
  await fsp.rename(tmp, file);
}

export async function deleteBook(id) {
  // Move to .trash rather than delete: a book is hours of work.
  const trash = path.join(BOOKS_DIR, '.trash');
  await fsp.mkdir(trash, { recursive: true });
  await fsp.rename(bookDir(id), path.join(trash, `${id}-${Date.now()}`));
}

export async function importFile(id, name, stream) {
  const dir = path.join(bookDir(id), 'imported');
  await fsp.mkdir(dir, { recursive: true });
  let file = path.join(dir, path.basename(name)), n = 2;
  const { name: base, ext } = path.parse(file);
  while (fs.existsSync(file)) file = path.join(dir, `${base}-${n++}${ext}`);
  await new Promise((ok, fail) => stream.pipe(fs.createWriteStream(file)).on('finish', ok).on('error', fail));
  return file;
}
