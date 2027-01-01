import { test, expect, type Page, type Route } from '@playwright/test';
import { useViteServer } from './viteServer';
import { library, wav } from '../performance/fixtures';

const site = useViteServer();

async function setup(page: Page, platform: 'ios' | 'android' | 'web', admin = true, giftStatus?: (route: Route) => Promise<void>) {
  await page.addInitScript(() => {
    localStorage.setItem('operalibre.serverUrl', location.origin);
  });
  const books = library(5);
  books[1].readingFile = { id: 'ebook', fileName: 'book.epub', extension: 'epub', contentType: 'application/epub+zip', url: '/book.epub' };
  books[1].progress = { status: 'inProgress', bookPositionSeconds: 60, durationSeconds: 240, remainingSeconds: 180, percentComplete: 25, updatedAt: '1700000001' };
  books[2].companions = [{ id: 'extra', fileName: 'map.png', extension: 'png', contentType: 'image/png', url: '/map.png', kind: 'image', sizeBytes: 100 }];
  books[2].progress = { ...books[1].progress, status: 'finished', percentComplete: 100 };
  books[3].deviceBookId = 'imported-book';
  books[4].deviceBookId = 'matched-device-book';
  books[4].readingFile = books[1].readingFile;
  const user = { id: 'details-reader', username: 'Reader', isAdmin: admin, isOwner: admin,
    allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
  const writes: string[] = [];
  await page.route('**/api/**', async route => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (request.method() !== 'GET') writes.push(`${request.method()} ${path}`);
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/experimental-features/book-gifts') {
      if (giftStatus) return giftStatus(route);
      body = { enabled: false, configured: false, canSend: false };
    }
    else if (path === '/api/books') body = books;
    else if (path === '/api/libation/status') body = { accounts: [], configured: false, available: false };
    else if (path === '/api/me/libro') body = { connected: false, accounts: [], books: [], jobs: [] };
    else if (path.endsWith('/clips')) body = { clips: [], canExportAudio: false };
    else if (path.endsWith('/completion')) {
      const book = books.find(book => path === `/api/books/${book.id}/completion`)!;
      const { finished } = request.postDataJSON();
      body = { ...book.progress, status: finished ? 'finished' : 'inProgress', finishedOverride: finished,
        updatedAt: '1700000002' };
    }
    else if (path.endsWith('/progress')) body = null;
    await route.fulfill({ json: body });
  });
  if (platform !== 'web') {
    // Model native file availability, download jobs, and an idle CarPlay player.
    await page.addInitScript(() => {
      const state = window as typeof window & {
        detailsAudioSaved: boolean;
        detailsJobs: Record<string, { state: string; fraction: number; error?: string }>;
        Capacitor: unknown;
      };
      state.detailsAudioSaved = localStorage.getItem('detailsAudioSaved') === 'true';
      state.detailsJobs = {};
      state.Capacitor = {
        PluginHeaders: [
          { name: 'CarPlayBridge', methods: [
            'getState', 'stopPlayback', 'setLibrary', 'acknowledgeSessions', 'setReadingStreakScope',
            'setReadingStreakLedger', 'takeWidgetResume', 'addListener', 'removeListener',
          ].map(name => ({ name, rtype: 'promise' })) },
          { name: 'Filesystem', methods: ['stat', 'getUri', 'readFile', 'mkdir', 'readdir', 'rmdir', 'deleteFile'].map(name => ({ name, rtype: 'promise' })) },
          { name: 'BackgroundDownloads', methods: ['enqueueBook', 'getStatus', 'cancelBook'].map(name => ({ name, rtype: 'promise' })) }
        ],
        nativePromise: async (plugin: string, method: string, options: { path: string; jobId: string }) => {
          if (plugin === 'CarPlayBridge') {
            if (method === 'getState' || method === 'stopPlayback') return { connected: false, sessions: '[]' };
            return;
          }
          if (plugin === 'BackgroundDownloads') {
            if (method === 'enqueueBook') state.detailsJobs[options.jobId] = { state: 'running', fraction: 0.25 };
            else if (method === 'cancelBook') state.detailsJobs[options.jobId] = { state: 'failed', fraction: 0, error: 'Cancelled' };
            else return state.detailsJobs[options.jobId] ?? { state: 'failed', fraction: 0 };
            return;
          }
          if (method === 'getUri') return { uri: `file:///${options.path}` };
          if (method === 'mkdir') return;
          if (method === 'readdir') return { files: [] };
          if (method === 'rmdir' || method === 'deleteFile') {
            state.detailsAudioSaved = false;
            localStorage.removeItem('detailsAudioSaved');
            return;
          }
          if (method === 'stat' && state.detailsAudioSaved && options.path.includes('track-')) return { size: 100, type: 'file' };
          throw new Error('File not found');
        }
      };
    });
  }
  await page.goto(platform === 'web' ? site.url : `${site.url}test/duo-shell.html?platform=${platform}`);
  if (platform === 'web') {
    await page.getByRole('button', { name: 'List view', exact: true }).waitFor({ state: 'attached' });
    const openLibrary = page.getByRole('button', { name: 'Open library', exact: true });
    if (await openLibrary.isVisible()) await openLibrary.click();
  }
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await expect(page.locator('.book-row')).toHaveCount(books.length);
  return { books, writes };
}

async function openBook(page: Page, index: number) {
  await page.locator('.book-row').nth(index).click();
  await expect(page.locator('.book-detail-actions')).toBeVisible();
}

async function slots(page: Page) {
  return page.locator('.book-detail-actions').evaluate(grid => {
    const origin = grid.getBoundingClientRect();
    return Object.fromEntries(['read', 'storage', 'edit', 'more'].map(slot => {
      const element = grid.querySelector(`.book-action-${slot}`);
      if (!element) return [slot, null];
      const box = element.getBoundingClientRect();
      // A slot further down the page can measure a few hundred-thousandths
      // of a pixel off; only a shift someone could see counts as moving.
      const px = (value: number) => Math.round(value * 100) / 100;
      return [slot, { x: px(box.x - origin.x), y: px(box.y - origin.y), width: px(box.width), height: px(box.height) }];
    }));
  });
}

test('Play retries a failed metadata request once the progress check finishes', async ({ page }) => {
  const { books, writes } = await setup(page, 'web');
  await openBook(page, 0);
  let requests = 0;
  await page.route('**/fixture.wav*', route => {
    if (++requests === 1) return route.fulfill({ status: 503 });
    return route.fulfill({ contentType: 'audio/wav', body: wav() });
  });
  let held!: import('@playwright/test').Route;
  await page.route('**/api/books/book-0/progress', route => {
    if (!held && route.request().method() === 'GET') held = route;
    else return route.fallback();
  });
  await page.getByRole('button', { name: `Play ${books[0].title}`, exact: true }).first().click();
  await expect.poll(() => !!held).toBe(true);
  const audio = page.locator('audio');
  await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => !!a.error)).toBe(true);
  expect(writes).toEqual([]);
  await held.fulfill({ json: null });
  await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => a.currentTime)).toBeGreaterThan(0);
  expect(requests).toBe(2);
});

for (const platform of ['ios', 'android', 'web'] as const) {
  test(`${platform} readers can preview server books without writing listening progress`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const { books, writes } = await setup(page, platform, false);
    await page.route('**/fixture.wav*', route => route.fulfill({ contentType: 'audio/wav', body: wav() }));
    await openBook(page, 1);
    const preview = page.getByRole('button', { name: `Listen to a preview of ${books[1].title}`, exact: true });
    await preview.click();
    const dialog = page.getByRole('region', { name: `Audio preview of ${books[1].title}`, exact: true });
    await expect(dialog).toBeVisible();
    await expect.poll(() => dialog.locator('audio').evaluate((a: HTMLAudioElement) => a.currentTime)).toBeGreaterThan(0);
    await dialog.getByRole('button', { name: 'Reset preview', exact: true }).click();
    await expect(dialog.locator('audio')).toHaveCount(0);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    expect(writes).toEqual([]);
  });
}

for (const platform of ['ios', 'android', 'web'] as const) {
  // Both roles at the tightest fit, then the owner with the fullest menu
  // on a wide phone. The confirmation tests below exercise 390px.
  for (const [width, admin] of [[320, false], [320, true], [430, true]] as const) {
    test(`${platform} ${width}px ${admin ? 'owner' : 'reader'} keeps actions in place across book variants`, async ({ page }) => {
      await page.setViewportSize({ width, height: width === 320 ? 667 : 844 });
      const { writes } = await setup(page, platform, admin);
      let baseline: Awaited<ReturnType<typeof slots>> | undefined;
      for (const index of [0, 1, 2, 3, 4]) {
        await openBook(page, index);
        const positions = await slots(page);
        baseline ??= positions;
        for (const slot of ['read', 'storage', 'edit', 'more']) expect(positions[slot]).toEqual(baseline[slot]);
        const { read, storage, edit, more } = positions;
        expect(storage!.x).toBeGreaterThan(read!.x);
        expect(edit!.x).toBeGreaterThan(storage!.x);
        expect(more!.x).toBeGreaterThan(edit!.x);
        for (const slot of [storage, edit, more]) expect(slot!.y).toEqual(read!.y);
        const actions = page.locator('.book-detail-actions');
        if (index === 0) await expect(actions.locator('.book-action-read')).toHaveText('No ebook');
        if (index === 1) await expect(actions.getByRole('button', { name: /Open read along/ })).toBeVisible();
        if (index === 2) await expect(actions.getByRole('button', { name: /Open extras/ })).toBeVisible();
        await expect(actions.locator('.book-action-storage')).toHaveText(index >= 3 ? 'On device' : 'Download');
        await expect(actions.locator('.book-action-completion')).toHaveAttribute('aria-pressed', index === 2 ? 'true' : 'false');
        await expect(actions.locator('.book-action-edit')).toBeVisible();
        await expect(actions.locator('.book-action-edit')).toHaveText('Edit');
        expect(await actions.locator('button.book-action-edit').count()).toBe(admin ? 1 : 0);
        for (const control of await actions.locator('button:visible, a:visible').all()) {
          const box = (await control.boundingBox())!;
          expect(box.height).toBeGreaterThanOrEqual(44);
          expect(box.x).toBeGreaterThanOrEqual(0);
          expect(box.x + box.width).toBeLessThanOrEqual(width);
          expect(await control.evaluate(element => element.scrollWidth <= element.clientWidth)).toBe(true);
        }
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
        const moreButton = actions.getByRole('button', { name: 'More book actions' });
        const menu = actions.getByRole('group', { name: 'Book actions' });
        await expect(menu).toBeHidden();
        await moreButton.click();
        await expect(menu).toBeVisible();
        await expect(menu.locator('.book-action-completion')).toBeVisible();
        await expect(menu.locator('.book-action-edit')).toHaveCount(0);
        await expect(menu.locator('.book-action-reset')).toHaveCount(index === 1 || index === 2 ? 1 : 0);
        await expect(menu.locator('.book-action-epub')).toHaveCount(admin && index !== 1 && index !== 4 ? 1 : 0);
        for (const control of await menu.locator('button').all()) {
          const box = (await control.boundingBox())!;
          expect(box.height).toBeGreaterThanOrEqual(44);
          expect(box.x).toBeGreaterThanOrEqual(0);
          expect(box.x + box.width).toBeLessThanOrEqual(width);
          expect(box.y).toBeGreaterThanOrEqual(0);
          expect(box.y + box.height).toBeLessThanOrEqual(width === 320 ? 667 : 844);
        }
        await page.keyboard.press('Escape');
        await expect(menu).toBeHidden();
        await expect(moreButton).toBeFocused();
        await moreButton.click();
        await page.getByRole('button', { name: platform === 'web' ? 'Open library' : 'Back to Library', exact: true }).click();
        await expect(page.locator('.book-row').first()).toBeVisible();
      }
      expect(writes).toEqual([]);
    });
  }
}

for (const platform of ['ios', 'android', 'web'] as const) {
  for (const finished of [false, true]) {
    test(`${platform} confirms marking a book ${finished ? 'unfinished' : 'finished'} before writing`, async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 });
      const { books, writes } = await setup(page, platform);
      const index = finished ? 2 : 1;
      await openBook(page, index);
      const actions = page.locator('.book-detail-actions');
      const label = finished ? 'Mark unfinished' : 'Mark finished';
      const trigger = actions.getByRole('button', { name: `Mark ${books[index].title} ${finished ? 'unfinished' : 'finished'}`, exact: true });
      const dialog = page.getByRole('dialog', { name: `${label}?`, exact: true });
      async function requestChange() {
        await actions.getByRole('button', { name: 'More book actions' }).click();
        await trigger.click();
        await expect(dialog).toBeVisible();
        await expect(actions.getByRole('group', { name: 'Book actions' })).toBeHidden();
        expect(writes).toEqual([]);
      }
      await requestChange();
      await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(actions.locator('.book-action-completion')).toHaveAttribute('aria-pressed', String(finished));
      await requestChange();
      await page.keyboard.press('Escape');
      await expect(dialog).toBeHidden();
      await expect(actions.locator('.book-action-completion')).toHaveAttribute('aria-pressed', String(finished));
      await requestChange();
      await dialog.getByRole('button', { name: label, exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(actions.locator('.book-action-completion')).toHaveAttribute('aria-pressed', String(!finished));
      expect(writes).toEqual([`PUT /api/books/${books[index].id}/completion`]);
      if (platform === 'web' && !finished) {
        await actions.locator('button.book-action-edit').click();
        const editor = page.getByRole('dialog', { name: 'Edit book info', exact: true });
        await expect(editor).toBeVisible();
        await editor.getByRole('button', { name: 'Close metadata editor' }).click();
        await expect(editor).toBeHidden();
      }
    });
  }
}

for (const platform of ['ios', 'android'] as const) {
  test(`${platform} preserves player details after cancelling or marking unfinished`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const { books, writes } = await setup(page, platform);
    await page.route('**/fixture.wav*', route => route.fulfill({ contentType: 'audio/wav', body: wav() }));
    await page.route(`**/api/books/${books[2].id}/progress`, route => route.fulfill({ json: {
      bookId: books[2].id, trackId: books[2].tracks[0].id, positionSeconds: 60,
      bookPositionSeconds: 60, durationSeconds: 120, finishedOverride: true, updatedAt: new Date().toISOString()
    } }));
    await openBook(page, 2);
    await page.getByRole('button', { name: `Play ${books[2].title}`, exact: true }).click();
    await page.locator('.native-now-utility').getByRole('button', { name: 'Details', exact: true }).click();
    const sheet = page.locator('.details-sheet');
    const trigger = sheet.getByRole('button', { name: 'Mark unfinished', exact: true });
    const confirmation = page.getByRole('dialog', { name: 'Mark unfinished?', exact: true });
    const completionWrites = () => writes.filter(write => write.endsWith('/completion'));
    await trigger.click();
    await expect(confirmation).toBeVisible();
    await expect(sheet).toBeVisible();
    await confirmation.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(confirmation).toBeHidden();
    await expect(trigger).toBeFocused();
    await expect(trigger).toHaveAttribute('aria-pressed', 'true');
    expect(completionWrites()).toEqual([]);
    await trigger.click();
    await expect(confirmation).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(confirmation).toBeHidden();
    await expect(trigger).toBeFocused();
    expect(completionWrites()).toEqual([]);
    await trigger.click();
    await confirmation.getByRole('button', { name: 'Mark unfinished', exact: true }).click();
    await expect(confirmation).toBeHidden();
    await expect(sheet).toBeVisible();
    await expect(sheet.getByRole('button', { name: 'Mark finished', exact: true })).toHaveAttribute('aria-pressed', 'false');
    expect(completionWrites()).toEqual([`PUT /api/books/${books[2].id}/completion`]);
  });
}

test('completion confirmation retains errors and retries without dismissing early', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { books } = await setup(page, 'web');
  let attempts = 0;
  let finishSave: (() => void) | undefined;
  await page.route('**/api/books/*/completion', async route => {
    attempts++;
    if (attempts === 1) await route.fulfill({ status: 500, json: { message: 'Could not save reading status' } });
    else {
      await new Promise<void>(resolve => { finishSave = resolve; });
      await route.fulfill({ json: { ...books[1].progress, status: 'finished', finishedOverride: true, updatedAt: '1700000002' } });
    }
  });
  await openBook(page, 1);
  await page.getByRole('button', { name: 'More book actions' }).click();
  await page.getByRole('button', { name: `Mark ${books[1].title} finished`, exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Mark finished?', exact: true });
  await dialog.getByRole('button', { name: 'Mark finished', exact: true }).click();
  await expect(dialog.getByRole('alert')).toContainText('Could not save reading status');
  await expect(page.locator('.book-action-completion')).toHaveAttribute('aria-pressed', 'false');
  await dialog.getByRole('button', { name: 'Mark finished', exact: true }).click();
  await expect(dialog).toHaveAttribute('aria-busy', 'true');
  await expect(dialog.getByRole('button', { name: 'Cancel', exact: true })).toBeDisabled();
  await expect(dialog.getByRole('button', { name: 'Saving…' })).toBeDisabled();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeVisible();
  await expect.poll(() => finishSave !== undefined).toBe(true);
  finishSave!();
  await expect(dialog).toBeHidden();
  await expect(page.locator('.book-action-completion')).toHaveAttribute('aria-pressed', 'true');
  expect(attempts).toBe(2);
});

test('desktop keeps secondary book actions visible when resizing from a phone', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await setup(page, 'web');
  await openBook(page, 1);
  const actions = page.locator('.book-detail-actions');
  await expect(actions.getByRole('button', { name: 'More book actions' })).toBeVisible();
  await expect(actions.locator('.book-action-reset')).toBeHidden();
  await page.setViewportSize({ width: 1280, height: 900 });
  await expect(actions.getByRole('button', { name: 'More book actions' })).toBeHidden();
  for (const slot of ['completion', 'reset', 'edit']) await expect(actions.locator(`.book-action-${slot}`)).toBeVisible();
});

test('phone More menu keeps progress reset behind its confirmation', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { writes } = await setup(page, 'ios');
  await openBook(page, 1);
  const actions = page.locator('.book-detail-actions');
  await actions.getByRole('button', { name: 'More book actions' }).click();
  await actions.getByRole('button', { name: /Mark .* as unplayed/ }).click();
  await expect(actions.getByRole('group', { name: 'Book actions' })).toBeHidden();
  const confirmation = page.getByRole('dialog', { name: 'Mark as unplayed?' });
  await expect(confirmation).toBeVisible();
  await confirmation.getByRole('button', { name: 'Keep listening' }).click();
  await expect(confirmation).toBeHidden();
  await expect(page.locator('.book-quick-play')).toContainText('Resume this book');
  await expect(page.locator('.book-quick-play')).toBeVisible();
  expect(writes).toEqual([]);
});

for (const platform of ['ios', 'android'] as const) {
  test(`${platform} device download, cancel, and remove keep the storage slot and server copy`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const { books, writes } = await setup(page, platform);
    await openBook(page, 1);
    const baseline = await slots(page);
    const storage = page.locator('.book-action-storage');
    await storage.click();
    await expect(storage).toHaveText('25%');
    expect((await slots(page)).storage).toEqual(baseline.storage);
    await storage.click();
    await expect(storage).toHaveText('Download');

    await page.evaluate(() => { localStorage.setItem('detailsAudioSaved', 'true'); });
    await page.reload();
    await expect(page.locator('.book-row')).toHaveCount(books.length);
    await openBook(page, 1);
    await expect(storage).toHaveText('On device');
    await expect(storage).toHaveAccessibleName(`Remove ${books[1].title} from this device`);
    await expect(page.getByRole('region', { name: 'Offline files', exact: true })).toContainText('Ebook: missing');
    expect((await slots(page)).storage).toEqual(baseline.storage);
    page.once('dialog', dialog => dialog.dismiss());
    await storage.click();
    await expect(storage).toHaveText('On device');
    page.once('dialog', dialog => dialog.accept());
    await storage.click();
    await expect(storage).toHaveText('Download');
    expect(writes).toEqual([]);
    expect((await slots(page)).storage).toEqual(baseline.storage);
  });
}

for (const platform of ['ios', 'android'] as const) {
  test(`${platform} recovers Gift this book after a failed startup check without a restart`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    let reachable = false;
    let checks = 0;
    let release!: () => void;
    const startupCheck = new Promise<void>(resolve => { release = resolve; });
    await setup(page, platform, true, async route => {
      checks++;
      if (!reachable) {
        if (platform === 'ios') await startupCheck;
        return route.abort('internetdisconnected');
      }
      await route.fulfill({ json: { enabled: true, configured: true, canSend: true } });
    });
    await openBook(page, 2);
    const more = page.getByRole('button', { name: 'More book actions', exact: true });
    const gift = page.getByRole('button', { name: 'Gift this book', exact: true });
    expect(checks).toBeGreaterThan(0);
    await expect(gift).toHaveCount(0);
    if (platform === 'ios') {
      // The network can come back before the original request reports its failure.
      await more.click();
      await expect(page.getByRole('group', { name: 'Book actions', exact: true })).toBeVisible();
      reachable = true;
      await page.evaluate(() => window.dispatchEvent(new Event('online')));
      expect(checks).toBe(1);
      release();
    } else {
      // A private server can come back without the device ever losing its network.
      reachable = true;
      await more.click();
    }
    await expect(gift).toBeVisible();
    const recovered = checks;
    if (platform === 'ios') expect(recovered).toBe(2);
    await more.click();
    await page.evaluate(() => window.dispatchEvent(new Event('online')));
    await more.click();
    await expect(gift).toBeVisible();
    expect(checks).toBe(recovered);
  });
}

for (const reason of ['permission denied', 'older server'] as const) {
  test(`reconnecting and opening More keep gifts disabled without another check (${reason})`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    let checks = 0;
    await setup(page, 'ios', false, async route => {
      checks++;
      await route.fulfill(reason === 'older server'
        ? { status: 404 }
        : { json: { enabled: true, configured: true, canSend: false } });
    });
    await openBook(page, 2);
    await page.evaluate(() => window.dispatchEvent(new Event('online')));
    await page.getByRole('button', { name: 'More book actions', exact: true }).click();
    await expect(page.getByRole('group', { name: 'Book actions', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Gift this book', exact: true })).toHaveCount(0);
    expect(checks).toBe(1);
  });
}

for (const sample of [
  { platform: 'ios', width: 320, height: 667 },
  { platform: 'ios', width: 466, height: 678, insets: { right: 84, top: 0 } },
  { platform: 'ios', width: 669, height: 951, insets: { right: 0, top: 152 } },
  { platform: 'android', width: 390, height: 844 },
  { platform: 'ios', width: 720, height: 540 },
  { platform: 'web', width: 560, height: 360 },
  { platform: 'web', width: 1440, height: 900 },
] as const) {
  test(`${sample.platform} gifts open from More at ${sample.width}x${sample.height} and retain notes across resizing`, async ({ page }) => {
    await page.setViewportSize({ width: sample.width, height: sample.height });
    await setup(page, sample.platform);
    await page.route('**/api/experimental-features/book-gifts/enabled', route => route.fulfill({ json: { enabled: true, configured: true, canSend: true } }));
    await page.route('**/api/experimental-features/book-gifts', route => route.fulfill({ json: { enabled: true, configured: true, canSend: true } }));
    await page.route('**/api/books/*/gift-inventory', route => route.fulfill({ json: {
      bookId: 'book-1', title: 'A long title for a book to give to a friend', maxBytes: 5000,
      assets: [{ id: 'metadata', kind: 'metadata', fileName: 'metadata.json', sizeBytes: 10, available: true },
        { id: 'audio', kind: 'audio', fileName: 'audiobook.m4b', sizeBytes: 1000, available: true }],
      defaultSelectedAssetIds: ['metadata']
    } }));
    // Enable after the initial page is already mounted, using the same API as Administration.
    await page.evaluate(async () => { const path = '/src/api.ts'; const api = await import(path); await api.setBookGiftsEnabled(true); });
    await openBook(page, 1);
    const more = page.getByRole('button', { name: 'More book actions', exact: true });
    await more.click();
    const menu = page.getByRole('group', { name: 'Book actions', exact: true });
    const gift = menu.getByRole('button', { name: 'Gift this book', exact: true });
    await expect(gift).toBeVisible();
    const bounds = (await gift.boundingBox())!;
    expect(bounds.height).toBeGreaterThanOrEqual(44);
    expect(bounds.x).toBeGreaterThanOrEqual(0);
    expect(bounds.x + bounds.width).toBeLessThanOrEqual(sample.width);
    await expect.poll(() => gift.evaluate(element => {
      const box = element.getBoundingClientRect();
      return element.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
    })).toBe(true);
    await gift.click();
    await expect(menu).toBeHidden();
    const composer = page.getByRole('dialog');
    await expect(composer).toBeVisible();
    await expect(composer.getByRole('checkbox', { name: /audiobook.m4b/ })).toBeChecked();
    const { insets } = sample;
    if (insets) {
      // The Duo clock occupies a side column when folded and a top band when open.
      const cdp = await page.context().newCDPSession(page);
      await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets });
      const close = composer.getByRole('button', { name: 'Close gift sharing' });
      await expect.poll(async () => {
        const box = (await close.boundingBox())!;
        return box.x + box.width <= sample.width - insets.right && box.y >= insets.top;
      }).toBe(true);
      await cdp.detach();
    }
    const create = composer.getByRole('button', { name: 'Create gift link', exact: true });
    const createBounds = (await create.boundingBox())!;
    expect(createBounds.x).toBeGreaterThanOrEqual(0);
    expect(createBounds.x + createBounds.width).toBeLessThanOrEqual(sample.width);
    expect(createBounds.y).toBeGreaterThanOrEqual(0);
    await expect.poll(async () => { const bounds = (await create.boundingBox())!; return bounds.y + bounds.height; }).toBeLessThanOrEqual(sample.height);

    await composer.getByLabel('Personal message (optional)').fill('Keep this note when the window changes.');
    await page.setViewportSize({ width: sample.width < 800 ? 1000 : 390, height: 700 });
    await expect(composer.getByLabel('Personal message (optional)')).toHaveValue('Keep this note when the window changes.');
    await page.keyboard.press('Escape');
    await expect(composer).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'More book actions', exact: true })).toBeFocused();
  });
}

/** Loads the page again, as a relaunch does, and opens the book from the shelf. */
async function reopen(page: Page, index: number) {
  await page.reload();
  await page.locator('.book-row').first().waitFor({ state: 'attached' });
  const openLibrary = page.getByRole('button', { name: 'Open library', exact: true });
  if (await openLibrary.isVisible()) await openLibrary.click();
  await openBook(page, index);
}

async function syncServer(page: Page, books: { id: string }[]) {
  let job: Record<string, unknown> | null = null;
  let refuse = false;
  await page.route('**/api/alignment/status', route => route.fulfill({ json: { enabled: true, cliPath: null } }));
  await page.route('**/api/books/*/sync/generate', route => {
    if (refuse) return route.fulfill({ status: 409, json: { message: 'The sync add-on is being changed.' } });
    const targetId = new URL(route.request().url()).pathname.split('/')[3];
    job = { id: 'sync-1', kind: 'sync-generate', targetId, status: 'queued', startedAt: '1700000000', finishedAt: null,
      exitCode: null, output: '', error: null, progress: { step: 'Waiting for the sync queue', fraction: null } };
    return route.fulfill({ json: { jobId: 'sync-1' } });
  });
  await page.route('**/api/jobs*', route => route.fulfill({ json: job ? [job] : [] }));
  await page.route('**/api/jobs/sync-1', route => route.fulfill({ json: job }));
  return {
    refuse: (value: boolean) => { refuse = value; },
    update: (change: Record<string, unknown>) => {
      job = { ...job, ...change };
      if (change.status === 'completed') Object.assign(books[1], { syncFile: { source: 'generated', url: '/sync.json' } });
    }
  };
}

for (const platform of ['ios', 'android', 'web'] as const) {
  test(`${platform} owner starts a sync from More and follows it round the Read along button`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const { books } = await setup(page, platform);
    // Routes added later answer first; the reload asks for alignment again.
    const live = await syncServer(page, books);
    await reopen(page, 1);
    const actions = page.locator('.book-detail-actions');
    const more = actions.getByRole('button', { name: 'More book actions' });
    const read = actions.locator('.book-action-read');
    const sync = actions.locator('.book-action-sync');
    await expect(read.locator('.sync-ring')).toHaveCount(0);
    live.refuse(true);
    await more.click();
    await expect(sync).toHaveText('Sync now');
    await sync.click();
    await expect(actions.getByRole('alert')).toHaveText('The sync add-on is being changed.');
    live.refuse(false);
    await more.click();
    await sync.click();
    await expect(actions.getByRole('alert')).toHaveCount(0);
    await expect(actions.getByRole('group', { name: 'Book actions' })).toBeHidden();
    await expect(read).toHaveText('Queued');
    await expect(read.locator('.sync-ring')).toHaveClass(/is-waiting/);

    live.update({ status: 'running', progress: { step: 'Aligning', fraction: 0.4 } });
    await expect(read).toHaveText('Syncing');
    await expect(read.locator('.sync-ring circle').last()).toHaveAttribute('stroke-dasharray', '40 100');
    await expect(read).toBeEnabled();
    await more.click();
    await expect(sync).toHaveText('Syncing 40%');
    await expect(sync).toBeDisabled();

    // The job is the server's: the page finds it again after a relaunch.
    await reopen(page, 1);
    await expect(read).toHaveText('Syncing');

    live.update({ status: 'completed', progress: { step: 'Done', fraction: 1 } });
    await expect(read).toHaveText('Read along');
    await expect(read.locator('.sync-ring')).toHaveClass(/is-synced/);
    await expect(sync).toHaveCount(0);
  });

  test(`${platform} offers an EPUB from No ebook to owners only`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    const { books } = await setup(page, platform);
    await openBook(page, 0);
    await page.getByRole('button', { name: `No ebook. Add an EPUB for ${books[0].title}`, exact: true }).click();
    await expect(page.getByRole('dialog').getByText(books[0].title)).toBeVisible();
  });

  test(`${platform} readers can neither sync nor add an EPUB`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await setup(page, platform, false);
    await openBook(page, 0);
    await expect(page.locator('span.book-action-read')).toHaveText('No ebook');
    await expect(page.locator('button.book-action-read')).toHaveCount(0);
    await expect(page.locator('.book-action-sync')).toHaveCount(0);
  });
}

test('web back button sits outside the cover and aligns with the desktop mini-player', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await setup(page, 'web');
  await page.route('**/fixture.wav*', route => route.fulfill({ contentType: 'audio/wav', body: wav() }));
  await openBook(page, 0);
  await page.locator('.book-quick-play').click();
  await expect(page.locator('.native-now-playing')).toBeVisible();
  await openBook(page, 2);
  const back = page.getByRole('button', { name: 'Back to Now Playing' });
  await expect(back).toBeVisible();
  for (const width of [390, 768, 961, 1280, 1440, 1920]) {
    await page.setViewportSize({ width, height: 900 });
    const left = (await back.boundingBox())!.x;
    if (width >= 961) expect(left).toBeCloseTo((await page.locator('.mini-player').boundingBox())!.x, 0);
    await checkBackPosition(page);
  }
  await back.click();
  await expect(page.locator('.native-now-playing')).toBeVisible();
});

async function checkBackPosition(page: Page) {
  const back = (await page.locator('.native-player-return').boundingBox())!;
  const arrow = (await page.locator('.native-player-return-icon').boundingBox())!;
  const cover = (await page.locator('.book-cover-column').boundingBox())!;
  expect(back.x).toBeGreaterThanOrEqual(0);
  expect(arrow.x).toBeLessThan(cover.x);
}

for (const platform of ['ios', 'android'] as const) {
  test(`${platform} back button sits outside the book cover`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await page.setViewportSize({ width: 390, height: 844 });
    await setup(page, platform);
    await openBook(page, 0);
    for (const [width, height] of [[390, 844], [844, 390], [1024, 768]]) {
      await page.setViewportSize({ width, height });
      await checkBackPosition(page);
    }
  });
}
