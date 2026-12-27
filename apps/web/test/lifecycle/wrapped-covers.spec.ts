import { test, expect } from '@playwright/test';
import { useViteServer } from './viteServer';

const site = useViteServer();

test('Wrapped draws its pictures from resized covers, never the originals', async ({ page }) => {
  // The WebGL backdrop is slow to draw in software and plays no part here.
  await page.addInitScript(() => { HTMLCanvasElement.prototype.getContext = () => null; });
  const drawn: string[] = [];
  await page.route('**/api/books/*/cover?*', route => {
    // The share card's own copies fail here, so the pictures stay on their addresses.
    if (route.request().resourceType() !== 'image') return route.fulfill({ status: 404 });
    drawn.push(route.request().url());
    return route.fulfill({ contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96"><rect width="96" height="96" fill="#822"/></svg>' });
  });
  await page.goto(`${site.url}test/wrapped-covers.html`);
  const hero = page.locator('.wrapped-hero-cover img');
  const wall = page.locator('.wrapped-wall img');
  const seen = { hero: 0, wall: 0 };
  await expect(page.locator('.wrapped-slide').first()).toBeAttached();
  for (let slide = 0; slide < 25 && !(seen.hero && seen.wall); slide++) {
    for (const source of await hero.evaluateAll(images => images.map(image => image.getAttribute('src')))) {
      expect(source).toContain('size=display');
      expect(source).not.toContain('size=thumb');
      seen.hero++;
    }
    for (const source of await wall.evaluateAll(images => images.map(image => image.getAttribute('src')))) {
      expect(source).toContain('size=thumb');
      seen.wall++;
    }
    await page.keyboard.press('ArrowRight');
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  }
  expect(seen.hero).toBeGreaterThan(0);
  expect(seen.wall).toBeGreaterThanOrEqual(8);
  expect(drawn.length).toBeGreaterThan(0);
  expect(drawn.filter(url => !/size=(?:display|thumb)/.test(url))).toEqual([]);
});
