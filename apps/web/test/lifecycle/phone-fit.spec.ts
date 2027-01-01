import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import { library, wav } from '../performance/fixtures';

const site = useViteServer();

const user = { id: 'fit-reader', username: 'Reader', isAdmin: false, isOwner: false,
  allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };

const profile = { totalHoursRead: 12, booksFinished: 2, totalTracksCompleted: 4,
  currentStreakDays: 1, longestStreakDays: 2, avgDailyMinutes: 20, lastListenedAt: null,
  favoriteNarrator: 'A narrator', favoriteGenre: 'Fantasy', daysActive: 2, memberSince: '1700000000',
  streakCalendar: [], recentBooks: [], measuringSince: null };

async function openShell(page: Page, platform: 'ios' | 'android' | 'web', {
  booksReady, scanning = () => false, loadProfile = async () => profile
}: { booksReady?: Promise<void>; scanning?: () => boolean; loadProfile?: () => Promise<typeof profile> } = {}) {
  const books = library(6);
  books.forEach(book => book.tracks.forEach(track => { track.streamUrl = `/fixture-${track.index}.wav`; }));
  books[0].chapters = [{ id: 'fit-chapter', title: 'A beginning', trackId: books[0].tracks[0].id, trackIndex: 0, startSeconds: 0, endSeconds: 240, source: 'embedded' }];
  books[0].progress = { status: 'inProgress', bookPositionSeconds: 60, durationSeconds: 240, remainingSeconds: 180, percentComplete: 25, updatedAt: '2026-10-01T00:00:00Z' };
  const audio = wav();
  await page.route('**/fixture-*.wav*', route => route.fulfill({ contentType: 'audio/wav', body: audio, headers: { 'Accept-Ranges': 'bytes' } }));
  await page.addInitScript(() => {
    localStorage.setItem('operalibre.serverUrl', location.origin);
    localStorage.setItem('operalibre.serverType', 'operalibre');
    localStorage.setItem('operalibre.games.enabled', 'true');
  });
  await page.route('**/api/**', async route => {
    const path = new URL(route.request().url()).pathname;
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') {
      await booksReady;
      if (scanning()) {
        await route.fulfill({ status: 503, headers: { 'Retry-After': '2' }, json: { message: 'The library is still loading.' } });
        return;
      }
      body = books;
    }
    else if (path.endsWith('/progress')) {
      body = { bookId: books[0].id, trackId: books[0].tracks[0].id, positionSeconds: 60, bookPositionSeconds: 60, durationSeconds: 240, updatedAt: '2026-10-01T00:00:00Z' };
    }
    else if (path === '/api/profile/stats') body = await loadProfile();
    else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
    else if (path === '/api/me/libro') body = { connected: false, accounts: [], books: [], jobs: [] };
    await route.fulfill({ json: body });
  });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto(platform === 'web' ? site.url : `${site.url}test/duo-shell.html?platform=${platform}`);
  return books;
}

test('the web player says the library is loading, not that the shelf is empty', async ({ page }) => {
  let release!: () => void;
  await openShell(page, 'web', { booksReady: new Promise<void>(resolve => { release = resolve; }) });
  const pane = page.locator('.empty-player');
  await expect(pane).toContainText('Loading library');
  await expect(pane).not.toContainText('An empty shelf');
  release();
  await expect(pane).toContainText('Nothing playing');
});

test('the web player says the server is still scanning, not that the shelf is empty', async ({ page }) => {
  let scanning = true;
  await openShell(page, 'web', { scanning: () => scanning });
  const pane = page.locator('.empty-player');
  await expect(pane).toContainText('The server is still loading its library.');
  await expect(pane).not.toContainText('An empty shelf');
  scanning = false;
  await expect(pane).toContainText('Nothing playing');
});

for (const [platform, width] of [['ios', 375], ['ios', 402], ['android', 360]] as const) {
  test(`the sort menu fits every choice on a ${width}px ${platform} phone`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await openShell(page, platform);
    const sort = page.getByRole('combobox', { name: 'Sort library by' });
    await expect(sort).toBeVisible();
    const { room, widest } = await sort.evaluate((select: HTMLSelectElement) => {
      const style = getComputedStyle(select);
      const probe = document.createElement('span');
      probe.style.cssText = 'position:absolute;visibility:hidden;white-space:nowrap';
      probe.style.font = style.font;
      probe.style.letterSpacing = style.letterSpacing;
      probe.style.textTransform = style.textTransform;
      document.body.append(probe);
      const widths = [...select.options].map(option => {
        probe.textContent = option.label;
        return probe.getBoundingClientRect().width;
      });
      probe.remove();
      return { room: select.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight), widest: Math.max(...widths) };
    });
    expect(room).toBeGreaterThanOrEqual(widest);
  });
}

for (const { width, height, playing = false, textSize = 100 } of [
  { width: 375, height: 600 }, { width: 375, height: 600, playing: true }, { width: 320, height: 568 },
  { width: 320, height: 568, textSize: 175 }, { width: 320, height: 568, textSize: 200 }, { width: 375, height: 667, textSize: 200 },
  { width: 874, height: 402, textSize: 200 }, { width: 1194, height: 834, textSize: 200 }
]) {
  const state = `${width}×${height}${playing ? ' with the mini player' : ''}${textSize > 100 ? ` at ${textSize}% text` : ''}`;
  test(`Folio keeps its next pieces inside their box at ${state}`, async ({ page }) => {
    // Every draw is the same, so the queue always holds the tall pieces.
    await page.addInitScript(() => { Math.random = () => 0; });
    await page.setViewportSize({ width, height });
    const books = await openShell(page, 'ios');
    if (playing) {
      await page.getByRole('button', { name: `Continue reading ${books[0].title}`, exact: true }).first().click();
      await expect(page.locator('.native-now-play')).toBeVisible();
    }
    if (textSize > 100) {
      await page.evaluate(size => {
        document.documentElement.style.fontSize = `${size}%`;
        document.documentElement.toggleAttribute('data-text-large', true);
      }, textSize);
    }
    await page.locator('.spine-tab').filter({ hasText: 'Games' }).click();
    if (playing) await expect(page.locator('main.native-shell')).toHaveClass(/has-mini-player/);
    if (playing) await expect(page.locator('.mini-player')).toBeVisible();
    await page.getByRole('tab', { name: 'Folio', exact: true }).click();
    const queue = page.locator('.folio-next-list');
    const pieces = queue.locator('.folio-mini-grid').filter({ visible: true });
    await expect(pieces.first()).toBeVisible();
    expect(await pieces.count()).toBeGreaterThanOrEqual(2);
    const box = (await queue.boundingBox())!;
    for (const piece of await pieces.all()) {
      const bounds = (await piece.boundingBox())!;
      expect(bounds.x).toBeGreaterThanOrEqual(box.x - 0.5);
      expect(bounds.x + bounds.width).toBeLessThanOrEqual(box.x + box.width + 0.5);
      expect(bounds.y).toBeGreaterThanOrEqual(box.y - 0.5);
      expect(bounds.y + bounds.height).toBeLessThanOrEqual(box.y + box.height + 0.5);
    }
  });
}

test('Restart keeps its first letter on a 360px Android phone', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  const books = await openShell(page, 'android');
  await page.getByRole('button', { name: `Continue reading ${books[0].title}`, exact: true }).first().click();
  const label = page.locator('.native-now-chapter span').first();
  await expect(label).toBeVisible();
  await expect.poll(() => label.evaluate(element => {
    const text = document.createRange();
    text.selectNodeContents(element);
    return text.getBoundingClientRect().left - element.closest('.native-now-playing')!.getBoundingClientRect().left;
  })).toBeGreaterThanOrEqual(0);
});

test('a book opened from the open Duo Shelf leaves no loose alphabet beside the covers', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await openShell(page, 'ios');
  await page.evaluate(async () => {
    const path = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(path);
    applyDeviceFold(document.documentElement, { posture: 'flat', angle: 180,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: false } });
  });
  await page.getByRole('button', { name: 'Grid view', exact: true }).click();
  await expect(page.locator('.book-letter-index')).toBeVisible();
  await page.locator('.book-row').first().click();
  await expect(page.locator('main.native-shell')).toHaveClass(/library-book-open/);
  await expect(page.locator('.book-letter-index')).toBeHidden();
  const letter = (await page.locator('.book-letter').first().boundingBox())!;
  const row = (await page.locator('.book-row').first().boundingBox())!;
  expect(letter.y + letter.height).toBeLessThanOrEqual(row.y);
});

test('Ledger opens with the iOS widget totals while the latest numbers are still loading', async ({ page }) => {
  let release!: () => void;
  const delayed = new Promise<void>(resolve => { release = resolve; });
  let requests = 0;
  const widget = page.waitForResponse(response => new URL(response.url()).pathname === '/api/profile/stats');
  await openShell(page, 'ios', { loadProfile: async () => {
    if (++requests === 1) return profile;
    await delayed;
    return { ...profile, booksFinished: 3 };
  } });
  await (await widget).finished();
  await page.getByRole('button', { name: 'Ledger', exact: true }).click();
  const finished = page.locator('.headline-secondary dd').first();
  await expect(finished).toHaveText('2');
  release();
  await expect(finished).toHaveText('3');
  expect(requests).toBe(2);
});

test('Ledger joins an outstanding iOS widget request and shows the reader while waiting', async ({ page }) => {
  let release!: () => void;
  const delayed = new Promise<void>(resolve => { release = resolve; });
  let requests = 0;
  await openShell(page, 'ios', { loadProfile: async () => {
    requests++;
    await delayed;
    return profile;
  } });
  await expect.poll(() => requests).toBe(1);
  await page.getByRole('button', { name: 'Ledger', exact: true }).click();
  await expect(page.locator('.profile-head')).toContainText('Reader');
  await expect(page.locator('.profile-status')).toHaveText('Loading…');
  release();
  await expect(page.locator('.headline-secondary dd').first()).toHaveText('2');
  expect(requests).toBe(1);
});

test('the Ledger falls back to saved positions only without a server snapshot', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await openShell(page, 'android');
  let reachable = false;
  await page.route(url => url.pathname === '/api/profile/stats', route =>
    reachable ? route.fallback() : route.abort('internetdisconnected'));
  const reconnect = () => page.evaluate(() => window.dispatchEvent(new Event('online')));

  await page.getByRole('button', { name: 'Ledger', exact: true }).click();
  const totals = page.locator('.headline-secondary dd');
  await expect(totals).toHaveText(['0', '1', '6']);
  await expect(page.locator('.profile-recent strong')).toHaveText('Fixture Book 0000');

  reachable = true;
  await reconnect();
  await expect(totals).toHaveText(['2', '1d', '2d', '20m']);
  reachable = false;
  await reconnect();
  await expect(page.locator('.profile-offline-status')).toContainText('last synced');
  await expect(totals).toHaveText(['2', '1d', '2d', '20m']);
});

for (const [device, width, height] of [['iPhone', 874, 402], ['iPad', 1194, 834]] as const) {
  test(`the Wrapped card on a landscape ${device} Ledger shows all its words`, async ({ page }) => {
    await page.clock.setFixedTime(new Date('2026-12-15T12:00:00'));
    await page.setViewportSize({ width, height });
    if (device === 'iPad') {
      await page.addInitScript(() => Object.defineProperty(navigator, 'userAgent', { value: 'iPad' }));
    }
    await openShell(page, 'ios');
    await page.route('**/api/profile/wrapped*', route => route.fulfill({ status: 404, json: {} }));
    await page.locator('.spine-tab').filter({ hasText: 'Ledger' }).click();
    const card = page.locator('.wrapped-entry');
    await expect(card).toBeVisible();
    const { shown, needed } = await card.evaluate(element => ({ shown: element.clientHeight, needed: element.scrollHeight }));
    expect(shown).toBeGreaterThanOrEqual(needed);
  });
}
