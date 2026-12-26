// Headless walk through the app: node scripts/ui-test.mjs [baseUrl] [photoFolder]
// Makes its own throwaway book (moved to ~/PhotoBooks/.trash afterwards) and saves screenshots in /tmp.
import { chromium } from 'playwright';
import assert from 'node:assert/strict';
const [base = 'http://localhost:4848', folder] = process.argv.slice(2);
const api = (p, o = {}) => fetch(base + p, { ...o, headers: { 'Content-Type': 'application/json' } }).then((r) => r.json());
const b = await chromium.launch({ channel: process.env.CHANNEL });
const pg = await b.newPage({ viewport: { width: 1500, height: 900 } });
pg.setDefaultTimeout(8000);
const errors = [];
pg.on('pageerror', (e) => errors.push(e.message));
pg.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
let id;
try {
  await pg.goto(base); await pg.waitForSelector('.grid'); await pg.waitForTimeout(700);
  await pg.screenshot({ path: '/tmp/folio-home.png' });
  await pg.route('**/api/pick-folder', (r) => r.fulfill({ json: { path: folder } }));
  await pg.locator('header button:has-text("New book")').click();
  await pg.locator('.look input[type=text]').first().fill('UI test book');
  await pg.locator('button:has-text("Folder on this Mac")').click();
  await pg.locator('.looks .card:has-text("Scrapbook")').click(); await pg.waitForTimeout(400);
  await pg.screenshot({ path: '/tmp/folio-new.png' });
  await pg.locator('button:has-text("Build from")').click();
  await pg.waitForSelector('.ed', { timeout: 40000 }); id = location_id(pg.url());
  const made = await api(`/api/books/${id}`);
  assert.equal(made.look, 'scrap'); assert.equal(made.pages.length % 4, 0); assert.ok(made.sources.length === 1);
  // words: add, type, drag, undo
  await pg.locator('button:has-text("Add words")').click();
  await pg.locator('.insp textarea').fill('Hello\nthere');
  const t = pg.locator('.pagewrap.cur .text.sel'); const bx = await t.boundingBox();
  await pg.mouse.move(bx.x + 10, bx.y + 10); await pg.mouse.down(); await pg.mouse.move(bx.x + 60, bx.y + 90, { steps: 4 }); await pg.mouse.up();
  await pg.waitForTimeout(900);
  let now = await api(`/api/books/${id}`); const w = now.pages[0].texts.at(-1);
  assert.equal(w.text, 'Hello\nthere'); assert.ok(w.y > 0.55, 'words moved');
  // turn a photo
  await pg.locator('.pagewrap.cur .slot').first().click(); await pg.locator('button:has-text("Turn")').click(); await pg.waitForTimeout(900);
  now = await api(`/api/books/${id}`); assert.equal(now.pages[0].slots[0].turn, 1);
  await pg.screenshot({ path: '/tmp/folio-editor.png' });
  // change the look, then undo
  await pg.keyboard.press('Escape'); await pg.locator('.top button:has-text("Looks")').click();
  await pg.locator('.looks .card:has-text("Contact Sheet")').click(); await pg.locator('button:has-text("Apply look")').click();
  await pg.waitForSelector('.modal', { state: 'detached', timeout: 40000 }); await pg.waitForTimeout(900);
  assert.equal((await api(`/api/books/${id}`)).look, 'film');
  await pg.locator('button[title^="Undo"]').click(); await pg.waitForTimeout(900);
  assert.equal((await api(`/api/books/${id}`)).look, 'scrap');
  // export
  await pg.locator('button:has-text("Export PDF")').click(); await pg.locator('.modal button:has-text("Preview to share")').click();
  await pg.locator('.modal button:has-text("Export")').last().click();
  await pg.waitForSelector('text=Show in Finder', { timeout: 60000 });
  assert.deepEqual(errors, []);
  console.log('ok');
} catch (e) { await pg.screenshot({ path: '/tmp/folio-fail.png' }); console.log('FAILED', e.message, errors); process.exitCode = 1; }
finally { if (id) await api(`/api/books/${id}`, { method: 'DELETE' }); await b.close(); }
function location_id(u) { return u.split('#/book/')[1]; }
