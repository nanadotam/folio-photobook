// Headless smoke test: node scripts/ui-test.mjs <baseUrl> <bookId>
import { chromium } from 'playwright';
const [base, id] = process.argv.slice(2);
const b = await chromium.launch();
const pg = await b.newPage({ viewport: { width: 1500, height: 900 } });
pg.on('pageerror', (e) => console.log('PAGEERROR', e.message));
pg.on('console', (m) => m.type() === 'error' && console.log('CONSOLE', m.text()));
await pg.goto(`${base}/`); await pg.waitForTimeout(800);
await pg.screenshot({ path: '/tmp/folio-home.png' });
await pg.goto(`${base}/#/book/${id}`); await pg.waitForTimeout(2500);
// drag first library photo into the first empty frame of page 1
const th = pg.locator('.th').first();
await th.dragTo(pg.locator('.pagewrap.cur .slot').first());
await pg.waitForTimeout(800);
await pg.locator('.lay[title="Feature + two"]').click();
await pg.waitForTimeout(300);
const ths = pg.locator('.th');
await ths.nth(1).dragTo(pg.locator('.pagewrap.cur .slot').nth(1));
await ths.nth(5).dragTo(pg.locator('.pagewrap.cur .slot').nth(2));
await pg.waitForTimeout(1200);
await pg.locator('.pagewrap.cur .slot').nth(0).click();
await pg.waitForTimeout(400);
await pg.screenshot({ path: '/tmp/folio-editor.png' });
await pg.locator('button:has-text("Export PDF")').click();
await pg.locator('.modal button:has-text("Export")').last().click();
await pg.waitForSelector('text=Show in Finder', { timeout: 120000 });
await pg.screenshot({ path: '/tmp/folio-export.png' });
console.log('ok');
await b.close();
