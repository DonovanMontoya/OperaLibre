import { test, expect } from '@playwright/test';
import { library, rangedWav, wav } from './fixtures';

const count = Number(process.env.PERF_BOOKS ?? 1000);
if (!Number.isInteger(count) || count < 20 || count > 10_000) throw new Error('PERF_BOOKS must be 20..10000');

test('large shelf search and real playback remain functional', async ({ page }, testInfo) => {
  const books = library(count);
  // The last page is taller than the initial estimate once its titles wrap.
  if (count >= 200) {
    for (const book of books.slice(-80)) book.title += ' · A collection of stories from the far side of the mountains';
  }
  const user = { id: 'perf-reader', username: 'Performance reader', isAdmin: false, isOwner: false,
    canApproveLibationRequests: false, allowedBookIds: null, libationAccess: 'none',
    shareProgress: false, announceFinishes: false, notifyFinishes: false, createdAt: '1700000000' };
  const unexpected: string[] = [];
  const errors: string[] = [];
  const writes: Record<string, unknown>[] = [];
  const requests: Record<string, number> = {};
  page.on('pageerror', error => errors.push(error.message));
  await page.addInitScript(() => {
    const timing = { frames: [] as number[], collecting: false };
    (window as any).__performanceTiming = timing;
    let previous = performance.now();
    function frame(now: number) {
      if (timing.collecting) timing.frames.push(now - previous);
      previous = now;
      requestAnimationFrame(frame);
    }
    requestAnimationFrame(frame);
    // When the first books are on screen, in the page's own time since it
    // began loading: the task after the frame that drew them. Asking from the
    // test would wait behind whatever the page does next.
    const firstRows = new MutationObserver(() => {
      if (!document.querySelector('.book-row')) return;
      firstRows.disconnect();
      requestAnimationFrame(() => setTimeout(() => { (timing as any).firstRowsMs = performance.now(); }, 0));
    });
    firstRows.observe(document, { childList: true, subtree: true });
    localStorage.setItem('operalibre.serverUrl', location.origin);
  });
  await page.route('**/api/**', async route => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    const key = `${request.method()} ${path}`;
    requests[key] = (requests[key] ?? 0) + 1;
    let body: unknown;
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/health' && request.method() === 'GET') body = {
      ok: true, serverId: 'perf-server', scanning: false, ready: true, catalogueError: false,
    };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') body = books;
    else if (path === '/api/libation/books') body = [];
    else if (path === '/api/alignment/status') body = { enabled: false, cliPath: null };
    else if (path === '/api/experimental-features/book-gifts') body = { enabled: false, configured: false, canSend: false };
    else if (path === '/api/experimental-features/chapter-notes') body = { enabled: false, provider: null, transcriptionAvailable: false, canGenerate: false };
    // In its season the app asks for the year in review; a server without one answers 404.
    else if (path === '/api/profile/wrapped') return route.fulfill({ status: 404, json: { message: 'Not found' } });
    else if (/\/progress$/.test(path) && request.method() === 'GET') body = null;
    else if (/\/progress$/.test(path) && request.method() === 'PUT') {
      const update = request.postDataJSON(); writes.push(update);
      body = { ...update, bookId: path.split('/')[3], updatedAt: String(Date.now()) };
    } else {
      unexpected.push(key);
      return route.fulfill({ status: 500, json: { error: `Unexpected fixture request: ${key}` } });
    }
    await route.fulfill({ json: body });
  });
  const audio = wav();
  await page.route('**/fixture.wav*', route => route.fulfill(rangedWav(audio, route.request().headers().range)));
  await page.goto('/');
  const summary = page.locator('.library-results-summary');
  await expect(summary).toContainText(`${count} of ${count} books`);
  await expect(page.locator('.book-row').first()).toContainText('Fixture Book 0000');
  await page.waitForFunction(() => (window as any).__performanceTiming.firstRowsMs > 0);
  const firstRowsMs = await page.evaluate(() => (window as any).__performanceTiming.firstRowsMs as number);
  expect(firstRowsMs, 'the first books were drawn').toBeGreaterThan(0);
  const openLibrary = page.getByRole('button', { name: 'Open library', exact: true });
  if (await openLibrary.isVisible()) await openLibrary.click();
  const search = page.getByRole('searchbox', { name: 'Search library' });
  const searchTimes: number[] = [];
  for (let i = 0; i < 6; i++) {
    const start = performance.now();
    await search.fill(`Fixture Book ${String(i).padStart(4, '0')}`);
    await expect(page.locator('.book-row')).toHaveCount(1);
    await expect(page.locator('.book-row')).toContainText(`Fixture Book ${String(i).padStart(4, '0')}`);
    searchTimes.push(performance.now() - start);
  }
  await search.evaluate(input => input.addEventListener('input', () => {
    const start = performance.now();
    requestAnimationFrame(() => setTimeout(() => {
      (window as any).__performanceTiming.clearSearchMs = performance.now() - start;
    }, 0));
  }, { once: true }));
  await search.fill('');
  await expect(summary).toContainText(`${count} of ${count} books`);
  await page.waitForFunction(() => (window as any).__performanceTiming.clearSearchMs > 0);
  const clearSearchMs = await page.evaluate(() => (window as any).__performanceTiming.clearSearchMs as number);
  const pane = page.locator('.library-pane');
  const last = page.locator(`[data-book-id="book-${count - 1}"]`);
  if (count >= 200) {
    await expect(page.locator('.book-row')).not.toHaveCount(count);
    await expect(last).toHaveCount(0);
    // Jump before visiting the final pages, while their heights are still estimates.
    if (testInfo.project.name === 'desktop-chromium') {
      await page.locator('.book-row').first().press('End');
    } else {
      await pane.evaluate(element => { element.scrollTop = element.scrollHeight; });
    }
    await expect(last).toBeInViewport();
    await pane.evaluate(element => { element.scrollTop = 0; });
    await expect(last).toHaveCount(0);
    // A keyboard user should be able to tab straight into a distant page.
    await page.locator('.shelf-page-entry').last().focus();
    await expect(page.locator('.book-row:focus')).toHaveCount(1);
    await search.focus();
    await pane.evaluate(element => { element.scrollTop = 0; });
    await expect(last).toHaveCount(0);
  }
  await pane.evaluate(element => { element.scrollTop = element.scrollHeight; });
  await expect(last).toBeInViewport();
  await expect(last).toContainText(`Fixture Book ${String(count - 1).padStart(4, '0')}`);
  await pane.evaluate(element => { element.scrollTop = 0; });
  await expect(page.locator('.book-row').first()).toBeInViewport();
  expect(writes, 'browsing must not persist untouched playback').toHaveLength(0);
  await page.locator('.book-row').first().click();
  const play = page.getByRole('button', { name: 'Play Fixture Book 0000', exact: true });
  await play.evaluate(button => {
    button.addEventListener('click', () => {
      const click = performance.now();
      document.addEventListener('playing', event => {
        const audio = event.target as HTMLAudioElement;
        const sample = () => {
          if (audio.paused || !audio.isConnected) return;
          if (audio.currentTime > 0.001) {
            (window as any).__performanceTiming.playToClockMs = performance.now() - click;
          } else requestAnimationFrame(sample);
        };
        requestAnimationFrame(sample);
      }, { capture: true, once: true });
    }, { capture: true, once: true });
  });
  await play.click();
  await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.currentTime)).toBeGreaterThan(2);
  const playToClockMs = await page.evaluate(() => (window as any).__performanceTiming.playToClockMs as number);
  expect(playToClockMs, 'the selected player started and its clock advanced').toBeGreaterThan(0);
  await page.evaluate(() => { (window as any).__performanceTiming.collecting = true; });
  const before = await page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.currentTime);
  if (await openLibrary.isVisible()) await openLibrary.click();
  await search.fill('Fixture Book 0001');
  await expect(page.locator('.book-row')).toHaveCount(1);
  await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.currentTime)).toBeGreaterThan(before + 3);
  await expect.poll(() => writes.length).toBeGreaterThan(0);
  expect(writes.every(write => write.trackId === 'track-0-0')).toBe(true);
  expect(unexpected).toEqual([]);
  expect(errors).toEqual([]);
  const playbackFramesMs = await page.evaluate(() => {
    const timing = (window as any).__performanceTiming; timing.collecting = false; return timing.frames;
  });
  await testInfo.attach('measurements', { contentType: 'application/json', body: Buffer.from(JSON.stringify({
    schema: 1, project: testInfo.project.name, books: count, firstRowsMs, clearSearchMs, searchTimesMs: searchTimes,
    requests, progressWrites: writes.length, playToClockMs, playbackFramesMs,
  }, null, 2)) });

  // Exercise the deferred facet counts after collecting playback timings.
  await search.fill('');
  await page.getByRole('button', { name: 'Filters', exact: true }).click();
  const panel = page.getByRole('region', { name: 'Library filters' });
  const mystery = panel.locator('.facet-chip').filter({ hasText: 'Mystery' });
  const fantasy = panel.locator('.facet-chip').filter({ hasText: 'Fantasy' });
  await expect(mystery.locator('em')).toHaveText(String(Math.floor(count / 2)));
  await mystery.click();
  await expect(fantasy.locator('em')).toHaveText(String(Math.ceil(count / 2)));
  await panel.getByRole('button', { name: 'Done' }).click();
  await expect(summary).toContainText(`${Math.floor(count / 2)} of ${count} books`);
  await page.getByRole('button', { name: 'Remove genre filter Mystery' }).click();
  await expect(summary).toContainText(`${count} of ${count} books`);
  expect(errors).toEqual([]);
});
