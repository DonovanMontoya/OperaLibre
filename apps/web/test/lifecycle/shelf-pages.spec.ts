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
  await page.locator('.book-row').first().press('End');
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
