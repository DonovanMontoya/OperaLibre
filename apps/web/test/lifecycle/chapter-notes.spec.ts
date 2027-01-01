import { expect, test, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';

const site = useViteServer();

test('the demo opens a book and its player details without loading chapter notes', async ({ page }) => {
  const requests: string[] = [];
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (path.endsWith('/ChapterNotesPanel.tsx') || path.endsWith('/chapter-notes')) requests.push(path);
  });
  await page.addInitScript(() => localStorage.setItem('operalibre.demoMode', 'true'));
  await page.goto(site.url);
  await page.locator('.book-row').first().click();
  await page.locator('.player-pane').getByRole('button', { name: /^Play / }).first().click();
  await page.getByRole('button', { name: 'View details', exact: true }).click();
  await expect(page.locator('.details-sheet')).toBeVisible();
  expect(requests).toEqual([]);
});

declare global {
  interface Window {
    notesCalls: number;
    releaseNotesPoll: () => boolean;
  }
}

async function openNotes(page: Page, options: { hidden?: boolean; finish?: boolean; hold?: boolean; fail?: boolean; unchanged?: number }) {
  await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') });
  await page.clock.pauseAt(new Date('2026-01-01T00:01:00Z'));
  await page.route('**/api/experimental-features/chapter-notes', route =>
    route.fulfill({ json: { enabled: true, canGenerate: true, transcriptionAvailable: false } }));
  // Count synchronously, before requests can race the clock across the browser boundary.
  await page.addInitScript(({ hidden, finish, hold, fail, unchanged }) => {
    if (hidden) Object.defineProperty(document, 'hidden', { configurable: true, value: true });
    const fetch = window.fetch;
    window.notesCalls = 0;
    window.fetch = async (url, init) => {
      const match = String(url).match(/\/api\/books\/([^/]+)\/chapter-notes$/);
      if (!match) return fetch(url, init);
      const call = ++window.notesCalls;
      if (call === 2 && hold) {
        // Simulate an old result that arrives even after cancellation.
        await new Promise<void>(resolve => {
          window.releaseNotesPoll = () => { resolve(); return !!init?.signal?.aborted; };
        });
      }
      if (call === 2 && fail) return Response.json({ message: 'Try again' }, { status: 503 });
      if (unchanged && call <= 1 + unchanged && new Headers(init?.headers).get('If-None-Match') === '"running"') {
        return new Response(null, { status: 304, headers: { ETag: '"running"' } });
      }
      const finished = finish && call > 1;
      const chapter = { index: 0, title: 'Fixture Book 0000', startSeconds: 0, summary: 'Finished note' };
      return Response.json({
        bookId: match[1], updatedAt: null, chapters: finished ? [chapter] : [],
        generation: finished ? null : { state: 'running', step: `Step ${call}`, completed: 0, total: 10 }
      }, unchanged ? { headers: { ETag: finished ? '"done"' : '"running"' } } : undefined);
    };
  }, options);
  await page.goto(`${site.url}test/chapter-notes.html`);
  await expect(page.getByText('Step 1')).toBeVisible();
  return () => page.evaluate(() => window.notesCalls);
}

function setHidden(page: Page, hidden: boolean) {
  return page.evaluate(hidden => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: hidden });
    document.dispatchEvent(new Event('visibilitychange'));
  }, hidden);
}

test('a brief switch keeps the original poll deadline', async ({ page }) => {
  const calls = await openNotes(page, {});
  await page.clock.fastForward(500);
  await setHidden(page, true);
  await page.clock.fastForward(1_000);
  await setHidden(page, false);
  await page.clock.fastForward(1_499);
  expect(await calls()).toBe(1);
  await page.clock.fastForward(1);
  await expect(page.getByText('Step 2')).toBeVisible();
  expect(await calls()).toBe(2);
});

test('a suspended tab catches up once without waiting for its old timer', async ({ page }) => {
  const calls = await openNotes(page, {});
  await page.clock.fastForward(1_000);
  await setHidden(page, true);
  await page.clock.setSystemTime(new Date('2026-01-01T00:02:00Z'));
  await setHidden(page, false);
  await setHidden(page, false);
  await expect(page.getByText('Step 2')).toBeVisible();
  await page.clock.fastForward(2_999);
  expect(await calls()).toBe(2);
  await page.clock.fastForward(1);
  await expect(page.getByText('Step 3')).toBeVisible();
  expect(await calls()).toBe(3);
});

test('unchanged notes keep polling until generation finishes', async ({ page }) => {
  const calls = await openNotes(page, { unchanged: 2, finish: true });
  for (const expected of [2, 3]) {
    await page.clock.fastForward(3_000);
    expect(await calls()).toBe(expected);
    await expect(page.getByText('Step 1')).toBeVisible();
  }
  await page.clock.fastForward(3_000);
  await expect(page.getByText('Complete')).toBeVisible();
  await page.clock.fastForward(60_000);
  expect(await calls()).toBe(4);
});

for (const hidden of [true, false]) {
  test(`notes that finish while hidden refresh when shown (${hidden ? 'opened hidden' : 'opened visible'})`, async ({ page }) => {
    const calls = await openNotes(page, { hidden, finish: true });
    if (!hidden) await setHidden(page, true);
    await page.clock.fastForward(60_000);
    expect(await calls()).toBe(1);
    await setHidden(page, false);
    await expect(page.getByText('Complete')).toBeVisible();
    await page.clock.fastForward(60_000);
    expect(await calls()).toBe(2);
  });
}

for (const fail of [false, true]) {
  test(`a late ${fail ? 'failure' : 'success'} cannot overwrite the foreground refresh or start a second timer`, async ({ page }) => {
    const calls = await openNotes(page, { hold: true, fail });
    await page.clock.fastForward(3_000);
    expect(await calls()).toBe(2);
    await setHidden(page, true);
    await setHidden(page, false);
    await expect(page.getByText('Step 3')).toBeVisible();
    expect(await page.evaluate(() => window.releaseNotesPoll())).toBe(true);
    await page.clock.fastForward(2_999);
    await expect(page.getByText('Step 3')).toBeVisible();
    await page.clock.fastForward(1);
    await expect(page.getByText('Step 4')).toBeVisible();
    expect(await calls()).toBe(4);
  });
}

test('a visible poll retries after failure and stops following the previous book', async ({ page }) => {
  const calls = await openNotes(page, { fail: true });
  await page.clock.fastForward(3_000);
  expect(await calls()).toBe(2);
  await page.clock.fastForward(3_000);
  await expect(page.getByText('Step 3')).toBeVisible();
  await setHidden(page, true);
  await page.getByRole('button', { name: 'Next book' }).press('Enter');
  await expect(page.getByText('Step 4')).toBeVisible();
  await setHidden(page, false);
  await expect(page.getByText('Step 5')).toBeVisible();
  expect(await calls()).toBe(5);
});

async function openSchedule(page: Page, options: { hold?: boolean; fail?: boolean } = {}) {
  await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') });
  await page.clock.pauseAt(new Date('2026-01-01T00:01:00Z'));
  await page.addInitScript(({ hold, fail }) => {
    const fetch = window.fetch;
    window.notesCalls = 0;
    window.fetch = async (url, init) => {
      if (!String(url).endsWith('/api/experimental-features/chapter-notes/schedule')) return fetch(url, init);
      const call = ++window.notesCalls;
      if (call === 2 && hold) {
        await new Promise<void>(resolve => {
          window.releaseNotesPoll = () => { resolve(); return !!init?.signal?.aborted; };
        });
        if (fail) return Response.json({ message: 'Try again' }, { status: 503 });
      }
      return Response.json({ enabled: true, localTime: '03:45', timeZone: 'UTC', booksPerRun: 3, lastQueued: call });
    };
  }, options);
  await page.goto(`${site.url}test/chapter-notes.html?schedule`);
  await expect(page.getByLabel('Books per run')).toHaveValue('3');
  return () => page.evaluate(() => window.notesCalls);
}

test('a suspended schedule catches up once even if its timer never fired while hidden', async ({ page }) => {
  const calls = await openSchedule(page);
  await page.clock.fastForward(1_000);
  await setHidden(page, true);
  await page.clock.setSystemTime(new Date('2026-01-01T00:02:00Z'));
  await setHidden(page, false);
  await setHidden(page, false);
  expect(await calls()).toBe(2);
  await expect(page.getByText('Last run queued 2 books.')).toBeVisible();
  await page.clock.fastForward(14_999);
  expect(await calls()).toBe(2);
  await page.clock.fastForward(1);
  await expect(page.getByText('Last run queued 3 books.')).toBeVisible();
  expect(await calls()).toBe(3);
});

for (const fail of [false, true]) {
  test(`schedule polls pause while hidden and ignore a late ${fail ? 'error' : 'result'} without losing edits`, async ({ page }) => {
    const calls = await openSchedule(page, { hold: true, fail });
    const books = page.getByLabel('Books per run');
    await books.fill('7');
    await setHidden(page, true);
    await page.clock.fastForward(60_000);
    expect(await calls()).toBe(1);
    await setHidden(page, false);
    expect(await calls()).toBe(2);
    await setHidden(page, true);
    await setHidden(page, false);
    await expect(page.getByText('Last run queued 3 books.')).toBeVisible();
    expect(await page.evaluate(() => window.releaseNotesPoll())).toBe(true);
    await setHidden(page, true);
    await page.clock.fastForward(1_000);
    await setHidden(page, false);
    await page.clock.fastForward(13_999);
    await expect(page.getByText('Last run queued 3 books.')).toBeVisible();
    await expect(page.getByRole('alert')).toHaveCount(0);
    await expect(books).toHaveValue('7');
    await page.clock.fastForward(1);
    await expect(page.getByText('Last run queued 4 books.')).toBeVisible();
    expect(await calls()).toBe(4);
  });
}

test('managing notes offers each action as its own full-width row', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 700 });
  await page.route('**/api/experimental-features/chapter-notes', route =>
    route.fulfill({ json: { enabled: true, canGenerate: true, provider: 'openai', transcriptionAvailable: false } }));
  await page.route('**/api/books/*/chapter-notes', route => route.fulfill({ json: {
    bookId: 'fixture', updatedAt: null, generation: null,
    chapters: [{ index: 0, title: 'Fixture Book 0000', startSeconds: 0, summary: 'A note' }]
  } }));
  await page.goto(`${site.url}test/chapter-notes.html`);
  await page.getByRole('button', { name: 'Manage chapter notes' }).click();
  const menu = (await page.locator('.chapter-notes-management').boundingBox())!;
  for (const name of [/^Regenerate all notes/, /^Delete notes and transcripts/]) {
    const action = page.getByRole('button', { name });
    await expect(action.locator('svg')).toBeVisible();
    const box = (await action.boundingBox())!;
    expect(box.height).toBeGreaterThanOrEqual(44);
    expect(box.width).toBeGreaterThan(menu.width - 4);
  }
});
