import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import { library } from '../performance/fixtures';

const site = useViteServer();
const COUNT = 600;

async function openShelf(page: Page, view: 'list' | 'grid', width: number) {
  await page.setViewportSize({ width, height: 900 });
  await page.addInitScript(mode => {
    localStorage.setItem('operalibre.serverUrl', location.origin);
    localStorage.setItem('operalibre.viewMode', mode);
  }, view);
  const user = { id: 'shelf-reader', username: 'Reader', isAdmin: false, isOwner: false,
    allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
  await page.route('**/api/**', async route => {
    const path = new URL(route.request().url()).pathname;
    if (path === '/api/profile/wrapped') return route.fulfill({ status: 404, json: { message: 'Not found' } });
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') body = library(COUNT);
    else if (path.endsWith('/progress')) body = null;
    await route.fulfill({ json: body });
  });
  await page.goto(site.url);
  await expect(page.locator('.library-results-summary')).toContainText(`${COUNT} of ${COUNT} books`);
  const open = page.getByRole('button', { name: 'Open library', exact: true });
  if (await open.isVisible()) await open.click();
  await expect(page.locator('.book-row').first()).toBeVisible();
}

/** Every page but the last ends on a full row, and its covers sit on the grid's own columns. */
async function expectWholeRows(page: Page) {
  await expect.poll(() => page.locator('.book-list').evaluate(list => {
    const across = getComputedStyle(list).gridTemplateColumns.split(' ').length;
    const lefts = new Set([...list.querySelectorAll('.book-row')].map(row => Math.round(row.getBoundingClientRect().left)));
    const pages = [...list.querySelectorAll('.shelf-page:not(:last-child):has(.book-row)')];
    return { paged: pages.length > 0, ragged: pages.filter(element => element.querySelectorAll('.book-row').length % across).length,
      aligned: lefts.size === across };
  })).toEqual({ paged: true, ragged: 0, aligned: true });
}

test('the cover grid draws only the covers near the reader, in whole rows', async ({ page }) => {
  await openShelf(page, 'grid', 390);
  await expectWholeRows(page);
  expect(await page.locator('.book-row').count()).toBeLessThan(200);

  const last = page.locator(`[data-book-id="book-${COUNT - 1}"]`);
  await expect(last).toHaveCount(0);
  // WebKit scrolls to the focused book a frame or two later, which would undo End.
  await page.locator('.book-row').first().focus();
  await page.evaluate(async () => { for (let frame = 0; frame < 10; frame++) await new Promise(requestAnimationFrame); });
  await page.keyboard.press('End');
  await expect(last).toBeInViewport();
  await page.locator('.library-pane').evaluate(pane => { pane.scrollTop = 0; });
  await expect(last).toHaveCount(0);

  // Tabbing back from below the shelf lands on the last cover.
  await page.locator('.book-list').evaluate(list => {
    const below = document.createElement('button');
    below.textContent = 'Below the shelf';
    list.after(below);
    below.focus({ preventScroll: true });
  });
  await expect(last).toHaveCount(0);
  await page.keyboard.press('Shift+Tab');
  await expect(last).toBeFocused();
});

test('changing to covers partway down a long shelf keeps the scroll position and draws at once', async ({ page }) => {
  await openShelf(page, 'list', 390);
  const pane = page.locator('.library-pane');
  await pane.evaluate(element => { element.scrollTop = 20_000; });
  await expect(page.locator('[data-book-id="book-174"]')).toBeAttached();
  const result = await page.evaluate(() => {
    const shelf = document.querySelector('.library-pane')!;
    document.querySelector<HTMLButtonElement>('button[aria-label="Grid view"]')!.click();
    return new Promise<{ top: number; onScreen: number }>(resolve => queueMicrotask(() => resolve({
      top: shelf.scrollTop,
      onScreen: [...shelf.querySelectorAll('.book-row')].filter(row => {
        const box = row.getBoundingClientRect();
        return box.bottom > 0 && box.top < innerHeight;
      }).length
    })));
  });
  expect(result.top).toBe(20_000);
  expect(result.onScreen).toBeGreaterThan(6);
});

test('looking at the covers and going back to the list keeps the place near the end', async ({ page }) => {
  await openShelf(page, 'list', 390);
  const pane = page.locator('.library-pane');
  const row = () => page.locator('.book-leaf').evaluate((leaf: HTMLElement) => parseFloat(leaf.style.getPropertyValue('--shelf-page-row')));
  await expect.poll(row).toBeGreaterThan(105);
  await pane.evaluate(element => { element.scrollTop = element.scrollHeight - element.clientHeight - 1500; });
  await expect(page.locator('[data-book-id="book-580"]')).toBeAttached();
  const before = await pane.evaluate(element => element.scrollTop);
  await page.locator('button[aria-label="Grid view"]').evaluate((button: HTMLButtonElement) => button.click());
  await expect(page.locator('.book-list.is-grid .book-row').first()).toBeAttached();
  await page.locator('button[aria-label="List view"]').evaluate((button: HTMLButtonElement) => button.click());
  await expect(page.locator('.book-list.is-list .book-row').first()).toBeAttached();
  await expect(page.locator('[data-book-id="book-580"]')).toBeAttached();
  expect(Math.abs(await pane.evaluate(element => element.scrollTop) - before)).toBeLessThan(200);
});

test('pages of covers fill whole rows at every width, and a resize keeps the focused book', async ({ page }) => {
  await openShelf(page, 'grid', 620);
  await page.locator('.library-pane').evaluate(element => { element.scrollTop = 8000; });
  await expect(page.locator('[data-book-id="book-150"]')).toBeAttached();
  const focused = page.locator('[data-book-id="book-150"]');
  await focused.focus();
  // The shelf is widest, at 640 pixels, over a short window.
  for (const [width, height] of [[320, 900], [390, 900], [480, 900], [560, 900], [620, 900], [800, 900], [1100, 900],
    [1440, 900], [2560, 900], [760, 430], [844, 390], [960, 430]]) {
    await page.setViewportSize({ width, height });
    await expectWholeRows(page);
    await expect(focused).toBeFocused();
  }
});

test('widening the cover grid partway down does not send the reader back up', async ({ page }) => {
  await openShelf(page, 'grid', 1440);
  const pane = page.locator('.library-pane');
  await pane.evaluate(element => { element.scrollTop = 10_000; });
  await page.locator('button[aria-label="Expand shelf"]').evaluate((button: HTMLButtonElement) => button.click());
  await expect(page.locator('.book-letter').first()).toBeAttached();
  await expect(page.locator('.book-row')).toHaveCount(COUNT);
  expect(await pane.evaluate(element => element.scrollTop)).toBeGreaterThan(5000);
});

/** The first book at the top of the shelf, by number, and how far down it sits. */
const reading = (page: Page) => page.locator('.library-pane').evaluate(pane => {
  const top = pane.getBoundingClientRect().top;
  const row = [...pane.querySelectorAll<HTMLElement>('.book-row')].find(book => book.getBoundingClientRect().bottom > top + 1);
  return row ? Number(row.dataset.bookId!.slice(5)) : -1;
});

test('a jump to a distant part of the shelf never shows it empty', async ({ page }) => {
  await openShelf(page, 'grid', 390);
  const empty = await page.locator('.library-pane').evaluate(async pane => {
    let frames = 0;
    for (const part of [0.5, 0.9, 0.2, 1, 0]) {
      pane.scrollTop = (pane.scrollHeight - pane.clientHeight) * part;
      // The scroll event comes before a frame's callbacks, and painting after them.
      for (let frame = 0; frame < 3; frame++) {
        await new Promise(requestAnimationFrame);
        const view = pane.getBoundingClientRect();
        if (![...pane.querySelectorAll('.book-row')].some(row => {
          const box = row.getBoundingClientRect();
          return box.bottom > view.top && box.top < view.bottom;
        })) frames++;
      }
    }
    return frames;
  });
  expect(empty).toBe(0);
});

test('turning the phone and larger text keep the reader at the same book', async ({ page }) => {
  await openShelf(page, 'grid', 390);
  await page.locator('.library-pane').evaluate(pane => { pane.scrollTop = 20_000; });
  await expect.poll(() => reading(page)).toBeGreaterThan(100);
  const book = await reading(page);
  // Within the row it was in, however many now share it.
  const near = () => expect.poll(async () => Math.abs(await reading(page) - book)).toBeLessThan(4);
  await page.setViewportSize({ width: 844, height: 390 });
  await near();
  await page.setViewportSize({ width: 390, height: 900 });
  await near();
  await page.evaluate(() => { document.documentElement.style.fontSize = '24px'; });
  await near();
  await page.evaluate(() => { document.documentElement.style.fontSize = ''; });
  await near();
  await expectWholeRows(page);
});

test('more covers across than any shelf shows today still fill whole rows', async ({ page }) => {
  await openShelf(page, 'grid', 620);
  for (const across of [5, 7, 11]) {
    await page.addStyleTag({ content: `.book-list.is-grid, .book-list.is-grid .shelf-page { grid-template-columns: repeat(${across}, 1fr) !important; }` });
    await page.setViewportSize({ width: 620 - across, height: 900 });
    await expect.poll(() => page.locator('.book-list').evaluate(list => getComputedStyle(list).gridTemplateColumns.split(' ').length)).toBe(across);
    await expectWholeRows(page);
  }
});

test('every book can be reached when the browser never reports a size or a crossing', async ({ page }) => {
  await page.addInitScript(() => {
    class Silent { observe() {} unobserve() {} disconnect() {} takeRecords() { return []; } }
    Object.assign(window, { IntersectionObserver: Silent, ResizeObserver: Silent });
  });
  await openShelf(page, 'grid', 620);
  const seen = await page.locator('.library-pane').evaluate(async pane => {
    const books = new Set<string>();
    for (let y = 0; ; y += 700) {
      pane.scrollTop = y;
      await new Promise(requestAnimationFrame);
      const view = pane.getBoundingClientRect();
      for (const row of pane.querySelectorAll<HTMLElement>('.book-row')) {
        const box = row.getBoundingClientRect();
        if (box.bottom > view.top && box.top < view.bottom) books.add(row.dataset.bookId!);
      }
      if (pane.scrollTop < y) return books.size;
    }
  });
  expect(seen).toBe(COUNT);
  await page.locator('.library-pane').evaluate(pane => { pane.scrollTop = 0; });
  await page.setViewportSize({ width: 390, height: 900 });
  await expectWholeRows(page);
});
