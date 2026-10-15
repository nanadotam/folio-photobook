import os from 'node:os';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
try { process.loadEnvFile(path.join(ROOT, '.env.local')); } catch {}

export const PORT = +(process.env.PORT || 4848);
/** Where books live. Each book is a folder with book.json, imported/ and exports/. */
export const BOOKS_DIR = process.env.PHOTOBOOK_HOME || path.join(os.homedir(), 'PhotoBooks');
/** Thumbnails, Drive downloads, HEIC conversions. Shared between books, safe to delete. */
export const CACHE_DIR = path.join(BOOKS_DIR, '.cache');
export const FONTS_DIR = path.join(os.homedir(), 'Library', 'Fonts');
export const GOOGLE_API_KEY = process.env.GOOGLE_API_KEY || '';

for (const d of ['thumbs', 'drive', 'heic', 'lists']) fs.mkdirSync(path.join(CACHE_DIR, d), { recursive: true });

/** Google Drive for desktop mount, if present: exports can go there to be shared without uploading anything. */
export function driveMount() {
  const cs = path.join(os.homedir(), 'Library', 'CloudStorage');
  try {
    const names = fs.readdirSync(cs).filter((n) => n.startsWith('GoogleDrive-') && !n.includes('('));
    for (const n of names) {
      const my = path.join(cs, n, 'My Drive');
      if (fs.existsSync(my)) return my;
    }
  } catch {}
  return null;
}

export const IMAGE_EXT = /\.(jpe?g|png|webp|heic|heif|tiff?|avif|gif)$/i;
