import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import type { DeviceFoldState } from '../../src/deviceFold';
import { library } from '../performance/fixtures';

const site = useViteServer();

for (const reset of ['Undo move', 'Restart this shelf'] as const) {
  test(`Shelf Sort hints remain legal after ${reset}`, async ({ page }) => {
    await page.addInitScript(() => {
      const stacks = [[1, 0, 1, 0], [1, 0, 1, 3], [0, 3, 3, 2], [2, 3, 2, 2], [], []];
      localStorage.setItem('operalibre.games.enabled', 'true');
      localStorage.setItem('operalibre.games.shelf-sort', JSON.stringify({
        level: 1, start: stacks, stacks, history: []
      }));
    });
    const user = { id: 'game-owner', username: 'Game owner', isAdmin: true, isOwner: true,
      allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
    await page.route('**/api/**', async route => {
      const path = new URL(route.request().url()).pathname;
      let body: unknown = [];
      if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
      else if (path === '/api/auth/me') body = user;
      else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
      else if (path === '/api/me/libro') body = { connected: false, accounts: [], books: [], jobs: [] };
      await route.fulfill({ json: body });
    });
    await page.goto(`${site.url}test/duo-shell.html`);
    await page.waitForFunction(() => !document.querySelector('.native-launch-cover'));
    await page.getByRole('button', { name: 'Games', exact: true }).click();
    await page.getByRole('tab', { name: 'Shelf Sort', exact: true }).click();
    const game = page.getByRole('region', { name: 'Shelf Sort game' });
    const stack = (number: number) => game.getByRole('button', { name: new RegExp(`^Stack ${number},`) });
    await game.getByRole('button', { name: 'Show a hint' }).click();
    await stack(4).click();
    await stack(6).click();
    await game.getByRole('button', { name: reset, exact: true }).click();
    await stack(3).click();
    await stack(6).click();
    await expect(game.locator('.match-score strong')).toHaveText('1');

    await game.getByRole('button', { name: 'Show a hint' }).click();
    const hint = (await game.locator('.game-message').innerText()).match(/from stack (\d+) to stack (\d+)/);
    if (!hint) throw new Error('Expected a hint naming source and destination stacks');
    await stack(Number(hint[1])).click();
    await stack(Number(hint[2])).click();
    await expect(game.locator('.match-score strong')).toHaveText('2');
  });
}

for (const entry of ['Listening', 'book details'] as const) {
  test(entry === 'Listening' ? 'iPad Listening switches from the full Shelf immediately' : 'iPad book details keep the full Shelf until the transition captures it', async ({ page }) => {
    await page.setViewportSize({ width: 1194, height: 834 });
    await page.addInitScript(() => {
      Object.defineProperty(navigator, 'userAgent', { value: 'iPad' });
    });
    const books = library(3);
    const user = { id: 'shelf-owner', username: 'Shelf owner', isAdmin: true, isOwner: true,
      allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
    await page.route('**/api/**', async route => {
      const path = new URL(route.request().url()).pathname;
      let body: unknown = [];
      if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
      else if (path === '/api/auth/me') body = user;
      else if (path === '/api/books') body = books;
      else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
      else if (path === '/api/me/libro') body = { connected: false, accounts: [], books: [], jobs: [] };
      await route.fulfill({ json: body });
    });
    await page.goto(`${site.url}test/duo-shell.html`);
    await expect(page.locator('.book-row')).toHaveCount(3);
    const shell = page.locator('main.native-shell');
    await expect(shell).toHaveClass(/shelf-library/);
    await page.waitForFunction(() => !document.querySelector('.native-launch-cover'));

    // WebKit takes the old snapshot asynchronously. Hold that boundary so a
    // route or selection that paints ahead of the snapshot is observable.
    await page.evaluate(() => {
      const state = window as typeof window & { captureShelf?: () => Promise<void>; captures?: number };
      state.captures = 0;
      document.startViewTransition = (update) => {
        state.captures!++;
        let finish!: () => void;
        const finished = new Promise<void>(resolve => { finish = resolve; });
        state.captureShelf = async () => {
          await (update as () => void | Promise<void>)();
          finish();
        };
        return { finished, ready: Promise.resolve(), updateCallbackDone: Promise.resolve(), skipTransition() {} } as ViewTransition;
      };
    });
    if (entry === 'Listening') {
      await page.getByRole('button', { name: 'Listening', exact: true }).click();
    } else {
      await page.locator('.book-row').first().click();
      await expect(shell).toHaveClass(/tab-shelf/);
      await expect(shell).toHaveClass(/shelf-library/);
      await expect(shell).not.toHaveClass(/library-book-open/);
      await expect(page.locator('.player-pane')).toBeHidden();
      expect((await page.locator('.library-pane').boundingBox())!.width).toBeGreaterThan(1100);
      await page.evaluate(async () => {
        await (window as typeof window & { captureShelf: () => Promise<void> }).captureShelf();
      });
    }

    await expect(shell).toHaveClass(/shelf-split/);
    await expect(page.locator('.player-pane')).toBeVisible();
    expect(await page.evaluate(() => (window as typeof window & { captures: number }).captures)).toBe(entry === 'Listening' ? 0 : 1);
    await expect(shell).toHaveClass(entry === 'Listening' ? /tab-reading/ : /library-book-open/);
    if (entry === 'book details') await expect(page.locator('.book-heading')).toContainText(books[0].title);
  });
}

test('half-open reader clears the horizontal hinge and keeps its transport on the lower half', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, {
      posture: 'half-open', angle: 90,
      fold: { x: 0, y: 460, width: 669, height: 30, axis: 'horizontal', active: true }
    });
  });
  const stage = (await page.locator('.epub-stage').boundingBox())!;
  const transport = (await page.locator('.epub-audiobar').boundingBox())!;
  expect(stage.y + stage.height).toBeLessThanOrEqual(460);
  expect(transport.y).toBeGreaterThanOrEqual(490);
  expect(transport.y + transport.height).toBeLessThanOrEqual(951);
});

test('closed landscape reader docks listening controls beside the page', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'closed', angle: 0 });
  });

  const stage = (await page.locator('.epub-stage').boundingBox())!;
  const transport = (await page.locator('.epub-audiobar').boundingBox())!;
  const footer = (await page.locator('.epub-bottombar').boundingBox())!;
  expect(transport.x).toBeGreaterThanOrEqual(stage.x + stage.width);
  expect(transport.width).toBeLessThanOrEqual(64);
  expect(transport.height).toBeGreaterThan(300);
  const reclaimedCornerInset = 951 - (transport.x + transport.width);
  expect(reclaimedCornerInset).toBeGreaterThanOrEqual(8);
  expect(reclaimedCornerInset).toBeLessThanOrEqual(12);
  expect(footer.height).toBeLessThan(48);
});

test('the reader remembers a different text size for the closed screen than the open one', async ({ page }) => {
  await page.goto(`${site.url}test/reader-catch-up.html`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  const size = page.locator('.epub-font-controls span');
  const grow = page.getByRole('button', { name: 'Increase reader text size' });
  const setPosture = (state: DeviceFoldState) => page.evaluate(async state => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, state);
  }, state);

  await page.getByRole('button', { name: /^Appearance/ }).click();
  await expect(size).toHaveText(/100%/);
  await grow.click();
  await expect(size).toHaveText(/110%/);

  await setPosture({ posture: 'closed', angle: 0 });
  await expect(size).toHaveText(/100%/);
  await grow.click();
  await grow.click();
  await expect(size).toHaveText(/120%/);

  await setPosture({ posture: 'flat', angle: 180,
    fold: { x: 475, y: 0, width: 1, height: 669, axis: 'vertical', active: false } });
  await expect(size).toHaveText(/110%/);

  await setPosture({ posture: 'closed', angle: 0 });
  await expect(size).toHaveText(/120%/);
});

// Wait for the EPUB to finish laying out before sending taps to the page.
async function readerSettled(page: Page) {
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => {
    const stage = document.querySelector<HTMLElement>('.epub-stage')!;
    const frame = stage.querySelector('iframe');
    const rendition = window.__operalibreReader?.rendition;
    return !!frame && frame.offsetHeight === stage.clientHeight && !!rendition?.currentLocation()?.start?.cfi;
  })).toBe(true);
}

test('a double tap on a sentence near the left of the reader seeks narration instead of turning back', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration`);
  await readerSettled(page);
  const paragraph = page.frameLocator('.epub-stage iframe').locator('p').nth(1);
  const box = (await paragraph.boundingBox())!;
  const stage = (await page.locator('.epub-stage').boundingBox())!;
  const edge = Math.min(80, stage.width * 0.15);
  const x = box.x + edge + 10;
  expect(x - stage.x).toBeGreaterThan(edge);
  expect(x - stage.x).toBeLessThan(stage.width / 4);
  await page.mouse.dblclick(x, box.y + 10);
  await expect(page.getByLabel('Narration position')).toHaveValue('20');
});

test('a tap in the wrapper padding at the right of the page turns forward instead of seeking hidden text', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 110,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } });
    // Browser fixtures have no iOS safe-area inset. Reproduce the open
    // device's stage-wrapper padding so the catcher is wider than the EPUB.
    const wrap = document.querySelector<HTMLElement>('.epub-stage-wrap')!;
    wrap.style.paddingInline = '84px';
  });
  await readerSettled(page);
  const stage = (await page.locator('.epub-stage').boundingBox())!;
  const catcher = (await page.locator('.epub-tapzones').boundingBox())!;
  expect(catcher.x + catcher.width).toBeGreaterThan(stage.x + stage.width);
  const currentCfi = () => page.evaluate(() =>
    window.__operalibreReader!.rendition.currentLocation()?.start?.cfi);
  const before = await currentCfi();
  await page.mouse.click(catcher.x + catcher.width - 4, catcher.y + catcher.height / 2);
  await expect.poll(currentCfi).not.toBe(before);
  await expect(page.getByLabel('Narration position')).toHaveValue('0');
  await expect(page.getByText(/Reading freely/)).toBeVisible();
});

test('a fold that turns on the spread and shortens the stage lays the page out at the new height', async ({ page }) => {
  await page.setViewportSize({ width: 951, height: 669 });
  // Listening where the reader opens means no catch-up row arrives to resize
  // the stage before the fold does.
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&listening=1`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  const page0 = () => page.evaluate(() => {
    const stage = document.querySelector<HTMLElement>('.epub-stage')!;
    const frame = stage.querySelector('iframe');
    const rendition = window.__operalibreReader!.rendition;
    return { href: rendition.currentLocation()?.start?.href,
      laidOut: !!frame && frame.offsetHeight === stage.clientHeight };
  });
  await expect.poll(page0).toEqual({ href: 'c1.xhtml', laidOut: true });
  // The stage loses height in the same render that turns the spread on, as
  // when the transport moves with the hinge, so epub.js measures the new
  // size before the resize observer reports it.
  await page.evaluate(async () => {
    const rendition = window.__operalibreReader!.rendition;
    const spread = rendition.spread.bind(rendition);
    rendition.spread = (value, min) => {
      document.querySelector<HTMLElement>('.epub-stage-wrap')!.style.paddingBottom = '40px';
      return spread(value, min);
    };
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 110,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } });
  });
  await expect.poll(() => page.evaluate(() => window.__operalibreReader!.rendition.settings.spread)).toBe('always');
  await expect.poll(page0).toEqual({ href: 'c1.xhtml', laidOut: true });
});

test('reader survives folding, rotating, flattening and closing without replacing its book', async ({ page }) => {
  await page.goto(`${site.url}test/reader-catch-up.html?immersive`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  const rendition = await page.evaluateHandle(() => window.__operalibreReader!.rendition);
  await expect.poll(() => rendition.evaluate(value => value.currentLocation()?.start?.href)).toContain('c1.xhtml');
  const states: Array<{ width: number; height: number; state: DeviceFoldState; spread: string }> = [
    { width: 951, height: 669, spread: 'always', state: { posture: 'half-open', angle: 90,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } } },
    { width: 669, height: 951, spread: 'none', state: { posture: 'half-open', angle: 90,
      fold: { x: 0, y: 460, width: 669, height: 31, axis: 'horizontal', active: true } } },
    { width: 951, height: 669, spread: 'always', state: { posture: 'half-open', angle: 110,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } } },
    { width: 951, height: 669, spread: 'always', state: { posture: 'flat', angle: 180,
      fold: { x: 475, y: 0, width: 1, height: 669, axis: 'vertical', active: false } } },
    { width: 466, height: 678, spread: 'none', state: { posture: 'closed', angle: 0 } }
  ];
  for (const { width, height, state, spread } of states) {
    await page.setViewportSize({ width, height });
    await page.evaluate(async state => {
      const modulePath = '/src/deviceFold.ts';
      const { applyDeviceFold } = await import(modulePath);
      applyDeviceFold(document.documentElement, state);
    }, state);
    await expect.poll(() => rendition.evaluate(value => value.settings.spread)).toBe(spread);
    expect(await rendition.evaluate(value => value === window.__operalibreReader!.rendition)).toBe(true);
    await expect.poll(() => rendition.evaluate(value => value.currentLocation()?.start?.href), { message: `${state.posture} ${state.fold?.axis}` }).toContain('c1.xhtml');
    await expect(page.locator('.epub-error')).toHaveCount(0);
  }
  await expect(page.locator('html')).not.toHaveAttribute('data-fold-axis');
  await expect(page.locator('html')).not.toHaveAttribute('data-fold-active');
});

test('choosing one page keeps the flat reader single while half open still splits', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('operalibre.reader.flatSpread', '0'));
  await page.setViewportSize({ width: 951, height: 669 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive`);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  const rendition = await page.evaluateHandle(() => window.__operalibreReader!.rendition);
  const fold = (state: DeviceFoldState) => page.evaluate(async state => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, state);
  }, state);
  await fold({ posture: 'flat', angle: 180, fold: { x: 475, y: 0, width: 1, height: 669, axis: 'vertical', active: false } });
  await expect.poll(() => rendition.evaluate(value => value.settings.spread)).toBe('none');
  await fold({ posture: 'half-open', angle: 110, fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } });
  await expect.poll(() => rendition.evaluate(value => value.settings.spread)).toBe('always');
});

test('fully opening the reader redraws the active follow-along highlight', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  await page.addInitScript(() => localStorage.setItem('operalibre.readerFollow', '1'));
  await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 90,
      fold: { x: 0, y: 460, width: 669, height: 31, axis: 'horizontal', active: true } });
  });
  const drawnHighlights = () => page.evaluate(() =>
    document.querySelectorAll('.readalong-highlight').length
  );
  await expect.poll(drawnHighlights).toBeGreaterThan(0);

  await page.setViewportSize({ width: 951, height: 669 });
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'flat', angle: 180,
      fold: { x: 475, y: 0, width: 1, height: 669, axis: 'vertical', active: false } });
  });

  await expect.poll(drawnHighlights).toBeGreaterThan(0);
  await expect(page.getByRole('button', { name: 'Stop following narration', exact: true })).toBeVisible();
});

test('portrait fold bounds the shelf, settings and administration to independent surfaces', async ({ page }) => {
  await page.setViewportSize({ width: 669, height: 951 });
  const books = library(30);
  books[0].tracks[0].title = 'Part Two: Our Calling: 30. The Betrayal';
  books[0].chapters = [{ id: 'chapter-1', title: books[0].tracks[0].title,
    trackId: books[0].tracks[0].id, trackIndex: 0, startSeconds: 0, endSeconds: 120, source: 'embedded' }];
  books[0].readingFile = { id: 'ebook', fileName: 'fixture.epub', extension: 'epub', contentType: 'application/epub+zip', url: '/fixture.epub' };
  await page.addInitScript(() => {
    localStorage.setItem('operalibre.games.enabled', 'true');
  });
  const user = { id: 'layout-owner', username: 'Layout owner', isAdmin: true, isOwner: true,
    canApproveLibationRequests: true, allowedBookIds: null, libationAccess: 'none',
    shareProgress: false, announceFinishes: false, notifyFinishes: false, createdAt: '1700000000' };
  await page.route('**/api/**', async route => {
    const path = new URL(route.request().url()).pathname;
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') body = books;
    else if (path === '/api/users') body = [user];
    else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
    else if (path === '/api/libation/setup') body = { canSignIn: false, busy: false, checks: [] };
    else if (path === '/api/me/libro') body = { connected: false, email: null, syncedAt: null, accounts: [], books: [], jobs: [] };
    else if (path === '/api/update') body = { currentVersion: '0.4.2', updateAvailable: false };
    else if (path === '/api/profile/stats') body = { totalHoursRead: 12, booksFinished: 2, totalTracksCompleted: 4,
      currentStreakDays: 1, longestStreakDays: 2, avgDailyMinutes: 20, lastListenedAt: null,
      favoriteNarrator: null, favoriteGenre: null, daysActive: 2, memberSince: '1700000000',
      streakCalendar: [], recentBooks: [], measuringSince: null };
    await route.fulfill({ json: body });
  });
  await page.goto(`${site.url}test/duo-shell.html`);
  await expect(page.locator('.book-row')).toHaveCount(30);
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 110,
      fold: { x: 0, y: 460, width: 669, height: 31, axis: 'horizontal', active: false } });
  });
  const checkPanes = async (upper: string, lower: string) => {
    const top = (await page.locator(upper).boundingBox())!;
    const bottom = (await page.locator(lower).boundingBox())!;
    expect(top.y).toBeGreaterThanOrEqual(0);
    expect(top.y + top.height).toBeLessThanOrEqual(460.5);
    expect(bottom.y).toBeGreaterThanOrEqual(490.5);
    expect(bottom.y + bottom.height).toBeLessThanOrEqual(951.5);
    for (const selector of [upper, lower]) {
      expect(await page.locator(selector).evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
    }
  };
  // Just browsing, the library keeps the whole screen and the transport is
  // the floating mini-player — no player page forced onto the lower screen.
  const browsingLibrary = (await page.locator('.library-pane').boundingBox())!;
  expect(browsingLibrary.y).toBeLessThanOrEqual(0.5);
  expect(browsingLibrary.y + browsingLibrary.height).toBeGreaterThan(460.5);
  await expect(page.locator('.player-pane')).toBeHidden();

  await page.locator('.book-row').first().click();
  await checkPanes('.library-pane', '.player-pane');
  await expect(page.locator('.book-quick-play')).toBeVisible();
  const quickPlay = (await page.locator('.book-quick-play').boundingBox())!;
  const detailPane = (await page.locator('.player-pane').boundingBox())!;
  expect(quickPlay.y + quickPlay.height).toBeLessThanOrEqual(detailPane.y + detailPane.height);
  const readAlong = page.getByRole('button', { name: `Open read along for ${books[0].title}`, exact: true });
  await expect(readAlong).toBeVisible();
  const readAlongBounds = (await readAlong.boundingBox())!;
  const bookPaneBounds = (await page.locator('.player-pane').boundingBox())!;
  expect(readAlongBounds.x).toBeGreaterThanOrEqual(bookPaneBounds.x);
  expect(readAlongBounds.x + readAlongBounds.width).toBeLessThanOrEqual(bookPaneBounds.x + bookPaneBounds.width);
  await page.getByRole('button', { name: `Play ${books[0].title}`, exact: true }).click();
  await expect(page.locator('.native-now-playing')).toBeVisible();
  for (const [width, height, axis] of [[951, 669, 'vertical'], [850, 600, 'vertical'], [669, 951, 'horizontal'], [466, 678, 'closed'], [844, 390, 'closed']] as const) {
    await page.setViewportSize({ width, height });
    await page.evaluate(async ({ width, height, axis }) => {
      const modulePath = '/src/deviceFold.ts';
      const { applyDeviceFold } = await import(modulePath);
      applyDeviceFold(document.documentElement, axis === 'closed' ? { posture: 'closed', angle: 0 } : {
        posture: 'half-open', angle: 110,
        fold: axis === 'vertical'
          ? { x: (width - 31) / 2, y: 0, width: 31, height, axis, active: true }
          : { x: 0, y: 460, width, height: 31, axis, active: true }
      });
      document.documentElement.style.setProperty('--tabs-h', axis === 'vertical' ? '0px' : '80px');
    }, { width, height, axis });
    for (const tab of axis === 'closed' ? ['Listening'] : ['Listening', 'Shelf']) {
      // The fixture has HTML tabs instead of UIKit's side rail; zero bottom
      // inset intentionally hides them in landscape. Exercise their handlers.
      await page.locator('.spine-tab').filter({ hasText: tab }).dispatchEvent('click');
      // Shelf is a collection destination in either fold direction. Browsing
      // keeps the library full screen and the transport in the mini player;
      // Listening is the tab that owns the persistent player page.
      if (tab === 'Shelf' && axis !== 'closed') {
        await expect(page.locator('.player-pane')).toBeHidden();
        const library = (await page.locator('.library-pane').boundingBox())!;
        if (axis === 'horizontal') {
          await expect(page.locator('.mini-player')).toBeVisible();
          expect(library.height).toBeGreaterThan(height / 2);
        } else {
          expect(library.width).toBeGreaterThan(width - 2);
          // Measure each layout in one frame, without a round trip per row.
          const books = await page.locator('.book-row:visible').evaluateAll(rows => rows.map(row => {
            const { left, right } = row.getBoundingClientRect();
            return { left, right };
          }));
          expect(books.length).toBeGreaterThan(0);
          const foldStart = (width - 31) / 2;
          for (const { left, right } of books) {
            expect(right <= foldStart || left >= foldStart + 31).toBe(true);
          }
        }
        continue;
      }
      const pane = page.locator('.player-pane');
      await expect.poll(() => pane.evaluate(el => el.scrollHeight - el.clientHeight)).toBeLessThanOrEqual(1);
      expect(await pane.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
      const bounds = (await pane.boundingBox())!;
      const controls = await page.locator('.native-now-playing button, .native-now-artwork, .native-now-copy, .native-now-timeline')
        .evaluateAll(elements => elements.map(element => {
          const { top, bottom } = element.getBoundingClientRect();
          return { top, bottom };
        }));
      expect(controls.length).toBeGreaterThan(0);
      for (const { top, bottom } of controls) {
        expect(bottom).toBeGreaterThan(top);
        expect(top, `${axis} ${width} top`).toBeGreaterThanOrEqual(bounds.y);
        expect(bottom, `${axis} ${width} bottom`).toBeLessThanOrEqual(bounds.y + bounds.height - (axis === 'vertical' ? 0 : 80) + 1);
      }
      await expect(page.locator('.player-pane > .folio')).toBeHidden();
    }
  }
  await page.setViewportSize({ width: 669, height: 951 });
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 110,
      fold: { x: 0, y: 460, width: 669, height: 31, axis: 'horizontal', active: false } });
  });
  await page.getByRole('button', { name: 'Games', exact: true }).click();
  await checkPanes('.games-shell', '.match-board-frame');
  const gameSummary = (await page.locator('.games-switcher').boundingBox())!;
  const gamePlayer = (await page.locator('.mini-player').boundingBox())!;
  const gameBoard = (await page.locator('.match-board').boundingBox())!;
  expect(gameSummary.x + gameSummary.width).toBeLessThanOrEqual(334.5);
  await expect(page.locator('.ios-status-veil')).toBeHidden();
  expect(gamePlayer.x).toBeGreaterThanOrEqual(334.5);
  expect(gamePlayer.y + gamePlayer.height).toBeLessThanOrEqual(460.5);
  expect(gameBoard.y).toBeGreaterThanOrEqual(490.5);
  expect(gameBoard.width).toBeGreaterThan(320);
  // The other games share Chapter Match's frame, so they play on the lower screen too.
  for (const [game, piece] of [['Shelf Sort', '.shelf-stack'], ['Cover Grid', '.slide-tile']] as const) {
    await page.getByRole('tab', { name: game, exact: true }).click();
    await checkPanes('.games-shell', '.match-board-frame');
    const board = (await page.locator('.match-board').boundingBox())!;
    expect(board.y).toBeGreaterThanOrEqual(490.5);
    expect(board.width).toBeGreaterThan(320);
    expect((await page.locator(piece).first().boundingBox())!.width).toBeGreaterThanOrEqual(60);
  }
  await page.getByRole('button', { name: 'Ledger', exact: true }).click();
  await expect(page.locator('.ledger-upper')).toBeVisible();
  await checkPanes('.ledger-upper', '.ledger-lower');
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await checkPanes('.settings-upper', '.settings-lower');
  await page.getByRole('button', { name: 'Administration', exact: true }).click();
  await checkPanes('.admin-navigation', '.admin-content');
  await page.getByRole('button', { name: 'Users & access', exact: true }).click();
  await checkPanes('.admin-navigation', '.admin-content');
  await page.setViewportSize({ width: 951, height: 669 });
  await page.evaluate(async () => {
    const modulePath = '/src/deviceFold.ts';
    const { applyDeviceFold } = await import(modulePath);
    applyDeviceFold(document.documentElement, { posture: 'half-open', angle: 90,
      fold: { x: 460, y: 0, width: 31, height: 669, axis: 'vertical', active: true } });
  });
  await page.waitForFunction(() => !document.documentElement.dataset.foldTransition);
  const left = (await page.locator('.admin-navigation').boundingBox())!;
  const right = (await page.locator('.admin-content').boundingBox())!;
  expect(left.x + left.width).toBeLessThanOrEqual(460);
  expect(right.x).toBeGreaterThanOrEqual(491);
  expect(right.x).toBeLessThanOrEqual(492);
  expect(right.width).toBeGreaterThan(450);
  expect(await page.locator('.admin-content').evaluate(el => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await page.getByRole('button', { name: 'Shelf', exact: true }).click();
  await page.locator('.book-row').first().click();
  await expect(readAlong).toBeVisible();
  const landscapeReadAlong = (await readAlong.boundingBox())!;
  const landscapeBookPane = (await page.locator('.player-pane').boundingBox())!;
  expect(landscapeReadAlong.x).toBeGreaterThanOrEqual(landscapeBookPane.x);
  expect(landscapeReadAlong.x + landscapeReadAlong.width).toBeLessThanOrEqual(landscapeBookPane.x + landscapeBookPane.width);
  await expect(page.getByRole('button', { name: 'Back to Library', exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Back to Library', exact: true }).click();
  await expect(page.locator('.player-pane')).toBeHidden();
  expect((await page.locator('.library-pane').boundingBox())!.width).toBeGreaterThan(900);
  await page.getByRole('button', { name: 'Games', exact: true }).click();
  const tabs = page.getByRole('tablist', { name: 'Choose a game' });
  const tabPosition = (await tabs.boundingBox())!;
  for (const name of ['Chapter Match', 'Shelf Sort', 'Cover Grid']) {
    await page.getByRole('tab', { name, exact: true }).click();
    await expect(page.locator('.match-board')).toBeVisible();
    expect((await tabs.boundingBox())!.y, name).toBeCloseTo(tabPosition.y, 0);
    const board = (await page.locator('.match-board').boundingBox())!;
    const frame = (await page.locator('.match-board-frame').boundingBox())!;
    expect(board.x).toBeGreaterThanOrEqual(491);
    expect(board.y + board.height / 2, name).toBeCloseTo(frame.y + frame.height / 2, 0);
  }
});

