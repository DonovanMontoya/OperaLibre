// Recapture the website's desktop screenshots from the OperaLibre web app,
// served by a scratch server (see "Website screenshots" in README.md).
//
//   OPERALIBRE_CHECKOUT=/path/to/OperaLibre SERVER=http://192.168.1.20:4983 \
//   SHOTS_USER=alice SHOTS_PASSWORD=... node demo-source/capture-desktop.mjs
//
// The website has no dependencies, so this borrows Playwright (WebKit) from the
// OperaLibre checkout and needs cwebp on PATH. Run it after the phone captures,
// so the library already shows books in progress.
import { execFileSync } from 'node:child_process';
import { mkdir, mkdtemp, rm } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const { OPERALIBRE_CHECKOUT: checkout, SERVER: server, SHOTS_USER: user, SHOTS_PASSWORD: password } = process.env;
if (!checkout || !server || !user || !password) throw new Error('Set OPERALIBRE_CHECKOUT, SERVER, SHOTS_USER and SHOTS_PASSWORD.');
const { webkit } = createRequire(path.join(checkout, 'package.json'))('playwright');

const outDir = fileURLToPath(new URL('../public/assets/screens/', import.meta.url));
const scratch = await mkdtemp(path.join(tmpdir(), 'operalibre-screens-'));
await mkdir(outDir, { recursive: true });

const browser = await webkit.launch();
const page = await (await browser.newContext({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 })).newPage();
const press = (name) => page.getByRole('button', { name, exact: typeof name === 'string' }).first().click({ timeout: 8000 });

async function save(name) {
  await page.waitForTimeout(600);
  const png = path.join(scratch, `${name}.png`);
  await page.screenshot({ path: png });
  execFileSync('cwebp', ['-quiet', '-q', '84', '-resize', '2160', '0', png, '-o', path.join(outDir, `${name}.webp`)]);
  console.log(`${name}.webp`);
}

// Selecting a book scrolls the library to it; put the list back at the top for the capture.
const libraryToTop = () => page.evaluate(() => {
  for (let node = document.querySelector('input[placeholder^="Search"]'); node; node = node.parentElement) node.scrollTop = 0;
});

await page.goto(server);
await page.locator('input').first().fill(server);
await press('Test & connect');
await page.locator('input').nth(0).fill(user);
await page.locator('input').nth(1).fill(password);
await press('Sign in');

await press(/Treasure Island/);
await save('desktop-book');

await press("Play Alice's Adventures in Wonderland");
await page.waitForTimeout(2500);
// Start from the top of the excerpt so the same sentences are on screen each run.
for (let i = 0; i < 4; i += 1) await press('Rewind 15 seconds');
await page.waitForTimeout(9000);
await page.evaluate(() => { for (const node of document.querySelectorAll('*')) if (node.scrollTop > 0) node.scrollTop = 0; });
await save('desktop-player');

await press('Read along');
await press('Follow narration');
await page.waitForTimeout(6000);
await libraryToTop();
await save('desktop-reader');
await press('Pause');

await browser.close();
await rm(scratch, { recursive: true, force: true });
