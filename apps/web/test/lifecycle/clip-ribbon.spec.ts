import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import { library, wav } from '../performance/fixtures';

const site = useViteServer();
const RIBBON = 'Save a clip of the last 30 seconds and the next 10';
const svg = (width: number, height: number) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}"><rect width="100%" height="100%" fill="#357"/></svg>`;

async function play(page: Page, shell: 'web' | 'iPhone' | 'iPad' | 'android', art: [number, number]) {
  const books = library(1);
  const book = books[0];
  book.coverArtUrl = '/fixture-cover.svg';
  book.chapters = [{ id: 'chapter', title: 'A beginning', trackId: book.tracks[0].id, trackIndex: 0, startSeconds: 0, endSeconds: 240, source: 'embedded' }];
  book.progress = { status: 'inProgress', bookPositionSeconds: 60, durationSeconds: 240, remainingSeconds: 180, percentComplete: 25, updatedAt: '1700000001' };
  const user = { id: 'ribbon-reader', username: 'Reader', isAdmin: false, isOwner: false, allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
  await page.addInitScript(() => {
    localStorage.setItem('operalibre.serverUrl', location.origin);
    localStorage.setItem('operalibre.serverType', 'operalibre');
    if (localStorage.getItem('operalibre.clippingEnabled') === null) localStorage.setItem('operalibre.clippingEnabled', '1');
  });
  if (shell === 'iPad') await page.addInitScript(() => Object.defineProperty(navigator, 'userAgent', { value: 'iPad' }));
  await page.route('**/fixture-cover*', route => route.fulfill({ contentType: 'image/svg+xml', body: svg(...art) }));
  await page.route('**/fixture.wav*', route => route.fulfill({ contentType: 'audio/wav', body: wav() }));
  await page.route('**/api/**', route => {
    const path = new URL(route.request().url()).pathname;
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') body = books;
    else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
    else if (path === '/api/me/libro') body = { connected: false, accounts: [], books: [], jobs: [] };
    else if (path.endsWith('/clips')) body = route.request().method() === 'POST'
      ? { ...route.request().postDataJSON(), bookId: book.id, createdAt: '2026-10-01T00:00:00Z', updatedAt: '2026-10-01T00:00:00Z' }
      : { clips: [], canExportAudio: false };
    else if (path.endsWith('/progress')) body = null;
    return route.fulfill({ json: body });
  });
  await page.goto(shell === 'web' ? site.url : `${site.url}test/duo-shell.html?platform=${shell === 'android' ? 'android' : 'ios'}`);
  const cover = page.locator('.native-now-artwork > .large-cover.is-loaded');
  await page.locator('.book-row').first().waitFor({ state: 'attached' });
  // A phone reopens on the player when it has a book in hand.
  if (!await page.locator('.native-now-playing').isVisible()) {
    const openLibrary = page.getByRole('button', { name: 'Open library', exact: true });
    if (await openLibrary.isVisible()) await openLibrary.click();
    // The apps open the book's page first; the web page is already beside the shelf.
    if (shell !== 'web') await page.locator('.book-row').first().click();
    await page.getByRole('button', { name: `Play ${book.title}`, exact: true }).first().click();
  }
  await expect(cover).toBeVisible();
  // A slow run scrolls the page to reach the buttons above; every measurement starts from the top.
  await cover.evaluate(element => {
    for (let parent = element.parentElement; parent; parent = parent.parentElement) parent.scrollTop = 0;
  });
}

const boxes = (page: Page) => page.locator('.native-now-artwork').evaluate(async artwork => {
  await Promise.all(document.getAnimations().map(animation => animation.finished.catch(() => undefined)));
  await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const box = (element: Element | null) => {
    if (!element) return null;
    const { left, right, top, bottom, width, height } = element.getBoundingClientRect();
    return { left, right, top, bottom, width, height };
  };
  return { cover: box(artwork.querySelector('.large-cover'))!, ribbon: box(artwork.querySelector('.native-cover-clip')),
    notice: box(artwork.querySelector('.native-cover-clip-notice')) };
});

async function expectRibbonOnCover(page: Page) {
  const { cover, ribbon } = await boxes(page);
  expect(ribbon!.left).toBeGreaterThanOrEqual(cover.left);
  expect(ribbon!.right).toBeLessThanOrEqual(cover.right + 0.5);
  expect(cover.right - ribbon!.right).toBeLessThanOrEqual(16);
  expect(Math.abs(ribbon!.top - cover.top)).toBeLessThanOrEqual(3);
  expect(ribbon!.bottom).toBeLessThan(cover.bottom);
}

const layouts = [
  ['web', 390, 844], ['web', 768, 1024], ['web', 820, 1180], ['web', 1024, 768], ['web', 1180, 820], ['web', 1280, 640],
  ['web', 1440, 900], ['web', 1920, 1080], ['web', 844, 390],
  ['iPhone', 402, 874], ['iPhone', 375, 667], ['iPhone', 874, 402],
  ['iPad', 834, 1194], ['iPad', 1194, 834], ['iPad', 744, 1133], ['iPad', 1133, 744], ['iPad', 1376, 1032], ['iPad', 507, 1032],
  ['android', 412, 915], ['android', 1280, 800], ['android', 800, 1280]
] as const;

for (const [shell, width, height] of layouts) {
  for (const art of [[600, 600], [400, 600]] as [number, number][]) {
    test(`${shell} ${width}x${height} keeps its cover and hangs the clip ribbon on ${art.join(':')} art`, async ({ page }) => {
      await page.setViewportSize({ width, height });
      await page.emulateMedia({ reducedMotion: 'reduce' });
      await play(page, shell, art);
      await expectRibbonOnCover(page);
      const on = (await boxes(page)).cover;

      await page.getByRole('button', { name: RIBBON, exact: true }).click();
      await expect(page.locator('.native-cover-clip-notice')).toBeVisible();
      const saved = await boxes(page);
      expect(saved.cover).toEqual(on);
      expect(saved.notice!.top).toBeGreaterThanOrEqual(0);
      expect(saved.notice!.left).toBeGreaterThanOrEqual(0);
      expect(saved.notice!.right).toBeLessThanOrEqual(width);

      // Turning the device and back leaves the ribbon where it belongs.
      await page.setViewportSize({ width: height, height: width });
      if (await page.locator('.native-now-artwork').isVisible()) await expectRibbonOnCover(page);
      await page.setViewportSize({ width, height });
      await expectRibbonOnCover(page);

      await page.evaluate(() => localStorage.setItem('operalibre.clippingEnabled', '0'));
      await play(page, shell, art);
      await expect(page.locator('.native-cover-clip')).toHaveCount(0);
      const off = (await boxes(page)).cover;
      for (const side of ['left', 'top', 'width', 'height'] as const) expect(off[side]).toBeCloseTo(on[side], 0);
    });
  }
}
