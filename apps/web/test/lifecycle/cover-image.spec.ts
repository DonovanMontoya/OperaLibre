import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';

declare global {
  interface Window {
    coverFixture: { loads: string[]; mount: (source: string, preview?: string) => boolean; show: (source: string) => boolean; rerender: () => void };
  }
}

const site = useViteServer();
const svg = (fill: string) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="300" height="480"><rect width="300" height="480" fill="${fill}"/></svg>`;

async function open(page: Page) {
  await page.route('**/art/*.svg', route => route.fulfill({
    contentType: 'image/svg+xml', headers: { 'cache-control': 'max-age=3600' },
    body: svg(route.request().url().includes('red') ? '#822' : '#228'),
  }));
  await page.goto(`${site.url}test/cover-image.html`);
  await page.waitForFunction(() => 'coverFixture' in window);
}

// The page already holds the image, as the shelf does for the cover a book's page shows.
async function preload(page: Page, path: string) {
  await page.evaluate(async source => {
    const image = new Image();
    image.src = source;
    document.body.append(image);
    await image.decode();
  }, `${site.url}${path}`);
}

const settle = (page: Page) => page.evaluate(() => new Promise(resolve =>
  requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(resolve, 150)))));

test('a cover the page already holds is shown in the first frame and reports onLoad once', async ({ page }) => {
  await open(page);
  await preload(page, 'art/red.svg');
  const source = `${site.url}art/red.svg`;
  expect(await page.evaluate(src => window.coverFixture.mount(src), source)).toBe(true);
  expect(await page.evaluate(() => [...window.coverFixture.loads])).toEqual([source]);
  await settle(page);
  // The image's own load event still fires afterwards; it must not report again.
  await page.evaluate(() => window.coverFixture.rerender());
  await settle(page);
  expect(await page.evaluate(() => [...window.coverFixture.loads])).toEqual([source]);
  await expect(page.locator('.cover-art-frame')).toHaveClass(/is-instant/);
  const ratio = await page.locator('.cover-art-frame').evaluate(element =>
    getComputedStyle(element).getPropertyValue('--cover-art-ratio').trim());
  expect(Number(ratio)).toBeCloseTo(300 / 480, 3);
});

test('a cover that has to load reports onLoad once, from its load event', async ({ page }) => {
  await open(page);
  const source = `${site.url}art/blue.svg`;
  expect(await page.evaluate(src => window.coverFixture.mount(src), source)).toBe(false);
  await expect(page.locator('.cover-art-frame')).toHaveClass(/is-loaded/);
  await page.evaluate(() => window.coverFixture.rerender());
  await settle(page);
  expect(await page.evaluate(() => [...window.coverFixture.loads])).toEqual([source]);
});

test('a mounted cover handed art the page already holds shows it in the same commit, once', async ({ page }) => {
  await open(page);
  const first = `${site.url}art/blue.svg`;
  const second = `${site.url}art/red.svg`;
  await page.evaluate(src => window.coverFixture.mount(src), first);
  await expect(page.locator('.cover-art-frame')).toHaveClass(/is-loaded/);
  await preload(page, 'art/red.svg');
  expect(await page.evaluate(src => window.coverFixture.show(src), second)).toBe(true);
  await settle(page);
  await page.evaluate(() => window.coverFixture.rerender());
  await settle(page);
  expect(await page.evaluate(() => [...window.coverFixture.loads])).toEqual([first, second]);
});

test('the small cover the page holds stands in until the large one arrives', async ({ page }) => {
  await open(page);
  await preload(page, 'art/red.svg');
  let send = () => {};
  const held = new Promise<void>(resolve => { send = resolve; });
  await page.route('**/art/slow-blue.svg', async route => {
    await held;
    await route.fulfill({ contentType: 'image/svg+xml', body: svg('#228') });
  });
  const small = `${site.url}art/red.svg`;
  const large = `${site.url}art/slow-blue.svg`;
  expect(await page.evaluate(([src, preview]) => window.coverFixture.mount(src, preview), [large, small] as const)).toBe(true);
  const images = page.locator('.cover-art-frame img');
  await expect(images).toHaveCount(2);
  // Standing in is not the cover having loaded.
  expect(await page.evaluate(() => [...window.coverFixture.loads])).toEqual([]);
  send();
  await expect(images).toHaveCount(1);
  await expect(images).toHaveAttribute('src', large);
  expect(await page.evaluate(() => [...window.coverFixture.loads])).toEqual([large]);
});
