import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { mkdir, rename } from 'node:fs/promises';
import { join } from 'node:path';
import { test, expect, type AppServer } from './server';

/** ffmpeg versions join the repeated minute differently; specs read the exact length from the book. */
const PART_MINUTES = 121;

/** A two-hour AAC part followed by a short WAV one, never opened unless it resumes somewhere. */
async function openLongBook(page: Page, server: AppServer, resumeAt: number | null, { volumeGain = 1, quickStart = true } = {}) {
  await recordPlaces(page);
  await server.stop();
  const library = join(server.directory, 'library');
  const folder = join(library, 'Long Book');
  await mkdir(folder);
  const minute = join(server.directory, 'minute.m4a');
  execFileSync('ffmpeg', ['-loglevel', 'error', '-f', 'lavfi', '-i', 'sine=frequency=330:sample_rate=22050:duration=60',
    '-c:a', 'aac', '-b:a', '32k', minute]);
  execFileSync('ffmpeg', ['-loglevel', 'error', '-stream_loop', String(PART_MINUTES - 1), '-i', minute,
    '-c', 'copy', '-movflags', '+faststart', join(folder, '01 Part.m4b')]);
  await rename(join(library, 'Second Book', '01 Track.wav'), join(folder, '02 Part.wav'));
  await server.start();
  server.token = (await server.json<{ token: string }>('/api/auth/setup', 'POST', {
    username: 'owner', password: 'fixture-password-123'
  })).token;
  const book = (await server.books()).find(entry => entry.title === 'Long Book')!;
  expect(book.tracks.map(track => track.fileName)).toEqual(['01 Part.m4b', '02 Part.wav']);
  if (resumeAt !== null) {
    await server.json(`/api/books/${book.id}/progress`, 'PUT', {
      trackId: book.tracks[0].id, positionSeconds: resumeAt, bookPositionSeconds: resumeAt,
      durationSeconds: partSeconds(book), intentionalSeek: true
    });
  }
  if (volumeGain !== 1) await server.json(`/api/books/${book.id}/volume`, 'PUT', { volumeGain });
  if (quickStart) await switchQuickStart(server, true);
  await page.goto(server.url);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await page.getByLabel('Username', { exact: true }).fill('owner');
  await page.getByLabel('Password', { exact: true }).fill('fixture-password-123');
  // Signing in is followed by the read that carries the owner's switch.
  const switches = page.waitForResponse(/\/api\/auth\/status/);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await switches;
  await page.locator('.book-row').filter({ hasText: 'Long Book' }).click();
  return book;
}

const switchQuickStart = (server: AppServer, enabled: boolean) =>
  server.json('/api/experimental-features/quick-start/enabled', 'PUT', { enabled });
const partSeconds = (book: { tracks: Array<{ durationSeconds?: number | null }> }) => book.tracks[0].durationSeconds!;
const start = (page: Page) => page.getByRole('button', { name: /^Play( Long Book)?$/ }).first().click();
/** The player's own element; one being prepared for the next book comes after it. */
const player = (page: Page) => page.locator('audio').first();
const position = (page: Page) => player(page).evaluate((audio: HTMLAudioElement) => audio.currentTime);
const source = (page: Page) => player(page).evaluate((audio: HTMLAudioElement) => audio.currentSrc);
const playing = (page: Page) => player(page).evaluate((audio: HTMLAudioElement) => !audio.paused);
const isFragmented = (url: string) => new URL(url).searchParams.get('fragmented') === '1';

/** Every position the page draws or saves: on the server, in localStorage and in IndexedDB. */
async function recordPlaces(page: Page) {
  await page.addInitScript(() => {
    const places: Array<[string, number]> = [];
    const collect = (where: string, value: unknown) => {
      if (typeof value !== 'object' || value === null) return;
      for (const [key, inner] of Object.entries(value)) {
        if (key === 'bookPositionSeconds' && typeof inner === 'number') places.push([where, inner]);
        else collect(where, inner);
      }
    };
    const json = (where: string, text: unknown) => {
      if (typeof text !== 'string') return;
      try { collect(where, JSON.parse(text)); } catch { /* not a checkpoint */ }
    };
    const setItem = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key, value) { json('localStorage', value); setItem.call(this, key, value); };
    const put = IDBObjectStore.prototype.put;
    IDBObjectStore.prototype.put = function (...args) { collect('IndexedDB', args[0]); return put.apply(this, args); };
    const send = window.fetch;
    window.fetch = (input, init) => { if (init?.method === 'PUT') json('server', init.body); return send(input, init); };
    const draw = () => {
      const slider = document.querySelector<HTMLInputElement>('input[aria-label^="Playback position"]');
      if (slider) places.push(['screen', Number(slider.value)]);
      requestAnimationFrame(draw);
    };
    requestAnimationFrame(draw);
    Object.assign(window, { listeningPlaces: places });
  });
}
const places = (page: Page) => page.evaluate(() => Reflect.get(window, 'listeningPlaces') as Array<[string, number]>);
const forgetPlaces = (page: Page) => page.evaluate(() => { Reflect.get(window, 'listeningPlaces').length = 0; });

/** Nothing drawn or saved since the last forgetPlaces lies outside the range, and each store saw something. */
async function expectPlacesWithin(page: Page, low: number, high: number) {
  const seen = await places(page);
  expect(seen.filter(([, place]) => place < low || place > high)).toEqual([]);
  for (const where of ['server', 'localStorage', 'IndexedDB', 'screen']) {
    expect(seen.some(([name]) => name === where), `${where} was watched`).toBe(true);
  }
}
const pause = async (page: Page) => {
  await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
  await expect.poll(() => playing(page)).toBe(false);
};
async function seekTo(page: Page, seconds: number) {
  const seek = page.getByRole('slider', { name: /^Playback position/ }).first();
  await seek.fill(String(Math.floor(seconds)));
  await seek.press('Tab');
}
/** Keep the handler the page registers for a media key or lock screen, so a spec can press it. */
async function watchMediaKey(page: Page) {
  await page.addInitScript(() => {
    const register = navigator.mediaSession.setActionHandler.bind(navigator.mediaSession);
    navigator.mediaSession.setActionHandler = (action, handler) => {
      if (action === 'play') Object.assign(window, { mediaKeyPlay: handler });
      register(action, handler);
    };
  });
}
const pressMediaKey = (page: Page) => page.evaluate(() => Reflect.get(window, 'mediaKeyPlay')({ action: 'play' }));
/** Replace the audio past the file's index and first fragments with bytes nothing can decode. */
async function damageStream(page: Page) {
  const intact = 100_000;
  await page.route(/[?&]fragmented=1/, async route => {
    const reply = await route.fetch();
    const body = await reply.body();
    const from = Number(/bytes (\d+)-/.exec(reply.headers()['content-range'] ?? '')?.[1] ?? 0);
    body.fill(0xa5, Math.min(body.length, Math.max(0, intact - from)));
    await route.fulfill({ response: reply, body });
  });
}

test('a long M4B resumes, seeks and hands over to the next file from its fragmented stream', async ({ page, server }) => {
  const streams: string[] = [];
  page.on('request', request => { if (request.url().includes('/stream')) streams.push(request.url()); });
  const book = await openLongBook(page, server, 1500);
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(1500.5);
  expect(await position(page)).toBeLessThan(1510);
  expect(await page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.duration)).toBeCloseTo(partSeconds(book), 0);
  await page.getByRole('button', { name: 'Forward 30 seconds', exact: true }).first().click();
  await expect.poll(() => position(page)).toBeGreaterThan(1530.5);
  expect(await position(page)).toBeLessThan(1550);
  const first = streams.filter(url => url.includes(book.tracks[0].id));
  expect(first.length).toBeGreaterThan(0);
  expect(first.every(isFragmented)).toBe(true);

  await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration - 2; });
  await expect.poll(() => source(page), { timeout: 15_000 }).toContain(book.tracks[1].id);
  await expect.poll(() => position(page)).toBeGreaterThan(0.5);
  expect(isFragmented(await source(page))).toBe(false);
  await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
  await expect.poll(async () => (await server.progress(book.id))?.trackId).toBe(book.tracks[1].id);
});

for (const failure of ['refused', 'damaged from the start'] as const) {
  test(`a fragmented stream ${failure} resumes the same place from the stored file`, async ({ page, server }) => {
    let failed = 0;
    await page.route(/[?&]fragmented=1/, route => {
      failed += 1;
      return failure === 'refused' ? route.fulfill({ status: 500, body: '' })
        : route.fulfill({ status: 200, contentType: 'audio/mp4', body: 'not audio' });
    });
    const book = await openLongBook(page, server, 1500);
    await forgetPlaces(page);
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(1501);
    expect(await position(page)).toBeLessThan(1510);
    expect(failed).toBeGreaterThan(0);
    expect(isFragmented(await source(page))).toBe(false);
    expect(await playing(page)).toBe(true);
    await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
    await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeGreaterThan(1500);
    const saved = (await places(page)).filter(([where]) => where !== 'screen').map(([, place]) => place);
    expect(Math.min(...saved)).toBeGreaterThanOrEqual(1500);
  });
}

for (const state of ['playing', 'paused'] as const) {
  // The second place is close enough to the end for a false end to look honest.
  for (const where of ['mid-book', 'near its end'] as const) {
    test(`a fragmented stream that breaks at a seek ${where} while ${state} continues from the stored file`, async ({ page, server }) => {
      // Chromium reads on through the damage before it gives up, which a busy machine draws out.
      test.setTimeout(120_000);
      const book = await openLongBook(page, server, 600);
      const target = where === 'mid-book' ? 2000 : Math.floor(partSeconds(book)) - 20;
      await start(page);
      await expect.poll(() => position(page)).toBeGreaterThan(601);
      expect(isFragmented(await source(page))).toBe(true);
      if (state === 'paused') await pause(page);
      await expectPlacesWithin(page, 0, partSeconds(book) + 10);
      await damageStream(page);
      await seekTo(page, target);
      await expect.poll(async () => (await places(page)).pop()?.[1]).toBeGreaterThanOrEqual(target);
      await forgetPlaces(page);
      if (state === 'paused') {
        await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.seeking), { timeout: 40_000 }).toBe(false);
        expect(await playing(page)).toBe(false);
        await start(page);
      }
      await expect.poll(async () => isFragmented(await source(page)), { timeout: 40_000 }).toBe(false);
      expect(await source(page)).toContain(book.tracks[0].id);
      await expect.poll(() => position(page)).toBeGreaterThan(target + 1);
      expect(await position(page)).toBeLessThan(target + 15);
      expect(await playing(page)).toBe(true);
      await pause(page);
      await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeGreaterThan(target);
      await expectPlacesWithin(page, target, target + 15);
    });
  }
}

/** Keep the page from running anything, media events included, while the audio plays on. */
const blockPage = (page: Page, seconds: number) => page.evaluate(ms => {
  const until = performance.now() + ms;
  while (performance.now() < until) { /* busy */ }
}, seconds * 1000);

for (const speed of [1, 3]) {
  test(`a track that ends at ${speed}x while the page is busy moves on to the next file`, async ({ page, server }) => {
    const streams = watchStreams(page);
    const book = await openLongBook(page, server, 600);
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(601);
    await player(page).evaluate((audio: HTMLAudioElement, rate) => { audio.playbackRate = rate; }, speed);
    const from = partSeconds(book) - 8 * speed;
    await seekTo(page, from);
    await expect.poll(() => position(page)).toBeGreaterThan(from + 0.3);
    streams.length = 0;
    await blockPage(page, 10);
    await expect.poll(() => source(page)).toContain(book.tracks[1].id);
    expect(streams.filter(url => url.includes(book.tracks[0].id) && !isFragmented(url))).toEqual([]);
  });
}

test('damage near the end is still caught when the page is busy right after the seek', async ({ page, server }) => {
  test.setTimeout(120_000);
  const book = await openLongBook(page, server, 600);
  const target = Math.floor(partSeconds(book)) - 20;
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(601);
  await damageStream(page);
  await blockPage(page, 8);
  await seekTo(page, target);
  await blockPage(page, 10);
  await expect.poll(async () => isFragmented(await source(page)), { timeout: 40_000 }).toBe(false);
  await expect.poll(() => position(page)).toBeGreaterThan(target + 1);
  expect(await source(page)).toContain(book.tracks[0].id);
  expect(await playing(page)).toBe(true);
});

test('a book whose saved place is damaged resumes there from the stored file', async ({ page, server }) => {
  // Finding the damage and starting the stored file takes over 20 seconds on a busy machine.
  test.setTimeout(120_000);
  await damageStream(page);
  const book = await openLongBook(page, server, 1500);
  await forgetPlaces(page);
  await start(page);
  await expect.poll(() => position(page), { timeout: 60_000 }).toBeGreaterThan(1501);
  expect(await position(page)).toBeLessThan(1515);
  expect(isFragmented(await source(page))).toBe(false);
  await pause(page);
  await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeGreaterThan(1500);
  const saved = (await places(page)).filter(([where]) => where !== 'screen').map(([, place]) => place);
  expect(Math.min(...saved)).toBeGreaterThanOrEqual(1500);
  expect(Math.max(...saved)).toBeLessThan(1515);
});

for (const control of ['Play button', 'media key', 'browser itself'] as const) {
  test(`a stream that ended unnoticed keeps its place when the ${control} starts it`, async ({ page, server }) => {
    await watchMediaKey(page);
    const book = await openLongBook(page, server, 600);
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(601);
    await pause(page);
    await seekTo(page, 2000);
    await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBe(2000);
    await forgetPlaces(page);
    // What play() does to an element Chromium holds as ended, which it can
    // reach without an `ended` event and without `ended` reading true.
    await page.locator('audio').evaluate((audio: HTMLAudioElement) => {
      const play = audio.play;
      audio.play = function () {
        audio.play = play;
        audio.currentTime = 0;
        const started = play.call(audio);
        // A hidden page saves at once, before any media event is delivered.
        window.dispatchEvent(new PageTransitionEvent('pagehide'));
        return started;
      };
    });
    if (control === 'Play button') await start(page);
    else if (control === 'media key') await pressMediaKey(page);
    else await page.locator('audio').evaluate((audio: HTMLAudioElement) => { void audio.play().catch(() => {}); });
    await expect.poll(() => position(page)).toBeGreaterThan(2001);
    expect(isFragmented(await source(page))).toBe(false);
    expect(await playing(page)).toBe(true);
    await pause(page);
    await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeGreaterThan(2000);
    await expectPlacesWithin(page, 2000, 2015);
  });
}

test('starting over on purpose still starts over, on the fragmented stream', async ({ page, server }) => {
  const book = await openLongBook(page, server, null);
  const fromTheTop = async () => {
    await expect.poll(() => position(page)).toBeGreaterThan(0.5);
    expect(await position(page)).toBeLessThan(15);
    expect(await playing(page)).toBe(true);
    expect(isFragmented(await source(page))).toBe(true);
  };
  await start(page);
  await fromTheTop();
  await seekTo(page, 900);
  await expect.poll(() => position(page)).toBeGreaterThan(900.5);
  await seekTo(page, 0);
  await fromTheTop();
  await seekTo(page, 900);
  await expect.poll(() => position(page)).toBeGreaterThan(900.5);
  await pause(page);
  await seekTo(page, 0);
  await start(page);
  await fromTheTop();
  await seekTo(page, 900);
  await expect.poll(() => position(page)).toBeGreaterThan(900.5);
  await page.getByRole('button', { name: 'Restart chapter', exact: true }).first().click();
  await fromTheTop();
  await pause(page);
  await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeLessThan(15);
});

test('seeking a playing track to its very end moves on to the next file', async ({ page, server }) => {
  const book = await openLongBook(page, server, 600);
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(601);
  await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration; });
  await expect.poll(() => source(page), { timeout: 15_000 }).toContain(book.tracks[1].id);
});

// The stored file is the reference: whatever it does, the fragmented stream does.
for (const stream of ['stored file', 'fragmented stream'] as const) {
  for (const control of ['Play button', 'media key'] as const) {
    test(`the ${control} at the very end of the ${stream} starts the track over`, async ({ page, server }) => {
      if (stream === 'stored file') await page.route(/[?&]fragmented=1/, route => route.fulfill({ status: 500, body: '' }));
      await watchMediaKey(page);
      const book = await openLongBook(page, server, 600);
      await start(page);
      await expect.poll(() => position(page)).toBeGreaterThan(601);
      expect(isFragmented(await source(page))).toBe(stream === 'fragmented stream');
      await pause(page);
      await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration; });
      await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.seeking)).toBe(false);
      expect(await position(page)).toBeCloseTo(partSeconds(book), 0);
      if (control === 'Play button') await start(page);
      else await pressMediaKey(page);
      await expect.poll(async () => await playing(page) && await position(page) > 0.5).toBe(true);
      expect(await position(page)).toBeLessThan(15);
      expect(await source(page)).toContain(book.tracks[0].id);
      expect(isFragmented(await source(page))).toBe(stream === 'fragmented stream');
      await pause(page);
      // The server keeps an earlier place over a restart nobody confirmed; the end must never be saved.
      expect((await server.progress(book.id))?.positionSeconds).toBeLessThan(700);
    });
  }
}

test('Play starts the track over while a slow move to its very end is still on its way', async ({ page, server }) => {
  const book = await openLongBook(page, server, 600);
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(601);
  await pause(page);
  let arrive = () => {};
  const arrived = new Promise<void>(resolve => { arrive = resolve; });
  await page.route(/[?&]fragmented=1/, async route => { await arrived; await route.continue(); });
  await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration; });
  expect(await page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.seeking)).toBe(true);
  await start(page);
  arrive();
  await expect.poll(async () => await playing(page) && await position(page) > 0.5).toBe(true);
  expect(await position(page)).toBeLessThan(15);
  expect(await source(page)).toContain(book.tracks[0].id);
});

test('a book with raised volume only ever plays the stored file', async ({ page, server }) => {
  const streams: string[] = [];
  page.on('request', request => { if (request.url().includes('/stream')) streams.push(request.url()); });
  const book = await openLongBook(page, server, 600, { volumeGain: 2 });
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(601);
  expect(streams.filter(url => url.includes(book.tracks[0].id)).some(isFragmented)).toBe(false);
});

for (const state of ['playing', 'paused'] as const) {
  test(`raising the volume while ${state} moves to the stored file at the same place`, async ({ page, server }) => {
    const book = await openLongBook(page, server, 600);
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(601);
    expect(isFragmented(await source(page))).toBe(true);
    if (state === 'paused') await pause(page);
    await forgetPlaces(page);
    const before = await position(page);
    await page.getByRole('button', { name: '1×', exact: true }).first().click();
    await page.getByRole('button', { name: 'Plus 6 decibels', exact: true }).click();
    await page.keyboard.press('Escape');
    if (state === 'paused') {
      expect(await playing(page)).toBe(false);
      await start(page);
    }
    await expect.poll(async () => isFragmented(await source(page))).toBe(false);
    await expect.poll(() => position(page)).toBeGreaterThan(before + 1);
    expect(await position(page)).toBeLessThan(before + 15);
    expect(await playing(page)).toBe(true);
    await pause(page);
    await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeGreaterThan(before);
    await expectPlacesWithin(page, before - 1, before + 15);
  });
}

test('a server restart during a pause keeps the place for the next Play', async ({ page, server }) => {
  const book = await openLongBook(page, server, 600);
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(601);
  await pause(page);
  await seekTo(page, 2000);
  await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBe(2000);
  await forgetPlaces(page);
  await server.stop('SIGKILL');
  await server.start();
  await start(page);
  await expect.poll(() => position(page), { timeout: 30_000 }).toBeGreaterThan(2001);
  await pause(page);
  await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeGreaterThan(2000);
  await expectPlacesWithin(page, 2000, 2015);
});

/** Every stream the page asks for, in order. */
function watchStreams(page: Page) {
  const streams: string[] = [];
  page.on('request', request => { if (new URL(request.url()).pathname.endsWith('/stream')) streams.push(request.url()); });
  return streams;
}

test('quick start is off by default, and then nothing ever asks for the fragmented stream', async ({ page, server }) => {
  const streams = watchStreams(page);
  const book = await openLongBook(page, server, 600, { quickStart: false });
  expect(await server.json('/api/experimental-features/quick-start')).toEqual({ enabled: false });
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(601);
  await seekTo(page, 2000);
  await expect.poll(() => position(page)).toBeGreaterThan(2000.5);
  await pause(page);
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(2001);
  await page.getByRole('button', { name: 'Restart chapter', exact: true }).first().click();
  await expect.poll(async () => await position(page) > 0.5 && await position(page) < 15).toBe(true);
  await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration - 1; });
  await expect.poll(() => source(page), { timeout: 15_000 }).toContain(book.tracks[1].id);
  // Another book asked for while this one plays, then this one again after a reload.
  await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
  await page.getByRole('button', { name: /First Book$/ }).and(page.getByRole('button', { name: /^(Play|Begin|Start)/ })).first().click();
  await expect.poll(() => source(page)).not.toContain(book.id);
  await server.json(`/api/books/${book.id}/progress`, 'PUT', {
    trackId: book.tracks[0].id, positionSeconds: 900, bookPositionSeconds: 900,
    durationSeconds: partSeconds(book), intentionalSeek: true
  });
  await page.reload();
  await page.locator('.book-row').filter({ hasText: 'Long Book' }).click();
  await start(page);
  await expect.poll(async () => (await source(page)).includes(book.tracks[0].id) && await position(page) > 900.5).toBe(true);
  expect(streams.filter(url => url.includes(book.tracks[0].id)).length).toBeGreaterThan(3);
  expect(streams.filter(url => url.includes('fragmented'))).toEqual([]);
});

/** Administration, opened over the player as an owner would. */
async function openQuickStart(page: Page) {
  await page.getByRole('button', { name: 'Account menu', exact: true }).first().click();
  await page.getByRole('menuitem', { name: /^Administration/ }).click();
  await page.getByRole('navigation', { name: 'Admin sections' }).getByRole('button', { name: /Experiments/ }).click();
  await page.getByRole('button', { name: /^Quick start for long books/ }).filter({ visible: true }).click();
  return page.getByRole('switch', { name: 'Quick start for long books', exact: true });
}

for (const state of ['playing', 'paused'] as const) {
  test(`turning quick start off while ${state} keeps the place and holds from the next start`, async ({ page, server }) => {
    const streams = watchStreams(page);
    const book = await openLongBook(page, server, 600);
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(601);
    expect(isFragmented(await source(page))).toBe(true);
    if (state === 'paused') await pause(page);
    const before = await position(page);
    await forgetPlaces(page);
    const toggle = await openQuickStart(page);
    await expect(toggle).toBeChecked();
    streams.length = 0;
    await toggle.click();
    await expect(toggle).not.toBeChecked();
    if (state === 'playing') {
      // Not interrupted: the same source plays on.
      const at = await position(page);
      await expect.poll(() => position(page)).toBeGreaterThan(at + 1);
      expect(isFragmented(await source(page))).toBe(true);
      await page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.pause());
    }
    await expect.poll(async () => isFragmented(await source(page))).toBe(false);
    await expect.poll(() => position(page)).toBeGreaterThanOrEqual(before);
    expect(await playing(page)).toBe(false);
    await page.reload();
    await page.locator('.book-row').filter({ hasText: 'Long Book' }).click();
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(before + 0.5);
    expect(await source(page)).toContain(book.tracks[0].id);
    expect(streams.filter(isFragmented)).toEqual([]);
    expect((await places(page)).filter(([where, place]) => where !== 'screen' && place < before - 1)).toEqual([]);
  });
}

test('quick start turned off elsewhere reaches a playing page without moving its place', async ({ page, server }) => {
  const streams = watchStreams(page);
  const book = await openLongBook(page, server, 600);
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(601);
  await switchQuickStart(server, false);
  await forgetPlaces(page);
  await seekTo(page, 2000);
  await expect.poll(async () => isFragmented(await source(page)), { timeout: 40_000 }).toBe(false);
  await expect.poll(() => position(page)).toBeGreaterThan(2001);
  expect(await playing(page)).toBe(true);
  // Another book and back, without a reload.
  streams.length = 0;
  await page.locator('.book-row').filter({ hasText: 'First Book' }).click();
  await page.getByRole('button', { name: /First Book$/ }).and(page.getByRole('button', { name: /^(Play|Begin|Start)/ })).first().click();
  await expect.poll(() => source(page)).not.toContain(book.id);
  await page.locator('.book-row').filter({ hasText: 'Long Book' }).click();
  await start(page);
  await expect.poll(async () => (await source(page)).includes(book.tracks[0].id) && await position(page) > 2001).toBe(true);
  expect(streams.filter(isFragmented)).toEqual([]);
});

test('losing the server mid-book keeps the place for the next visit', async ({ page, server }) => {
  // Chromium retries a lost connection for a while before it gives up.
  test.setTimeout(120_000);
  await openLongBook(page, server, 600);
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(601);
  await server.stop('SIGKILL');
  const seek = page.getByRole('slider', { name: /^Playback position/ }).first();
  await seek.fill('2000');
  await seek.press('Tab');
  // Both the fragmented stream and the stored file behind it are gone.
  await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) =>
    !audio.currentSrc.includes('fragmented=1') && audio.error !== null), { timeout: 40_000 }).toBe(true);
  await expect.poll(async () => Number(await seek.inputValue())).toBeGreaterThanOrEqual(2000);
  await server.start();
  await page.reload();
  await expect.poll(async () => Math.abs(await position(page) - 2000), { timeout: 20_000 }).toBeLessThan(5);
});
