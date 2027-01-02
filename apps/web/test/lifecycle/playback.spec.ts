import type { Browser, BrowserContext, Page } from '@playwright/test';
import { readFile, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { renameSync } from 'node:fs';
import type { Book } from '../../src/types';
import { test, expect, type AppServer } from './server';

async function setup(page: Page, server: AppServer) {
  await page.goto(server.url);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await page.getByLabel('Username', { exact: true }).fill('owner');
  await page.getByLabel('Password', { exact: true }).fill('fixture-password-123');
  await page.getByLabel('Confirm password', { exact: true }).fill('fixture-password-123');
  const response = page.waitForResponse(r => r.url().endsWith('/api/auth/setup') && r.request().method() === 'POST');
  await page.getByRole('button', { name: 'Create owner', exact: true }).click();
  server.token = (await (await response).json()).token;
  await expect(page.locator('.book-row')).toHaveCount(2);
  return (await server.books()).find(book => book.title === 'First Book')!;
}

const position = (page: Page) => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.currentTime);

async function play(page: Page) {
  await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
  await page.getByRole('button', { name: 'Play First Book', exact: true }).first().click();
  await expect.poll(() => position(page)).toBeGreaterThan(2);
}

async function seekAndPause(page: Page) {
  await page.getByRole('button', { name: 'Forward 30 seconds', exact: true }).first().click();
  await expect.poll(() => position(page)).toBeGreaterThan(30);
  await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
  await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.paused)).toBe(true);
  return position(page);
}

/**
 * Tracks the page's progress writes. The returned wait resolves once none is
 * in flight and none has started for `quietMs`.
 *
 * `waitForLoadState('networkidle')` cannot do this: it reports a load state
 * the page reached long ago and returns at once. And `audio.paused` flips
 * before the element's `pause` event runs, so the save that event makes can
 * still start after the test has moved on.
 */
function trackProgressWrites(page: Page) {
  let inFlight = 0;
  let lastActivity = Date.now();
  const isWrite = (request: { method(): string; url(): string }) =>
    request.method() === 'PUT' && new URL(request.url()).pathname.endsWith('/progress');
  page.on('request', request => {
    if (!isWrite(request)) return;
    inFlight += 1;
    lastActivity = Date.now();
  });
  const settle = (request: { method(): string; url(): string }) => {
    if (!isWrite(request)) return;
    inFlight -= 1;
    lastActivity = Date.now();
  };
  page.on('requestfinished', settle);
  page.on('requestfailed', settle);
  return (quietMs = 500) =>
    expect.poll(() => inFlight === 0 && Date.now() - lastActivity >= quietMs).toBe(true);
}

async function expectResume(page: Page, saved: number) {
  await expect.poll(async () => Math.abs(await position(page) - saved)).toBeLessThan(1);
  await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.paused)).toBe(true);
}

test('the pop-out loads its own styles without interrupting playback', async ({ page, server }) => {
  await page.addInitScript(() => Object.defineProperty(window, 'documentPictureInPicture', { value: undefined }));
  await setup(page, server);
  await play(page);
  const opened = page.waitForEvent('popup');
  await page.getByRole('button', { name: /^Pop out( player)?$/ }).first().click();
  const popup = await opened;
  await expect(popup.getByRole('main', { name: 'Now playing First Book' })).toHaveCSS('display', 'grid');
  const before = await position(page);
  await popup.close();
  await expect.poll(() => position(page)).toBeGreaterThan(before);
});

test('natural completion asks for a rating after the audio ends', async ({ page, server }) => {
  const book = await setup(page, server);
  await play(page);
  await page.getByRole('button', { name: 'Next chapter', exact: true }).click();
  const seek = page.getByRole('slider', { name: 'Playback position in 02 Track' });
  await expect(seek).toBeVisible();
  await expect.poll(() => position(page)).toBeGreaterThan(1);
  await seek.fill('162');
  await seek.press('Tab');
  await expect.poll(async () => (await server.books()).find(entry => entry.id === book.id)?.progress?.status)
    .toBe('finished');
  await expect.poll(() => position(page)).toBeGreaterThan(167);

  const prompt = page.getByRole('complementary', { name: 'Rate First Book' });
  await expect(prompt).toHaveCount(0);
  await expect(prompt).toBeVisible({ timeout: 20_000 });

  await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
  const reactions = page.getByRole('region', { name: 'How was First Book?' });
  await reactions.getByRole('button', { name: 'Loved it' }).click({ timeout: 10_000 });
  await expect(prompt).toHaveCount(0);
  expect(await server.json(`/api/books/${book.id}/rating`)).toEqual({ rating: 'loved' });
});

test('the end-of-chapter timer stops a chapter that ends exactly with its file', async ({ page, server }) => {
  const book = await setup(page, server);
  await play(page);
  await page.getByRole('button', { name: 'Sleep timer', exact: true }).click();
  await page.getByRole('button', { name: 'End of chapter', exact: true }).click();
  await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration - 3; });
  const second = page.locator(`audio[src*="${book.tracks[1].id}"]`);
  await expect(second).toHaveCount(1, { timeout: 15_000 });
  await expect(page.getByRole('button', { name: 'Sleep timer', exact: true })).toBeVisible();
  await expect.poll(() => second.evaluate((audio: HTMLAudioElement) => audio.readyState)).toBeGreaterThan(1);
  expect(await second.evaluate((audio: HTMLAudioElement) => [audio.paused, audio.currentTime])).toEqual([true, 0]);
  // The next chapter's start is the saved place, not the end of the one heard.
  await expect.poll(async () => {
    const saved = await server.progress(book.id);
    return [saved?.trackId, saved?.positionSeconds];
  }).toEqual([book.tracks[1].id, 0]);
  await page.reload();
  const starts = await page.evaluateHandle(() => {
    const clock: number[] = [];
    document.addEventListener('play', event => clock.push((event.target as HTMLAudioElement).currentTime), true);
    return clock;
  });
  await page.getByRole('button', { name: 'Play', exact: true }).first().click();
  await expect.poll(() => second.evaluate((audio: HTMLAudioElement) => audio.currentTime)).toBeGreaterThan(1);
  expect(await starts.jsonValue()).toEqual([0]);
});

test('an end reported after the end-of-chapter timer stopped the player does not start the next file', async ({ page, server }) => {
  const book = await setup(page, server);
  await play(page);
  // The last clock update is drawn, and stops the player, before the end arrives.
  const late = await page.evaluateHandle(() => {
    const held: Event[] = [];
    const hold = (event: Event) => {
      event.stopImmediatePropagation();
      held.push(event);
    };
    const types = ['pause', 'ended'];
    for (const type of types) document.addEventListener(type, hold, true);
    return {
      ended: () => held.some(event => event.type === 'ended'),
      report() {
        const audio = held[0].target!;
        for (const type of types) document.removeEventListener(type, hold, true);
        for (const type of types) audio.dispatchEvent(new Event(type));
      }
    };
  });
  await page.getByRole('button', { name: 'Sleep timer', exact: true }).click();
  await page.getByRole('button', { name: 'End of chapter', exact: true }).click();
  await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration - 3; });
  await expect.poll(() => late.evaluate(events => events.ended()), { timeout: 15_000 }).toBe(true);
  await late.evaluate(events => events.report());
  const second = page.locator(`audio[src*="${book.tracks[1].id}"]`);
  await expect(second).toHaveCount(1);
  await expect.poll(async () => (await server.progress(book.id))?.trackId).toBe(book.tracks[1].id);
  expect(await second.evaluate((audio: HTMLAudioElement) => [audio.paused, audio.currentTime])).toEqual([true, 0]);
});

test('the end-of-chapter timer never strands the player at the end of a file', async ({ page, server }) => {
  const book = await setup(page, server);
  await play(page);
  // An element paused as it reaches its end may never report that end.
  const end = await page.evaluateHandle(() => {
    const audio = document.querySelector('audio')!;
    const seen = { settled: false };
    let paused = false;
    const pause = audio.pause.bind(audio);
    audio.pause = () => { paused = true; pause(); };
    const hold = (event: Event) => event.stopImmediatePropagation();
    document.addEventListener('pause', hold, true);
    document.addEventListener('ended', event => {
      hold(event);
      window.setTimeout(() => {
        document.removeEventListener('pause', hold, true);
        audio.dispatchEvent(new Event('pause'));
        if (!paused) audio.dispatchEvent(new Event('ended'));
        seen.settled = true;
      }, 500);
    }, { capture: true, once: true });
    return seen;
  });
  await page.getByRole('button', { name: 'Sleep timer', exact: true }).click();
  await page.getByRole('button', { name: 'End of chapter', exact: true }).click();
  await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration - 3; });
  await expect.poll(() => end.evaluate(seen => seen.settled), { timeout: 15_000 }).toBe(true);
  const second = page.locator(`audio[src*="${book.tracks[1].id}"]`);
  await expect(second).toHaveCount(1);
  await expect(page.getByRole('button', { name: 'Sleep timer', exact: true })).toBeVisible();
  expect(await second.evaluate((audio: HTMLAudioElement) => [audio.paused, audio.currentTime])).toEqual([true, 0]);
  await expect.poll(async () => {
    const saved = await server.progress(book.id);
    return [saved?.trackId, saved?.positionSeconds];
  }).toEqual([book.tracks[1].id, 0]);
});

for (const { file, unfinished, next } of [
  { file: 'a file', unfinished: false, next: true },
  { file: 'a file of a book marked unfinished', unfinished: true, next: true },
  { file: 'the last file', unfinished: false, next: false },
  { file: 'the last file of a book marked unfinished', unfinished: true, next: false },
  { file: 'the only file of a book marked unfinished', unfinished: true, next: false }
] as const) {
  test(`Play at the very end of ${file} ${next ? 'goes on to the next' : 'plays it again'}`, async ({ page, server }) => {
    if (file.startsWith('the only')) {
      const folder = join(server.directory, 'library', 'First Book');
      await rm(join(folder, '02 Track.wav'));
      renameSync(join(folder, '01 Track.wav'), join(folder, 'First Book.wav'));
      await server.stop();
      await server.start();
    }
    const book = await setup(page, server);
    if (unfinished) {
      await server.json(`/api/books/${book.id}/completion`, 'PUT', { finished: false });
      await page.reload();
    }
    const track = book.tracks[file.startsWith('a file') ? 0 : book.tracks.length - 1];
    await play(page);
    if (track !== book.tracks[0]) await page.getByRole('button', { name: 'Next chapter', exact: true }).first().click();
    const player = page.locator(`audio[src*="${track.id}"]`);
    await expect.poll(() => player.evaluate((audio: HTMLAudioElement) => audio.currentTime)).toBeGreaterThan(1);
    // Paused in the last moment, by the listener, a headset or another app, with no end reported.
    await player.evaluate((audio: HTMLAudioElement) => {
      document.addEventListener('ended', event => event.stopImmediatePropagation(), { capture: true });
      document.addEventListener('pause', () => { audio.currentTime = audio.duration; }, { capture: true, once: true });
    });
    await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
    await expect.poll(() => player.evaluate((audio: HTMLAudioElement) => audio.ended && !audio.seeking)).toBe(true);
    // The pause saves the very end, which is already past the point that finishes the book.
    await expect.poll(async () => {
      const saved = await server.progress(book.id);
      return [saved?.trackId, saved?.positionSeconds];
    }).toEqual([track.id, track.durationSeconds]);
    await page.getByRole('button', { name: 'Play', exact: true }).first().click();
    const heard = next ? page.locator(`audio[src*="${book.tracks[1].id}"]`) : player;
    await expect.poll(() => heard.evaluate((audio: HTMLAudioElement) => !audio.paused && audio.currentTime < 60 && audio.currentTime > 1)).toBe(true);
    await expect(page.locator('audio')).toHaveCount(1);
    // Playing the file again moves the saved place back with it.
    if (!next) {
      await expect.poll(async () => {
        const saved = await server.progress(book.id);
        return saved?.trackId === track.id && saved.positionSeconds < 60;
      }).toBe(true);
    }
    const progress = (await server.books()).find(entry => entry.id === book.id)?.progress;
    expect(progress?.status).toBe('inProgress');
    if (unfinished) expect(progress?.finishedOverride).toBe(false);
  });
}

test('the end-of-chapter timer plays on when the chapter goes on in the next file', async ({ page, server }) => {
  // The second chapter opens just before the first file runs out.
  await page.route(url => url.pathname === '/api/books', async route => {
    const response = await route.fetch();
    if (!response.ok()) return route.fulfill({ response });
    const books = await response.json() as Book[];
    for (const book of books) {
      book.chapters[0].endSeconds = 179.8;
      book.chapters[1] = { ...book.chapters[1], trackId: book.tracks[0].id, trackIndex: 0, startSeconds: 179.8, endSeconds: 360 };
    }
    return route.fulfill({ response, json: books });
  });
  const book = await setup(page, server);
  await play(page);
  await page.getByRole('button', { name: 'Sleep timer', exact: true }).click();
  await page.getByRole('button', { name: 'End of chapter', exact: true }).click();
  await page.getByRole('button', { name: 'Next chapter', exact: true }).first().click();
  const second = page.locator(`audio[src*="${book.tracks[1].id}"]`);
  await expect.poll(() => second.evaluate((audio: HTMLAudioElement) => audio.currentTime), { timeout: 15_000 }).toBeGreaterThan(1);
  await expect(page.getByRole('button', { name: 'End of chapter', exact: true })).toBeVisible();
});

test('an end-of-chapter timer set again waits for the chapter it was set in', async ({ page, server }) => {
  await page.route(url => url.pathname === '/api/books', async route => {
    const response = await route.fetch();
    if (!response.ok()) return route.fulfill({ response });
    const books = await response.json() as Book[];
    for (const book of books) {
      book.chapters[0].endSeconds = 170;
      book.chapters[1] = { ...book.chapters[1], trackId: book.tracks[0].id, trackIndex: 0, startSeconds: 170, endSeconds: 360 };
    }
    return route.fulfill({ response, json: books });
  });
  const book = await setup(page, server);
  await play(page);
  const audio = page.locator('audio');
  const setTimer = async (name: string) => {
    await page.getByRole('button', { name: /^(Sleep timer|End of chapter)$/ }).first().click();
    await page.getByRole('dialog').getByRole('button', { name }).click();
  };
  await setTimer('End of chapter');
  await expect.poll(() => position(page)).toBeGreaterThan(3);
  await setTimer('Off');
  await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
  await expect.poll(() => audio.evaluate((element: HTMLAudioElement) => element.paused)).toBe(true);
  await audio.evaluate((element: HTMLAudioElement) => { element.currentTime = 175; });
  await expect(page.getByRole('slider', { name: 'Playback position in 02 Track' })).toHaveValue('5');
  await setTimer('End of chapter');
  await expect(page.getByRole('button', { name: 'End of chapter', exact: true })).toBeVisible();
  // The end reaches a player that has not been drawn playing since the timer was set.
  await audio.evaluate((element: HTMLAudioElement) => { element.dispatchEvent(new Event('ended')); });
  const second = page.locator(`audio[src*="${book.tracks[1].id}"]`);
  await expect.poll(() => second.evaluate((element: HTMLAudioElement) => element.currentTime)).toBeGreaterThan(1);
});

test('a chapter chosen after the end-of-chapter timer went off is not held back by it', async ({ page, server }) => {
  await page.route(url => url.pathname === '/api/books', async route => {
    const response = await route.fetch();
    if (!response.ok()) return route.fulfill({ response });
    const books = await response.json() as Book[];
    for (const book of books) {
      book.chapters[0].endSeconds = 170;
      book.chapters[1] = { ...book.chapters[1], trackId: book.tracks[0].id, trackIndex: 0, startSeconds: 170, endSeconds: 360 };
    }
    return route.fulfill({ response, json: books });
  });
  const book = await setup(page, server);
  await play(page);
  const setTimer = async () => {
    await page.getByRole('button', { name: 'Sleep timer', exact: true }).click();
    await page.getByRole('dialog').getByRole('button', { name: 'End of chapter' }).click();
  };
  await setTimer();
  const audio = page.locator('audio');
  await audio.evaluate((element: HTMLAudioElement) => { element.currentTime = 168; });
  await expect(page.getByRole('button', { name: 'Sleep timer', exact: true })).toBeVisible({ timeout: 15_000 });
  await expect.poll(() => audio.evaluate((element: HTMLAudioElement) => element.paused)).toBe(true);
  const slider = page.getByRole('slider', { name: 'Playback position in 02 Track' });
  await slider.fill('6');
  await slider.press('Tab');
  await setTimer();
  await expect(page.getByRole('button', { name: 'End of chapter', exact: true })).toBeVisible();
  // The end reaches a player that has not been drawn playing since the stop.
  await audio.evaluate((element: HTMLAudioElement) => { element.dispatchEvent(new Event('ended')); });
  const second = page.locator(`audio[src*="${book.tracks[1].id}"]`);
  await expect.poll(() => second.evaluate((element: HTMLAudioElement) => element.currentTime)).toBeGreaterThan(1);
});

test('uploading a CUE sheet makes a chapter seekable inside a single recording', async ({ page, server }) => {
  await setup(page, server);
  await page.getByRole('button', { name: 'Upload audiobook', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: 'Upload audiobook' });
  const picker = dialog.locator('input[type=file]');
  const cue = { name: 'Chapters #1.CUE', mimeType: 'text/plain', buffer: Buffer.from(
    'FILE "Disc 1.wav" WAVE\nTRACK 01 AUDIO\nTITLE Arrival\nINDEX 01 00:00:00\nTRACK 02 AUDIO\nTITLE "The crossing"\nINDEX 01 01:04:15'
  ) };
  await picker.setInputFiles(cue);
  const upload = dialog.getByRole('button', { name: 'Upload to library' });
  await expect(upload).toBeDisabled();
  const audio = await readFile(join(server.directory, 'library', 'First Book', '01 Track.wav'));
  await picker.setInputFiles([cue, { name: 'Disc 1.wav', mimeType: 'audio/wav', buffer: audio }]);
  await expect(dialog.getByLabel('Book name', { exact: true })).toHaveValue('Disc 1');
  await upload.click();
  await expect(dialog).toHaveCount(0);

  await page.locator('.book-row').filter({ hasText: 'Disc 1' }).click();
  const contents = page.locator('.track-list-section');
  const toggle = contents.getByRole('button', { name: /Chapters.*2 Markers/i });
  await expect(toggle).toBeVisible();
  if (await toggle.getAttribute('aria-expanded') === 'false') await toggle.click();
  await contents.getByRole('button', { name: /The crossing/ }).click();
  await expect.poll(() => position(page)).toBeGreaterThanOrEqual(64.2);
  expect(await position(page)).toBeLessThan(69);
});

for (const outcome of ['start', 'cancel', 'data saver', 'resume on first track', 'resume on later track'] as const) {
  test(`preparing audio during the progress check respects ${outcome}`, async ({ page, server }) => {
    if (outcome === 'data saver') {
      await page.addInitScript(() => Object.defineProperty(navigator, 'connection', { value: { saveData: true } }));
    }
    const book = await setup(page, server);
    const firstTrack = book.tracks[0];
    const secondTrack = book.tracks[1];
    const resume = outcome.startsWith('resume');
    const later = outcome === 'resume on later track';
    const target = later ? secondTrack : firstTrack;
    const starts = await page.evaluateHandle(() => {
      const events: string[] = [];
      document.addEventListener('play', (event) => {
        events.push(new URL((event.target as HTMLAudioElement).currentSrc).pathname);
      }, true);
      return events;
    });
    await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
    const playButton = page.getByRole('button', { name: 'Play First Book', exact: true }).first();
    let held!: import('@playwright/test').Route;
    await page.route(`**/api/books/${book.id}/progress`, route => {
      if (!held && route.request().method() === 'GET') held = route;
      else return route.continue();
    });
    await playButton.click();
    await expect.poll(() => !!held).toBe(true);
    await expect(page.locator('audio')).toHaveCount(1);
    const prepared = page.locator('audio[src]');
    if (outcome === 'data saver') {
      await expect(prepared).toHaveCount(0);
      expect(await starts.jsonValue()).toEqual([]);
      await held.continue();
      await expect.poll(() => position(page)).toBeGreaterThan(0);
      expect(await starts.jsonValue()).toEqual([new URL(firstTrack.streamUrl, server.url).pathname]);
      return;
    }
    await expect.poll(() => prepared.evaluate((audio: HTMLAudioElement) => audio.readyState)).toBeGreaterThan(0);
    const node = await prepared.elementHandle();
    expect(await node!.evaluate(element => (element as HTMLAudioElement).paused)).toBe(true);
    expect(await starts.jsonValue()).toEqual([]);
    expect(await server.progress(book.id)).toBeNull();
    if (outcome === 'cancel') await playButton.click();
    if (resume) {
      await server.json(`/api/books/${book.id}/progress`, 'PUT', {
        trackId: target.id, positionSeconds: 45, bookPositionSeconds: later ? 225 : 45, durationSeconds: 360,
        intentionalSeek: true
      });
    }
    const progressRead = page.waitForResponse(response => response.request() === held.request());
    await held.continue();
    await progressRead;
    await expect(page.locator('audio')).toHaveCount(1);
    if (outcome === 'cancel') {
      expect(await starts.jsonValue()).toEqual([]);
      expect(await node!.evaluate(element => element.isConnected || element.hasAttribute('src'))).toBe(false);
      expect(await server.progress(book.id)).toBeNull();
    } else {
      await expect.poll(() => position(page)).toBeGreaterThan(resume ? 45 : 0);
      // What lets an update tell a paused player from a stalled download.
      await expect(page.locator('audio')).toHaveAttribute('src', /[?&]play=1(&|$)/);
      expect(await starts.jsonValue()).toEqual([new URL(target.streamUrl, server.url).pathname]);
      expect(await node!.evaluate(element => element.isConnected)).toBe(!later);
    }
  });
}

for (const [browser, userAgent] of [
  ['Firefox', 'Mozilla/5.0 (X11; Linux x86_64; rv:152.0) Gecko/20100101 Firefox/152.0'],
  ['Firefox on iPhone', 'Mozilla/5.0 (iPhone; CPU iPhone OS 27_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) FxiOS/152.0 Mobile/15E148 Safari/605.1.15']
]) {
  test(`an update still waits for a listener in ${browser}`, async ({ page, server }) => {
    await page.addInitScript(value => Object.defineProperty(navigator, 'userAgent', { value }), userAgent);
    await setup(page, server);
    await play(page);
    await expect(page.locator('audio')).not.toHaveAttribute('src', /[?&]play=1(&|$)/);
  });
}

test('a book begun on another device since the shelf loaded keeps the place heard here', async ({ page, server }) => {
  const book = await setup(page, server);
  await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
  await server.json(`/api/books/${book.id}/progress`, 'PUT', {
    trackId: book.tracks[0].id, positionSeconds: 45, bookPositionSeconds: 45, durationSeconds: 360, intentionalSeek: true
  });
  const answers: boolean[] = [];
  page.on('response', async response => {
    if (response.request().method() !== 'PUT' || !response.url().endsWith('/progress')) return;
    answers.push((await response.json()).accepted);
  });
  const writesSettled = trackProgressWrites(page);
  await page.getByRole('button', { name: 'Play First Book', exact: true }).first().click();
  await expect.poll(() => position(page)).toBeGreaterThan(48);
  await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
  await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.paused)).toBe(true);
  const heard = await position(page);
  expect(heard).toBeGreaterThan(48);
  // The earlier resume write can be quiet before the pause event starts its own save.
  await expect.poll(async () => Math.abs((await server.progress(book.id))!.positionSeconds - heard)).toBeLessThan(1);
  await writesSettled();
  expect(answers.length).toBeGreaterThan(0);
  expect(answers).not.toContain(false);
});

test('a chapter chosen during the progress check wins over the earlier Play', async ({ page, server }) => {
  await page.clock.install();
  const book = await setup(page, server);
  await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
  const contents = page.locator('.track-list-section');
  const toggle = contents.getByRole('button', { name: /Chapters.*2 Markers/i });
  if (await toggle.getAttribute('aria-expanded') === 'false') await toggle.click();
  let held!: import('@playwright/test').Route;
  await page.route(`**/api/books/${book.id}/progress`, route => {
    if (!held && route.request().method() === 'GET') held = route;
    else return route.continue();
  });
  // Keep the 2.5 s startup deadline from aborting the held request on a
  // slow worker. This test needs a late response while track two plays.
  await page.clock.pauseAt(new Date(Date.now() + 1000));
  await page.getByRole('button', { name: 'Play First Book', exact: true }).first().click();
  await expect.poll(() => !!held).toBe(true);
  await contents.getByRole('button', { name: /02 Track/ }).click();
  const second = page.locator(`audio[src*="${new URL(book.tracks[1].streamUrl, server.url).pathname}"]`);
  await expect.poll(() => second.evaluate((audio: HTMLAudioElement) => audio.paused)).toBe(false);
  await held.fulfill({ json: null });
  expect(await held.request().response()).not.toBeNull();
  await page.clock.resume();
  await expect(page.locator('audio')).toHaveCount(1);
  await expect.poll(() => position(page)).toBeGreaterThan(0.5);
  await expect(second).toHaveCount(1);
});

test('cancelling a pending book switch leaves the original player running', async ({ page, server }) => {
  await setup(page, server);
  await play(page);
  const original = await page.locator('audio').elementHandle();
  const second = (await server.books()).find(book => book.title === 'Second Book')!;
  await page.locator('.book-row').filter({ hasText: 'Second Book' }).click();
  const start = page.getByRole('button', { name: 'Play Second Book', exact: true }).first();
  let held!: import('@playwright/test').Route;
  await page.route(`**/api/books/${second.id}/progress`, route => {
    if (route.request().method() === 'GET') held = route;
    else return route.continue();
  });
  await start.click();
  await expect.poll(() => !!held).toBe(true);
  await expect(page.locator('audio')).toHaveCount(2);
  const previous = await original!.evaluate(element => (element as HTMLAudioElement).currentTime);
  await start.click();
  const progressRead = page.waitForResponse(response => response.request() === held.request());
  await held.continue();
  await expect(page.locator('audio')).toHaveCount(1);
  await progressRead;
  await expect.poll(() => position(page)).toBeGreaterThan(previous);
  expect(await original!.evaluate(element => element.isConnected)).toBe(true);
  expect(await server.progress(second.id)).toBeNull();
});

test('browsing another book and pausing the mini-player keeps the live position', async ({ page, server }) => {
  const book = await setup(page, server);
  await play(page);
  await page.getByRole('button', { name: 'Forward 30 seconds', exact: true }).first().click();
  await expect.poll(() => position(page)).toBeGreaterThan(30);
  await page.locator('.book-row').filter({ hasText: 'Second Book' }).click();
  const mini = page.getByRole('complementary', { name: 'Mini player' });
  await expect(mini).toBeVisible();
  const before = await position(page);
  await mini.getByRole('button', { name: 'Pause', exact: true }).click();
  await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.paused)).toBe(true);
  const paused = await position(page);
  expect(paused).toBeGreaterThanOrEqual(before);
  await expect.poll(async () => Math.abs((await server.progress(book.id))!.positionSeconds - paused)).toBeLessThan(1);
  await expectResume(page, paused);
  await mini.getByRole('button', { name: 'Play', exact: true }).click();
  await expect.poll(() => position(page)).toBeGreaterThan(paused + 1);
});

test('editing the playing book updates lock-screen metadata without changing its position', async ({ page, server }) => {
  await setup(page, server);
  await play(page);
  const saved = await seekAndPause(page);
  await expect.poll(() => page.evaluate(() => navigator.mediaSession.metadata?.album)).toBe('First Book');
  await page.getByRole('button', { name: 'View details', exact: true }).click();
  await page.getByRole('button', { name: 'Full book page', exact: true }).click();
  await page.getByRole('button', { name: 'Edit info for First Book', exact: true }).click();
  await page.getByLabel('Title', { exact: true }).fill('Updated title');
  await page.getByLabel('Author', { exact: true }).fill('Updated author');
  await page.getByRole('button', { name: 'Save Info', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Edit book info' })).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => ({
    album: navigator.mediaSession.metadata?.album,
    artist: navigator.mediaSession.metadata?.artist
  }))).toEqual({ album: 'Updated title', artist: 'Updated author' });
  await expectResume(page, saved);
});

test('listening after a server save with a lost response keeps its newer position', async ({ page, server }) => {
  const book = await setup(page, server);
  const settled = trackProgressWrites(page);
  await play(page);
  const paused = await seekAndPause(page);
  await settled();
  await expect.poll(async () => (await server.progress(book.id))?.recording?.id).toMatch(/^[a-f0-9]{32}$/);
  let loseNext = true;
  let committed!: () => void;
  const lostSave = new Promise<void>(resolve => { committed = resolve; });
  await page.route('**/api/books/*/progress', async route => {
    if (route.request().method() !== 'PUT' || !loseNext) return route.continue();
    loseNext = false;
    const response = await route.fetch();
    expect((await response.json()).accepted).toBe(true);
    await route.abort('failed');
    committed();
  });
  const checkpoint = (seconds: number) => page.evaluate(seconds => {
    document.querySelector('audio')!.currentTime = seconds;
    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    document.dispatchEvent(new Event('visibilitychange'));
  }, seconds);
  await checkpoint(paused + 15);
  await lostSave;
  const first = (await server.progress(book.id))!;
  expect(first.bookPositionSeconds).toBeCloseTo(paused + 15, 0);
  await checkpoint(paused + 30);
  await expect.poll(async () => (await server.progress(book.id))?.bookPositionSeconds).toBeCloseTo(paused + 30, 0);
  const recovered = (await server.progress(book.id))!;
  expect(recovered.recording!.id).toBe(first.recording!.id);
  expect(recovered.recording!.sequence).toBeGreaterThan(first.recording!.sequence);
});

async function expectBufferedSeek(page: Page, target: number) {
  await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement, target) => {
    for (let index = 0; index < audio.buffered.length; index++) {
      if (audio.buffered.start(index) <= target && audio.buffered.end(index) >= target + 3) return true;
    }
    return false;
  }, target)).toBe(true);
}

test('pause, reload and server crash preserve accounts, library identity and progress', async ({ page, server }) => {
  const book = await setup(page, server);
  const original = await server.books();
  await play(page);
  const saved = await seekAndPause(page);
  await expect.poll(async () => Math.abs((await server.progress(book.id))!.positionSeconds - saved)).toBeLessThan(1);
  await page.reload();
  await expectResume(page, saved);
  await server.restartAfterCrash();
  expect((await server.books()).map(b => [b.id, b.tracks.map(t => t.id)]))
    .toEqual(original.map(b => [b.id, b.tracks.map(t => t.id)]));
  expect(Math.abs((await server.progress(book.id))!.positionSeconds - saved)).toBeLessThan(1);
  await page.reload();
  await expectResume(page, saved);
  await expect(page.locator('.book-row')).toHaveCount(2);
});

for (const resumedBeforeResponse of [false, true]) {
  test(`a stale foreground response ${resumedBeforeResponse ? 'retries after another resume' : 'cannot seek while hidden'}`, async ({ page, server }) => {
    const book = await setup(page, server);
    await play(page);
    const saved = await seekAndPause(page);
    await expect.poll(async () => Math.abs((await server.progress(book.id))!.positionSeconds - saved)).toBeLessThan(1);
    await page.reload();
    await expectResume(page, saved);
    // This restored, untouched player must not write over another device.
    const remote = await server.json(`/api/books/${book.id}/progress`, 'PUT', {
      trackId: book.tracks[0].id,
      positionSeconds: 90,
      bookPositionSeconds: 90,
      durationSeconds: 180,
      intentionalSeek: true
    });
    let requests = 0;
    let release!: () => void;
    let requested!: () => void;
    const held = new Promise<void>(resolve => { release = resolve; });
    const started = new Promise<void>(resolve => { requested = resolve; });
    await page.route(`**/api/books/${book.id}/progress`, async route => {
      if (route.request().method() !== 'GET') return route.continue();
      requests += 1;
      requested();
      await held;
      await route.fulfill({ json: remote });
    });
    const visibility = (value: 'visible' | 'hidden') => page.evaluate(state => {
      Object.defineProperty(document, 'visibilityState', { configurable: true, value: state });
      document.dispatchEvent(new Event('visibilitychange'));
    }, value);
    await visibility('hidden');
    await visibility('visible');
    await started;
    await visibility('hidden');
    if (resumedBeforeResponse) await visibility('visible');
    release();
    await page.waitForLoadState('networkidle');
    if (!resumedBeforeResponse) {
      await expectResume(page, saved);
      await visibility('visible');
    }
    await expectResume(page, 90);
    expect(requests).toBe(2);
  });
}

test('a paused player returning to the foreground adopts a rewind from another device', async ({ page, server }) => {
  // Time flows normally; the clock only lets the away period below be skipped.
  await page.clock.install();
  const book = await setup(page, server);
  const progressWritesSettled = trackProgressWrites(page);
  await play(page);
  const saved = await seekAndPause(page);
  await expect.poll(async () => Math.abs((await server.progress(book.id))!.positionSeconds - saved)).toBeLessThan(1);
  const visibility = (value: 'visible' | 'hidden') => page.evaluate(state => {
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: state });
    document.dispatchEvent(new Event('visibilitychange'));
  }, value);
  await visibility('hidden');
  // This device's pause and backgrounding saves must land before the rewind:
  // the server keeps whichever write arrives last.
  await progressWritesSettled();
  // Another device rewinds while this one is away, for longer than the 2 s
  // periodic save interval: a resume that saved would stamp the stale spot.
  await server.json(`/api/books/${book.id}/progress`, 'PUT', {
    trackId: book.tracks[0].id,
    positionSeconds: 20,
    bookPositionSeconds: 20,
    durationSeconds: 180,
    intentionalRegression: true
  });
  await page.clock.fastForward(2500);
  const staleWrites: number[] = [];
  await page.route(`**/api/books/${book.id}/progress`, route => {
    const body = route.request().method() === 'GET' ? null : route.request().postDataJSON();
    if (body && Math.abs(body.positionSeconds - 20) >= 1) staleWrites.push(body.positionSeconds);
    return route.continue();
  });
  await visibility('visible');
  await expectResume(page, 20);
  expect(Math.abs((await server.progress(book.id))!.positionSeconds - 20)).toBeLessThan(1);
  expect(staleWrites).toEqual([]);
});

test('offline pause survives tab closure and synchronizes after reconnect', async ({ page, context, server }) => {
  const book = await setup(page, server);
  await play(page);
  // Visit where the 30-second skip below will land while still connected.
  // Chromium can suspend the download partway through even this small file,
  // so waiting for a longer buffer at the start may never finish.
  const seek = page.getByRole('slider', { name: /^Playback position/ }).first();
  await seek.fill('30');
  await seek.press('Tab');
  await expect.poll(() => position(page)).toBeGreaterThanOrEqual(29);
  await expectBufferedSeek(page, 45);
  await seek.fill('5');
  await seek.press('Tab');
  await expect.poll(() => position(page)).toBeLessThan(10);
  await expect.poll(async () => (await server.progress(book.id))?.positionSeconds ?? 0).toBeLessThan(15);
  await context.setOffline(true);
  const saved = await seekAndPause(page);
  await page.close();
  await context.setOffline(false);
  const reopened = await context.newPage();
  await reopened.goto(server.url);
  await expectResume(reopened, saved);
  await reopened.getByRole('button', { name: 'Play', exact: true }).first().click();
  await expect.poll(() => position(reopened)).toBeGreaterThan(saved + 1);
  await reopened.getByRole('button', { name: 'Pause', exact: true }).first().click();
  await expect.poll(async () => (await server.progress(book.id))?.positionSeconds ?? 0).toBeGreaterThanOrEqual(saved);
});

for (const scenario of [
  { name: 'rewind', target: 90, remote: null },
  { name: 'restart', target: 0, remote: null },
  { name: 'rewind superseded by another device', target: 90, remote: 160 }
]) {
  test(`an offline ${scenario.name} survives tab closure and reconnect`, async ({ page, context, server }) => {
    const book = await setup(page, server);
    await play(page);
    const seek = page.getByRole('slider', { name: /^Playback position/ }).first();
    const target = scenario.target;
    // Visit the offline destination while connected. Chromium may buffer only
    // a window around the playhead, so an end beyond 150 says nothing about
    // whether a rewind to 90 (or the start) is available without the server.
    await seek.fill(String(target));
    await seek.press('Tab');
    await expect.poll(async () => Math.abs(await position(page) - target)).toBeLessThan(3);
    await expectBufferedSeek(page, target);
    await seek.fill('120');
    await seek.press('Tab');
    await expect.poll(() => position(page)).toBeGreaterThanOrEqual(119);
    await expect.poll(async () => (await server.progress(book.id))?.bookPositionSeconds ?? 0).toBeGreaterThanOrEqual(119);
    await expectBufferedSeek(page, target);
    await context.setOffline(true);
    await seek.fill(String(target));
    await seek.press('Tab');
    await expect.poll(async () => Math.abs(await position(page) - target)).toBeLessThan(3);
    await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
    await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.paused)).toBe(true);
    await expect.poll(() => page.evaluate(() => Object.keys(localStorage).filter(key => key.startsWith('operalibre.progressSeekIntent.v1.')).length)).toBe(1);
    const saved = await position(page);
    await page.close();
    if (scenario.remote !== null) {
      await server.json(`/api/books/${book.id}/progress`, 'PUT', {
        trackId: book.tracks[0].id, positionSeconds: scenario.remote, bookPositionSeconds: scenario.remote, intentionalSeek: true
      });
    }
    await context.setOffline(false);
    const reopened = await context.newPage();
    await reopened.goto(server.url);
    const expected = scenario.remote ?? saved;
    await expectResume(reopened, expected);
    await expect.poll(async () => Math.abs((await server.progress(book.id))!.bookPositionSeconds - expected)).toBeLessThan(1);
    await expect.poll(() => reopened.evaluate(() => Object.keys(localStorage).filter(key => key.startsWith('operalibre.progressSeekIntent.v1.')).length)).toBe(0);
  });
}

/** The same account on another device, opening the book from the shelf. */
async function resumeOnSecondDevice(browser: Browser, server: AppServer) {
  const context = await browser.newContext();
  const device = await context.newPage();
  await device.goto(server.url);
  await device.getByRole('button', { name: 'Connect', exact: true }).click();
  await device.getByLabel('Username', { exact: true }).fill('owner');
  await device.getByLabel('Password', { exact: true }).fill('fixture-password-123');
  await device.getByRole('button', { name: 'Sign in', exact: true }).click();
  await device.locator('.book-row').filter({ hasText: 'First Book' }).click();
  await device.locator('.player-pane').getByRole('button', { name: /^(Play|Resume|Continue) First Book/ }).first().click();
  await expect.poll(() => device.locator('audio').evaluate((audio: HTMLAudioElement) => !audio.paused)).toBe(true);
  const resumedAt = await position(device);
  await context.close();
  return resumedAt;
}

const setVisibility = (page: Page, value: 'visible' | 'hidden') => page.evaluate(state => {
  Object.defineProperty(document, 'visibilityState', { configurable: true, value: state });
  Object.defineProperty(document, 'hidden', { configurable: true, value: state === 'hidden' });
  document.dispatchEvent(new Event('visibilitychange'));
}, value);

/** Listens on with the server away and pauses, which is the only save that fails. */
async function pauseUnanswered(page: Page) {
  const from = await position(page);
  await expect.poll(() => position(page)).toBeGreaterThan(from + 3);
  const refused = page.waitForEvent('requestfailed', request => request.method() === 'PUT');
  await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
  await refused;
  return position(page);
}

// Nothing touches the page after the pause: the next save would send the place anyway.
for (const outage of ['the network drops', 'the server stops and the tab is hidden'] as const) {
  test(`a pause made while ${outage} reaches the server once it answers`, async ({ page, context, browser, server }) => {
    test.setTimeout(90_000);
    const book = await setup(page, server);
    await play(page);
    await expectBufferedSeek(page, 40);
    await expectFirstSave(server, book.id);
    if (outage === 'the network drops') await context.setOffline(true);
    else await server.stop('SIGKILL');
    const saved = await pauseUnanswered(page);
    if (outage === 'the network drops') await context.setOffline(false);
    else {
      await setVisibility(page, 'hidden');
      await server.start();
    }
    await expect.poll(async () => Math.abs((await server.progress(book.id))!.bookPositionSeconds - saved),
      { timeout: 35_000 }).toBeLessThan(1);
    expect(await position(page)).toBeCloseTo(saved, 0);
    expect(await resumeOnSecondDevice(browser, server)).toBeGreaterThan(saved - 1);
  });
}

test('a pause sent late leaves a newer place from another device alone and follows it', async ({ page, context, server }) => {
  const book = await setup(page, server);
  await play(page);
  await expectBufferedSeek(page, 40);
  await expectFirstSave(server, book.id);
  await context.setOffline(true);
  await pauseUnanswered(page);
  await server.json(`/api/books/${book.id}/progress`, 'PUT', {
    trackId: book.tracks[0].id, positionSeconds: 60, bookPositionSeconds: 60, intentionalSeek: true
  });
  const answered = page.waitForResponse(response => new URL(response.url()).pathname.endsWith('/progress/resend'));
  await context.setOffline(false);
  expect((await (await answered).json()).accepted).toBe(false);
  await expectResume(page, 60);
  expect((await server.progress(book.id))!.bookPositionSeconds).toBe(60);
});

// The listing calls every book ten hours long, so a row reads the same for a
// minute of listening at a time.
async function listLongBooks(page: Page) {
  await page.route(url => url.pathname === '/api/books', async route => {
    if (route.request().method() !== 'GET') return route.continue();
    const response = await route.fetch();
    if (response.status() !== 200) return route.fulfill({ response });
    const books = (await response.json() as Book[]).map(book => ({ ...book, durationSeconds: 36_000 }));
    return route.fulfill({ response, json: books });
  });
}

test('the shelf stays untouched between saves and shows a jump, a rewind and a finish at once', async ({ page, server }) => {
  await listLongBooks(page);
  await setup(page, server);
  await play(page);
  const row = page.locator('.book-row').filter({ hasText: 'First Book' });
  const seek = page.getByRole('slider', { name: /^Playback position/ }).first();
  const atOnce = { timeout: 3000 };
  await expect(row).toContainText('10h left');
  const changes = await page.locator('.book-list').evaluateHandle(list => {
    const seen: string[] = [];
    new MutationObserver(records => seen.push(...records.map(record => `${record.type} ${record.attributeName ?? ''}`)))
      .observe(list, { subtree: true, childList: true, characterData: true, attributes: true });
    return seen;
  });
  // Three saves' worth of listening.
  const from = await position(page);
  await expect.poll(() => position(page)).toBeGreaterThan(from + 6.5);
  expect(await changes.jsonValue()).toEqual([]);

  await seek.fill('100');
  await seek.press('Tab');
  await expect(row).toContainText('9h 59m left', atOnce);
  await seek.fill('20');
  await seek.press('Tab');
  await expect(row).toContainText('10h left', atOnce);
  await page.getByRole('button', { name: 'View details', exact: true }).click();
  await page.getByRole('button', { name: 'Mark finished', exact: true }).click();
  await page.getByRole('dialog', { name: 'Mark finished?', exact: true }).getByRole('button', { name: 'Mark finished', exact: true }).click();
  await expect(row).toContainText('Finished', atOnce);
  await row.click();
  await page.getByRole('button', { name: 'Mark First Book unfinished', exact: true }).click();
  await page.getByRole('dialog', { name: 'Mark unfinished?', exact: true }).getByRole('button', { name: 'Mark unfinished', exact: true }).click();
  await expect(row).not.toContainText('Finished', atOnce);
});

// The save that starts a book can still say 0, and the next one reaches the
// server 15 seconds later. That it arrived is enough to show the book took over.
async function expectFirstSave(server: AppServer, bookId: string) {
  await expect.poll(async () => await server.progress(bookId) !== null).toBe(true);
}

// The server refuses to say where the book is, so the app has only its own
// copies to go by. The shelf's has no position: playing from it would start over.
for (const action of ['Play in Up Next', 'Continue reading in Up Next', 'the book page opened from its row'] as const) {
  test(`with no answer from the server, ${action} resumes from the newest saved position`, async ({ page, server }) => {
    await listLongBooks(page);
    const book = await setup(page, server);
    const second = (await server.books()).find(entry => entry.title === 'Second Book')!;
    const queue = page.getByRole('region', { name: 'Listening and queue', exact: true });
    await play(page);
    const newest = await seekAndPause(page);
    const playing = () => page.locator('audio').evaluate((audio: HTMLAudioElement) => !audio.paused);
    await page.locator('.book-row').filter({ hasText: 'Second Book' }).click();
    await page.getByRole('button', { name: 'Play Second Book', exact: true }).first().click();
    await expectFirstSave(server, second.id);
    await page.route(`**/api/books/${book.id}/progress`, route =>
      route.request().method() === 'GET' ? route.abort() : route.continue());
    if (action === 'the book page opened from its row') {
      await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
      await page.locator('.player-pane').getByRole('button', { name: /^(Play|Resume|Continue) First Book/ }).first().click();
    } else {
      await queue.getByRole('button', { name: `${action.replace(' in Up Next', '')} First Book`, exact: true }).click();
    }
    await expect(queue.getByRole('listitem').first()).toContainText('First Book');
    await expect.poll(() => position(page)).toBeGreaterThan(newest - 1);
    expect(await position(page)).toBeLessThan(newest + 15);
    if (action !== 'Continue reading in Up Next') await expect.poll(playing).toBe(true);
    expect((await server.progress(book.id))!.positionSeconds).toBeGreaterThan(newest - 1);
  });
}

for (const scenario of ['listening', 'listening offline', 'another device moved it'] as const) {
  test(`returning to a book from the shelf lands on its newest position after ${scenario}`, async ({ page, context, server }) => {
    await listLongBooks(page);
    const book = await setup(page, server);
    const second = (await server.books()).find(entry => entry.title === 'Second Book')!;
    const queue = page.getByRole('region', { name: 'Listening and queue', exact: true });
    await play(page);
    await page.getByRole('button', { name: 'Forward 30 seconds', exact: true }).first().click();
    await expect.poll(() => position(page)).toBeGreaterThan(32);
    if (scenario === 'listening offline') {
      await expectBufferedSeek(page, 45);
      await context.setOffline(true);
    }
    const from = await position(page);
    await expect.poll(() => position(page)).toBeGreaterThan(from + 7);
    // Opening the book that is playing leaves it exactly where it is.
    await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
    await queue.getByRole('button', { name: 'Continue reading First Book', exact: true }).click();
    expect(await position(page)).toBeGreaterThan(from + 7);
    let newest = await position(page);
    if (scenario === 'listening offline') {
      await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
      newest = await position(page);
      await context.setOffline(false);
    }

    await page.locator('.book-row').filter({ hasText: 'Second Book' }).click();
    await page.getByRole('button', { name: 'Play Second Book', exact: true }).first().click();
    await expectFirstSave(server, second.id);
    if (scenario === 'another device moved it') {
      newest = 120;
      await server.json(`/api/books/${book.id}/progress`, 'PUT', {
        trackId: book.tracks[0].id, positionSeconds: newest, bookPositionSeconds: newest, intentionalSeek: true
      });
    }
    await queue.getByRole('button', { name: 'Play First Book', exact: true }).click();
    await expect(queue.getByRole('button', { name: 'Pause First Book', exact: true })).toBeVisible();
    await expect.poll(() => position(page)).toBeGreaterThan(newest - 1);
    expect(await position(page)).toBeLessThan(newest + 15);
    await expect.poll(async () => (await server.progress(book.id))!.positionSeconds).toBeGreaterThan(newest - 1);
  });
}

test('signing out stops audio and keeps listening progress scoped to the account', async ({ page, server }) => {
  const book = await setup(page, server);
  await server.json('/api/users', 'POST', { username: 'reader', password: 'fixture-password-456', isAdmin: false });
  await play(page);
  const saved = await seekAndPause(page);
  await expect.poll(async () => (await server.progress(book.id))?.positionSeconds ?? 0).toBeGreaterThan(30);
  await page.getByRole('button', { name: 'Play', exact: true }).first().click();
  await page.getByRole('button', { name: 'Account menu', exact: true }).click();
  await page.getByRole('menuitem', { name: 'Sign out', exact: true }).click();
  await expect(page.locator('audio')).toHaveCount(0);
  await page.getByLabel('Username', { exact: true }).fill('reader');
  await page.getByLabel('Password', { exact: true }).fill('fixture-password-456');
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(page.locator('.book-row')).toHaveCount(2);
  await play(page);
  expect(await position(page)).toBeLessThan(saved - 10);
});

/** The place this browser would come back to after a reload. */
const checkpoint = (page: Page, book: Book) => page.evaluate(id => Object.entries(localStorage)
  .filter(([key]) => key.startsWith('operalibre.progressCheckpoint.v1')).map(([, value]) => JSON.parse(value))
  .filter(progress => progress.bookId === id).map(progress => [progress.trackId, progress.positionSeconds])[0], book.id);

/** When that place was last written. */
const checkpointTime = (page: Page, book: Book) => page.evaluate(id => Math.max(0, ...Object.entries(localStorage)
  .filter(([key]) => key.startsWith('operalibre.progressCheckpoint.v1')).map(([, value]) => JSON.parse(value))
  .filter(progress => progress.bookId === id).map(progress => Date.parse(progress.localUpdatedAt ?? progress.updatedAt))), book.id);

const mainPlay = (page: Page) => page.getByRole('button', { name: 'Play', exact: true }).first();
const mainPause = (page: Page) => page.getByRole('button', { name: 'Pause', exact: true }).first();

/** Counts the audio element's own requests for a file, leaving out the fetch that asks why one failed. */
function countLoads(page: Page, track: Book['tracks'][number]) {
  const loads = { count: 0 };
  page.on('request', request => {
    if (request.resourceType() === 'media' && request.url().includes(`${track.id}/stream`)) loads.count += 1;
  });
  return loads;
}

/** Media errors the player has been told about. */
const failures = (page: Page) => page.evaluateHandle(() => {
  const seen = { count: 0 };
  document.addEventListener('error', event => { if (event.target instanceof HTMLAudioElement) seen.count += 1; }, true);
  return seen;
});

/** The clock each time sound starts, the first of them being where it came back. */
const heardFrom = (page: Page) => page.evaluateHandle(() => {
  const clock: number[] = [];
  document.addEventListener('playing', event => clock.push((event.target as HTMLAudioElement).currentTime), true);
  return clock;
});

/** Presses Play for a file that cannot be had, and waits until the player has dealt with the refusal. */
async function pressPlayInVain(page: Page, book: Book, failed: Awaited<ReturnType<typeof failures>>) {
  const before = (await failed.jsonValue()).count;
  const kept = await checkpointTime(page, book);
  await mainPlay(page).click();
  await expect.poll(async () => (await failed.jsonValue()).count).toBe(before + 1);
  // The refusal ends in a pause, whose save is the last thing it does.
  await expect.poll(() => checkpointTime(page, book)).toBeGreaterThan(kept);
  await expect(mainPlay(page)).toBeVisible();
}

const audioOf = (page: Page, track: Book['tracks'][number]) => page.locator(`audio[src*="${track.id}"]`);

/** Moves to three seconds before the end of a file, and waits until the rest of it is here. */
async function waitNearFileEnd(player: ReturnType<typeof audioOf>) {
  await player.evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration - 3; });
  await expect.poll(() => player.evaluate((audio: HTMLAudioElement) => {
    for (let index = 0; index < audio.buffered.length; index += 1) {
      if (audio.buffered.start(index) <= audio.currentTime && audio.buffered.end(index) > audio.duration - 0.1) return true;
    }
    return false;
  })).toBe(true);
}

test('Play loads a file again after the server was away at the file change', async ({ page, server }) => {
  const book = await setup(page, server);
  const [first, second] = book.tracks;
  const failed = await failures(page);
  await play(page);
  // The book's page shows it; the Now Playing card on screen here does not.
  const failure = page.getByText('This audio track could not be loaded.').first();
  // Only the last seconds have to be here for the file to run out without a server.
  await mainPause(page).click();
  await waitNearFileEnd(audioOf(page, first));
  await server.stop();
  await mainPlay(page).click();
  await expect.poll(async () => (await failed.jsonValue()).count, { timeout: 15_000 }).toBe(1);
  await expect(failure).toBeAttached();
  // The first failure is saved before the presses that follow are measured against it.
  await expect.poll(() => checkpoint(page, book)).toEqual([second.id, 0]);
  await expect(mainPlay(page)).toBeVisible();
  const loads = countLoads(page, second);
  for (let press = 1; press <= 3; press += 1) {
    await pressPlayInVain(page, book, failed);
    await expect(failure).toBeAttached();
    expect(await checkpoint(page, book)).toEqual([second.id, 0]);
    expect(loads.count).toBe(press);
  }
  await server.start();
  await mainPlay(page).click();
  await expect.poll(() => position(page)).toBeGreaterThan(1);
  await expect(failure).toHaveCount(0);
  await mainPause(page).click();
  const paused = await position(page);
  await expect.poll(async () => (await server.progress(book.id))?.trackId).toBe(second.id);
  await expect.poll(async () => Math.abs((await server.progress(book.id))!.positionSeconds - paused)).toBeLessThan(1);
});

test('a file that is gone still says so after Play, and keeps its place', async ({ page, server }) => {
  const book = await setup(page, server);
  const failed = await failures(page);
  await play(page);
  await rm(join(server.directory, 'library', 'First Book', '02 Track.wav'));
  await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration - 3; });
  const gone = page.getByText('The server no longer has this audio file.').first();
  await expect(gone).toBeAttached({ timeout: 20_000 });
  const loads = countLoads(page, book.tracks[1]);
  await pressPlayInVain(page, book, failed);
  await expect(gone).toBeAttached();
  expect(loads.count).toBe(1);
  expect(await checkpoint(page, book)).toEqual([book.tracks[1].id, 0]);
});

/**
 * Plays the first file from 0:55 and fails it before 1:00, because only its
 * first minute arrives and the rest is then refused. `link` decides what later requests for it meet.
 */
async function failMidFile(page: Page, server: AppServer) {
  const book = await setup(page, server);
  const failed = await failures(page);
  const minute = 44 + 60 * 16_000;
  let refuse!: () => void;
  const reached = new Promise<void>(resolve => { refuse = resolve; });
  const link = { state: 'cut' as 'cut' | 'held' | 'up', release: () => {} };
  await page.route(`**/tracks/${book.tracks[0].id}/stream*`, async route => {
    if (route.request().resourceType() !== 'media') return link.state === 'cut' ? route.abort() : route.continue();
    if (link.state === 'held') await new Promise<void>(resolve => { link.release = resolve; });
    if (link.state !== 'cut') return route.continue();
    const start = Number(/bytes=(\d+)-/.exec(await route.request().headerValue('range') ?? '')?.[1] ?? 0);
    // A refusal fails the file at once. Chromium retries a cut connection for
    // about half a minute first, and ends in the same error.
    if (start >= minute) {
      await reached;
      return route.fulfill({ status: 503 });
    }
    const file = await readFile(join(server.directory, 'library', 'First Book', '01 Track.wav'));
    return route.fulfill({
      status: 206, body: file.subarray(start, minute),
      headers: { 'Content-Type': 'audio/wav', 'Accept-Ranges': 'bytes', 'Content-Range': `bytes ${start}-${minute - 1}/${file.length}` }
    });
  });
  await play(page);
  const slider = page.getByRole('slider', { name: 'Playback position in 01 Track' });
  await slider.fill('55');
  await slider.press('Tab');
  await expect.poll(() => position(page)).toBeGreaterThan(56);
  refuse();
  await expect.poll(async () => (await failed.jsonValue()).count, { timeout: 20_000 }).toBeGreaterThan(0);
  await expect(mainPlay(page)).toBeVisible();
  expect(await page.locator('audio').evaluate((audio: HTMLAudioElement) => [audio.error?.code, audio.readyState > 0])).toEqual([2, true]);
  const [trackId, place] = await checkpoint(page, book);
  expect(trackId).toBe(book.tracks[0].id);
  expect(place).toBeGreaterThan(54);
  expect(place).toBeLessThan(61);
  return { book, failed, link, place, slider };
}

test('a file that failed in the middle comes back at the same place', async ({ page, server }) => {
  const { book, failed, link, place, slider } = await failMidFile(page, server);
  // Nothing at all can be had now, not even what had arrived before.
  await page.route(`**/tracks/${book.tracks[0].id}/stream*`, route => link.state === 'cut' ? route.abort() : route.fallback());
  for (let press = 1; press <= 2; press += 1) {
    await pressPlayInVain(page, book, failed);
    expect(await checkpoint(page, book)).toEqual([book.tracks[0].id, place]);
    expect(Math.abs(Number(await slider.inputValue()) - place)).toBeLessThanOrEqual(1);
  }
  link.state = 'up';
  const heard = await heardFrom(page);
  await mainPlay(page).click();
  await expect.poll(() => position(page)).toBeGreaterThan(place + 1);
  expect(Math.abs((await heard.jsonValue())[0] - place)).toBeLessThan(2);
  await mainPause(page).click();
  const paused = await position(page);
  await expect.poll(async () => Math.abs((await server.progress(book.id))!.bookPositionSeconds - paused)).toBeLessThan(1);
});

for (const { button, by, clock } of [
  { button: 'Rewind 15 seconds', by: -15, clock: 'kept' },
  { button: 'Forward 30 seconds', by: 30, clock: 'reset' }
] as const) {
  test(`${button} is where a file that fails in the same moment comes back, its clock ${clock}`, async ({ page, server }) => {
    const book = await setup(page, server);
    await play(page);
    const slider = page.getByRole('slider', { name: 'Playback position in 01 Track' });
    await slider.fill('60');
    await slider.press('Tab');
    await expect.poll(() => position(page)).toBeGreaterThan(61);
    const from = await page.evaluate(({ button, clock }) => {
      const audio = document.querySelector('audio')!;
      const before = audio.currentTime;
      // One task: the press, then the error, before the player can draw the move.
      document.querySelector<HTMLButtonElement>(`button[aria-label="${button}"]`)!.click();
      Object.defineProperty(audio, 'error', { value: { code: MediaError.MEDIA_ERR_NETWORK }, configurable: true });
      if (clock === 'reset') Object.defineProperty(audio, 'currentTime', { get: () => 0, set: () => {}, configurable: true });
      const load = audio.load.bind(audio);
      audio.load = () => {
        Reflect.deleteProperty(audio, 'error');
        Reflect.deleteProperty(audio, 'currentTime');
        Reflect.deleteProperty(audio, 'load');
        load();
      };
      audio.dispatchEvent(new Event('error'));
      return before;
    }, { button, clock });
    await expect(mainPlay(page)).toBeVisible();
    await expect.poll(async () => Math.abs((await checkpoint(page, book))[1] - (from + by))).toBeLessThan(1);
    const heard = await heardFrom(page);
    await mainPlay(page).click();
    await expect.poll(() => position(page)).toBeGreaterThan(from + by + 1);
    expect(Math.abs((await heard.jsonValue())[0] - (from + by))).toBeLessThan(1);
  });
}

test('a file that fails after the player missed clock updates keeps the place that was heard', async ({ page, server }) => {
  const book = await setup(page, server);
  await play(page);
  const last = await page.evaluateHandle(() => {
    // The clock runs on, but nothing tells the player, as when the page is busy.
    document.addEventListener('timeupdate', event => event.stopImmediatePropagation(), true);
    return document.querySelector('audio')!.currentTime;
  });
  const missed = await last.jsonValue();
  await expect.poll(() => position(page)).toBeGreaterThan(missed + 4);
  const heard = await page.evaluate(() => {
    const audio = document.querySelector('audio')!;
    Object.defineProperty(audio, 'error', { value: { code: MediaError.MEDIA_ERR_NETWORK }, configurable: true });
    const load = audio.load.bind(audio);
    audio.load = () => {
      Reflect.deleteProperty(audio, 'error');
      Reflect.deleteProperty(audio, 'load');
      load();
    };
    audio.dispatchEvent(new Event('error'));
    return audio.currentTime;
  });
  await expect(mainPlay(page)).toBeVisible();
  await expect.poll(async () => Math.abs((await checkpoint(page, book))[1] - heard)).toBeLessThan(0.5);
  const resumed = await heardFrom(page);
  await mainPlay(page).click();
  await expect.poll(async () => (await resumed.jsonValue()).length).toBeGreaterThan(0);
  expect(Math.abs((await resumed.jsonValue())[0] - heard)).toBeLessThan(0.5);
});

for (const state of ['paused', 'buffering'] as const) {
  test(`a rewind that never lands while ${state} is not undone by the failed clock`, async ({ page, server }) => {
    const book = await setup(page, server);
    await play(page);
    const slider = page.getByRole('slider', { name: 'Playback position in 01 Track' });
    await slider.fill('60');
    await slider.press('Tab');
    await expect.poll(() => position(page)).toBeGreaterThan(61);
    if (state === 'paused') {
      await mainPause(page).click();
      await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.paused)).toBe(true);
    }
    const from = await page.evaluate(() => {
      const audio = document.querySelector('audio')!;
      const before = audio.currentTime;
      document.querySelector<HTMLButtonElement>('button[aria-label="Rewind 15 seconds"]')!.click();
      // The move is asked for and nothing comes of it.
      const stuck = (name: string, value: unknown) => Object.defineProperty(audio, name, { get: () => value, set: () => {}, configurable: true });
      stuck('currentTime', before);
      stuck('seeking', true);
      for (const type of ['timeupdate', 'seeked']) document.addEventListener(type, event => event.stopImmediatePropagation(), true);
      return before;
    });
    await page.waitForTimeout(17_000); // allow-sleep: longer than the rewind, which a rule about elapsed time would take for playback
    await page.evaluate(() => {
      const audio = document.querySelector('audio')!;
      const load = audio.load.bind(audio);
      audio.load = () => {
        for (const name of ['currentTime', 'seeking', 'error', 'load']) Reflect.deleteProperty(audio, name);
        load();
      };
      Object.defineProperty(audio, 'seeking', { value: false, configurable: true });
      Object.defineProperty(audio, 'error', { value: { code: MediaError.MEDIA_ERR_NETWORK }, configurable: true });
      audio.dispatchEvent(new Event('error'));
    });
    await expect(mainPlay(page)).toBeVisible();
    await expect.poll(async () => Math.abs((await checkpoint(page, book))[1] - (from - 15))).toBeLessThan(1);
    const heard = await heardFrom(page);
    await mainPlay(page).click();
    await expect.poll(async () => (await heard.jsonValue()).length).toBeGreaterThan(0);
    expect(Math.abs((await heard.jsonValue())[0] - (from - 15))).toBeLessThan(1);
    await mainPause(page).click();
    await expect.poll(async () => Math.abs((await server.progress(book.id))!.positionSeconds - (from - 15))).toBeLessThan(10);
  });
}

const moves: Record<string, { to: (place: number) => number; move: (page: Page) => Promise<void> }> = {
  'the chapter button': { to: () => 0, move: page => page.getByRole('button', { name: 'Restart chapter', exact: true }).first().click() },
  'the chapter list': { to: () => 0, move: async page => {
    await page.getByRole('button', { name: 'Chapters', exact: true }).first().click();
    await page.getByRole('dialog').getByRole('button', { name: /01 Track/ }).click();
  } },
  'the scrubber': { to: () => 120, move: async page => {
    const slider = page.getByRole('slider', { name: 'Playback position in 01 Track' });
    await slider.fill('120');
    await slider.press('Tab');
  } },
  'a skip': { to: place => place + 30, move: page => page.getByRole('button', { name: 'Forward 30 seconds', exact: true }).first().click() },
  'the lock screen': { to: () => 100, move: page => page.evaluate(() =>
    (window as Window & { lockScreen?: Map<string, (details: object) => void> }).lockScreen!.get('seekto')!({ action: 'seekto', seekTime: 100 })) }
};
for (const [route, { to, move }] of Object.entries(moves)) {
  test(`a move by ${route} while a failed file loads again is where it plays`, async ({ page, server }) => {
    await page.addInitScript(() => {
      const lockScreen = new Map<string, unknown>();
      Object.assign(window, { lockScreen });
      const set = navigator.mediaSession.setActionHandler.bind(navigator.mediaSession);
      navigator.mediaSession.setActionHandler = (action, handler) => { lockScreen.set(action, handler); set(action, handler); };
    });
    const { book, link, place } = await failMidFile(page, server);
    link.state = 'held';
    const asked = page.waitForRequest(request => request.resourceType() === 'media');
    await mainPlay(page).click();
    await asked;
    expect(await page.locator('audio').evaluate((audio: HTMLAudioElement) => [audio.error, audio.readyState])).toEqual([null, 0]);
    await move(page);
    await expect.poll(async () => Math.abs((await checkpoint(page, book))[1] - to(place))).toBeLessThan(1);
    link.state = 'up';
    const heard = await heardFrom(page);
    link.release();
    // The Play that asked for the file is still in force, so it starts by itself.
    await expect.poll(() => position(page)).toBeGreaterThan(to(place) + 1);
    expect(Math.abs((await heard.jsonValue())[0] - to(place))).toBeLessThan(2);
    await expect.poll(async () => Math.abs((await checkpoint(page, book))[1] - await position(page))).toBeLessThan(4);
  });
}

/** Plays First Book with the timer set to stop at the end of its first chapter, which ends with its file. */
async function playToChapterEnd(page: Page) {
  const failed = await failures(page);
  const starts = await page.evaluateHandle(() => {
    const seen: string[] = [];
    document.addEventListener('play', event => seen.push((event.target as HTMLAudioElement).currentSrc), true);
    return seen;
  });
  await play(page);
  await page.getByRole('button', { name: 'Sleep timer', exact: true }).click();
  await page.getByRole('button', { name: 'End of chapter', exact: true }).click();
  await expect(page.getByRole('button', { name: 'End of chapter', exact: true })).toBeVisible();
  const startsOf = async (track: Book['tracks'][number]) => (await starts.jsonValue()).filter(source => source.includes(track.id)).length;
  return { failed, startsOf };
}

const timerOff = (page: Page) => expect(page.getByRole('button', { name: 'Sleep timer', exact: true })).toBeVisible();
const savedPlace = async (server: AppServer, book: Book) => {
  const saved = await server.progress(book.id);
  return [saved?.trackId, saved?.positionSeconds];
};

/** Lets only the first `seconds` of a file through, and refuses the rest once told to, until the link is up. */
async function cutFile(page: Page, server: AppServer, book: Book, index: number, seconds: number) {
  let refuse!: () => void;
  const refused = new Promise<void>(resolve => { refuse = resolve; });
  const link = { up: false, refuse };
  const limit = 44 + seconds * 16_000;
  await page.route(`**/tracks/${book.tracks[index].id}/stream*`, async route => {
    if (link.up || route.request().resourceType() !== 'media') return route.continue();
    const start = Number(/bytes=(\d+)-/.exec(await route.request().headerValue('range') ?? '')?.[1] ?? 0);
    if (start >= limit) {
      await refused;
      return route.fulfill({ status: 503 });
    }
    const file = await readFile(join(server.directory, 'library', 'First Book', `0${index + 1} Track.wav`));
    return route.fulfill({
      status: 206, body: file.subarray(start, limit),
      headers: { 'Content-Type': 'audio/wav', 'Accept-Ranges': 'bytes', 'Content-Range': `bytes ${start}-${limit - 1}/${file.length}` }
    });
  });
  return link;
}

test('the end-of-chapter timer holds when the server is away as the chapter and its file end', async ({ page, server }) => {
  const book = await setup(page, server);
  const [first, second] = book.tracks;
  const { failed, startsOf } = await playToChapterEnd(page);
  await mainPause(page).click();
  await waitNearFileEnd(audioOf(page, first));
  await server.stop();
  await mainPlay(page).click();
  await expect.poll(async () => (await failed.jsonValue()).count, { timeout: 15_000 }).toBe(1);
  await timerOff(page);
  await expect.poll(() => checkpoint(page, book)).toEqual([second.id, 0]);
  await server.start();
  await page.waitForTimeout(2000); // allow-sleep: proves the next file, now within reach, is not started
  expect(await startsOf(second)).toBe(0);
  expect(await checkpoint(page, book)).toEqual([second.id, 0]);
  const heard = await heardFrom(page);
  await mainPlay(page).click();
  await expect.poll(() => position(page)).toBeGreaterThan(1);
  expect((await heard.jsonValue())[0]).toBeLessThan(0.5);
  await mainPause(page).click();
  await expect.poll(async () => (await savedPlace(server, book))[0]).toBe(second.id);
});

test('the end-of-chapter timer still stops a chapter whose file failed just before its end', async ({ page, server }) => {
  const book = await setup(page, server);
  const [first, second] = book.tracks;
  const link = await cutFile(page, server, book, 0, 178);
  const { failed, startsOf } = await playToChapterEnd(page);
  const slider = page.getByRole('slider', { name: 'Playback position in 01 Track' });
  await slider.fill('172');
  await slider.press('Tab');
  await expect.poll(() => position(page)).toBeGreaterThan(173);
  link.refuse();
  await expect.poll(async () => (await failed.jsonValue()).count, { timeout: 20_000 }).toBe(1);
  await expect(mainPlay(page)).toBeVisible();
  const [trackId, place] = await checkpoint(page, book);
  expect(trackId).toBe(first.id);
  expect(place).toBeGreaterThan(172);
  link.up = true;
  const heard = await heardFrom(page);
  await mainPlay(page).click();
  await expect(page.getByRole('button', { name: 'Sleep timer', exact: true })).toBeVisible({ timeout: 20_000 });
  expect(Math.abs((await heard.jsonValue())[0] - place)).toBeLessThan(1);
  await expect(mainPlay(page)).toBeVisible();
  // It stops at the very end of the first file or at the start of the second, which sound the same.
  expect(await startsOf(second)).toBe(0);
  await mainPlay(page).click();
  await expect.poll(() => audioOf(page, second).evaluate((audio: HTMLAudioElement) => audio.currentTime)).toBeGreaterThan(1);
  expect(await startsOf(second)).toBe(1);
  expect((await heard.jsonValue()).slice(-1)[0]).toBeLessThan(0.5);
});

test('Play after the end-of-chapter timer comes back to a file that then fails near its start', async ({ page, server }) => {
  const book = await setup(page, server);
  const [first, second] = book.tracks;
  const link = await cutFile(page, server, book, 1, 20);
  const { failed, startsOf } = await playToChapterEnd(page);
  await audioOf(page, first).evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration - 3; });
  await expect(audioOf(page, second)).toHaveCount(1, { timeout: 15_000 });
  await timerOff(page);
  await expect.poll(() => savedPlace(server, book)).toEqual([second.id, 0]);
  expect(await startsOf(second)).toBe(0);
  await mainPlay(page).click();
  await expect.poll(() => position(page)).toBeGreaterThan(1);
  link.refuse();
  await expect.poll(async () => (await failed.jsonValue()).count, { timeout: 20_000 }).toBe(1);
  await expect(mainPlay(page)).toBeVisible();
  const [trackId, place] = await checkpoint(page, book);
  expect(trackId).toBe(second.id);
  expect(place).toBeGreaterThan(1);
  link.up = true;
  const heard = await heardFrom(page);
  await mainPlay(page).click();
  await expect.poll(() => position(page)).toBeGreaterThan(place + 1);
  expect(Math.abs((await heard.jsonValue())[0] - place)).toBeLessThan(1);
});

test('six listeners can play and save independent positions', async ({ page, browser, server }) => {
  const book = await setup(page, server);
  await play(page);
  await seekAndPause(page);
  await page.getByRole('button', { name: 'Play', exact: true }).first().click();
  const usernames = [1, 2, 3, 4, 5].map(index => `reader-${index}`);
  for (const username of usernames) {
    await server.json('/api/users', 'POST', { username, password: 'fixture-password-456', isAdmin: false });
  }
  const contexts: BrowserContext[] = [];
  try {
    // The readers sign in and start listening at the same time.
    const readers = await Promise.all(usernames.map(async username => {
      const context = await browser.newContext();
      contexts.push(context);
      const listener = await context.newPage();
      await listener.goto(server.url);
      await listener.getByRole('button', { name: 'Connect', exact: true }).click();
      await listener.getByLabel('Username', { exact: true }).fill(username);
      await listener.getByLabel('Password', { exact: true }).fill('fixture-password-456');
      const response = listener.waitForResponse(r => r.url().endsWith('/api/auth/login') && r.request().method() === 'POST');
      await listener.getByRole('button', { name: 'Sign in', exact: true }).click();
      const token = (await (await response).json()).token as string;
      await play(listener);
      return { page: listener, token };
    }));
    const listeners = [{ page, token: server.token }, ...readers];
    const before = await Promise.all(listeners.map(listener => position(listener.page)));
    // All six real media elements must advance together; no throughput target.
    await expect.poll(async () => (await Promise.all(listeners.map(listener => position(listener.page))))
      .every((value, index) => value > before[index] + 1)).toBe(true);
    for (const listener of listeners) {
      await listener.page.getByRole('button', { name: 'Pause', exact: true }).first().click();
      const saved = await position(listener.page);
      await expect.poll(async () => {
        const progress = await server.json<{ positionSeconds: number }>(
          `/api/books/${book.id}/progress`, 'GET', undefined, listener.token);
        return Math.abs(progress.positionSeconds - saved);
      }).toBeLessThan(1);
    }
    // The owner's explicit seek must not become the new readers' starting point.
    expect(before[0]).toBeGreaterThan(before[1] + 20);
  } finally {
    await Promise.all(contexts.map(context => context.close()));
  }
});
