import { expect, test, type Page } from '@playwright/test';
import type { Book } from '../../src/types';
import { library } from '../performance/fixtures';
import { useViteServer } from './viteServer';

const site = useViteServer();

/** Twenty books under each of A, B and C. */
const lettered = (): Book[] => library(60).map((book, index) => ({
  ...book, title: `${'ABC'[Math.floor(index / 20)]} book ${String(index % 20).padStart(2, '0')}`,
}));

type Setup = { books?: Book[]; serverUrl?: string; cover?: (url: URL) => Buffer | null };

async function openExpandedShelf(page: Page, { books = lettered(), serverUrl = '', cover }: Setup = {}) {
  const server = { books };
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(url => localStorage.setItem('operalibre.serverUrl', url || location.origin), serverUrl);
  const user = { id: 'shelf-reader', username: 'Reader', isAdmin: false, isOwner: false,
    allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
  await page.route('**/api/**', async route => {
    const url = new URL(route.request().url());
    const path = url.pathname;
    if (cover && path.endsWith('/cover')) {
      const body = cover(url);
      return route.fulfill(body ? { contentType: 'image/png', body } : { status: 401 });
    }
    if (path === '/api/profile/wrapped') return route.fulfill({ status: 404, json: { message: 'Not found' } });
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: cover ? null : 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') body = server.books;
    else if (path.endsWith('/progress')) body = null;
    await route.fulfill({ json: body, headers: { 'Access-Control-Allow-Origin': new URL(site.url).origin, 'Access-Control-Allow-Credentials': 'true' } });
  });
  await page.goto(site.url);
  await page.getByRole('button', { name: 'Expand shelf' }).click();
  await expect(page.locator('.book-letter')).toHaveCount(3);
  return server;
}

const bookIds = (page: Page) => page.locator('.book-row').evaluateAll(rows => rows.map(row => row.getAttribute('data-book-id')));

test('a book added at the start of a letter keeps the focus on the book that has it', async ({ page }) => {
  const server = await openExpandedShelf(page);
  const focused = page.locator('[data-book-id="book-25"]');
  await focused.focus();
  const [first] = library(1);
  server.books = [...server.books, { ...first, id: 'added', title: 'B aardvark' }];
  await page.getByRole('button', { name: 'Refresh library' }).evaluate((button: HTMLButtonElement) => button.click());
  await expect(page.locator('[data-book-id="added"]')).toBeAttached();
  expect((await bookIds(page))[20]).toBe('added');
  await expect(focused).toBeFocused();
});

test('searching and reversing the shelf move the rows it has and keep every book in order', async ({ page }) => {
  await openExpandedShelf(page);
  const all = await bookIds(page);
  const row = await page.locator('[data-book-id="book-25"]').elementHandle();
  const search = page.getByRole('searchbox', { name: 'Search library' });
  await search.fill('05');
  await expect(page.locator('.book-row')).toHaveCount(3);
  await search.fill('');
  await expect(page.locator('.book-row')).toHaveCount(60);
  expect(await bookIds(page)).toEqual(all);
  await page.getByRole('button', { name: /^Reverse sort/ }).click();
  await expect.poll(() => bookIds(page)).toEqual([...all].reverse());
  expect(await row!.evaluate(element => element.isConnected)).toBe(true);
});

test('new progress and a new title show on their rows and keep the focus', async ({ page }) => {
  const server = await openExpandedShelf(page);
  const read = page.locator('[data-book-id="book-25"]');
  await read.focus();
  const progress: Book['progress'] = { status: 'inProgress', bookPositionSeconds: 120, durationSeconds: 240,
    remainingSeconds: 120, percentComplete: 50, updatedAt: '1700000100' };
  server.books = server.books.map(book => book.id === 'book-25' ? { ...book, progress }
    : book.id === 'book-26' ? { ...book, title: 'B book 06 renamed' } : book);
  await page.getByRole('button', { name: 'Refresh library' }).evaluate((button: HTMLButtonElement) => button.click());
  await expect(page.locator('[data-book-id="book-26"]')).toContainText('B book 06 renamed');
  await expect(read).toHaveClass(/in-progress/);
  await expect(read.locator('.book-progress')).toContainText('2m left');
  await expect(read).toBeFocused();
});

test('typing in the search and opening a book redraw only the rows that changed', async ({ page }) => {
  // React reports every commit to its developer tools. A row was drawn in one
  // if its fiber was replaced and is marked as having done work.
  await page.addInitScript(() => {
    type Fiber = { type: unknown; flags: number; child: Fiber | null; sibling: Fiber | null };
    let before = new Set<Fiber>();
    const counter = { rowsDrawn: 0 };
    const onCommitFiberRoot = (_id: number, root: { current: Fiber }) => {
      const rows = new Set<Fiber>();
      const waiting: Array<Fiber | null> = [root.current];
      while (waiting.length > 0) {
        const fiber = waiting.pop();
        if (!fiber) continue;
        if (typeof fiber.type === 'function' && fiber.type.name === 'BookRow') {
          rows.add(fiber);
          if (!before.has(fiber) && fiber.flags & 1) counter.rowsDrawn += 1;
        }
        waiting.push(fiber.sibling, fiber.child);
      }
      before = rows;
    };
    Object.assign(window, { counter, __REACT_DEVTOOLS_GLOBAL_HOOK__: {
      renderers: new Map(), supportsFiber: true, inject: () => 1, onCommitFiberRoot, onCommitFiberUnmount: () => undefined } });
  });
  await openExpandedShelf(page);
  const drawnBy = async (action: () => Promise<void>) => {
    await page.evaluate(() => { (window as Window & { counter?: { rowsDrawn: number } }).counter!.rowsDrawn = 0; });
    await action();
    return page.evaluate(() => (window as Window & { counter?: { rowsDrawn: number } }).counter!.rowsDrawn);
  };
  const rows = page.locator('.book-row');
  // A change every row shows proves that the count sees them.
  expect(await drawnBy(async () => {
    await page.getByRole('button', { name: /^Compact view/ }).click();
    await expect(page.locator('.book-list.is-compact')).toBeVisible();
  })).toBeGreaterThanOrEqual(60);
  // Covers have no number that a search changes.
  await page.getByRole('button', { name: /^Grid view/ }).click();
  await expect(page.locator('.book-list.is-grid')).toBeVisible();
  expect(await drawnBy(async () => {
    const search = page.getByRole('searchbox', { name: 'Search library' });
    await search.fill('0');
    await expect(rows).not.toHaveCount(60);
    await search.fill('05');
    await expect(rows).toHaveCount(3);
  })).toBe(0);
  expect(await drawnBy(async () => {
    await page.locator('[data-book-id="book-25"]').click();
    await expect(page.locator('[data-book-id="book-25"]')).toHaveClass(/active/);
  })).toBeLessThanOrEqual(2);
});

test('covers that gave up load once the shelf redraws after a sign-in for them arrives', async ({ page }) => {
  await page.clock.install();
  const cover = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
  let refused = 0;
  await openExpandedShelf(page, {
    // Another origin, as in the phone apps: covers carry a token there.
    serverUrl: 'http://library.test:4533',
    books: lettered().map(book => ({ ...book, coverArtUrl: `/api/books/${book.id}/cover` })),
    cover: url => {
      if (url.searchParams.get('token') === 'late') return cover;
      refused += 1;
      return null;
    }
  });
  const image = page.locator('[data-book-id="book-0"] img');
  // Each cover is tried again a few times. Wait until none asks any more.
  let before = -1;
  await expect.poll(async () => {
    const quiet = refused === before;
    before = refused;
    await page.clock.runFor(50_000);
    return quiet;
  }, { intervals: [500], timeout: 30_000 }).toBe(true);
  expect(refused).toBeGreaterThan(0);
  await expect(image).toHaveCount(0);

  await page.evaluate(async path => {
    const api = await import(path) as typeof import('../../src/api');
    api.setStoredMediaToken('late');
  }, '/src/api.ts');
  await page.getByRole('searchbox', { name: 'Search library' }).fill('book');
  await page.clock.runFor(1_000);
  await expect(image).toHaveAttribute('src', /token=late/);
  await expect.poll(() => image.evaluate((element: HTMLImageElement) => element.naturalWidth)).toBe(1);
});
