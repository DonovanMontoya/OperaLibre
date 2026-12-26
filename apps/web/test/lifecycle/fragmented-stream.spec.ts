import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import { mkdir, rename } from 'node:fs/promises';
import { join } from 'node:path';
import { test, expect, type AppServer } from './server';

const PART_SECONDS = 2400;

/** A forty-minute AAC part followed by a short WAV one. */
async function openLongBook(page: Page, server: AppServer, resumeAt: number) {
  await server.stop();
  const library = join(server.directory, 'library');
  const folder = join(library, 'Long Book');
  await mkdir(folder);
  const minute = join(server.directory, 'minute.m4a');
  execFileSync('ffmpeg', ['-loglevel', 'error', '-f', 'lavfi', '-i', 'sine=frequency=330:sample_rate=22050:duration=60',
    '-c:a', 'aac', '-b:a', '32k', minute]);
  execFileSync('ffmpeg', ['-loglevel', 'error', '-stream_loop', String(PART_SECONDS / 60 - 1), '-i', minute,
    '-c', 'copy', '-movflags', '+faststart', join(folder, '01 Part.m4b')]);
  await rename(join(library, 'Second Book', '01 Track.wav'), join(folder, '02 Part.wav'));
  await server.start();
  server.token = (await server.json<{ token: string }>('/api/auth/setup', 'POST', {
    username: 'owner', password: 'fixture-password-123'
  })).token;
  const book = (await server.books()).find(entry => entry.title === 'Long Book')!;
  expect(book.tracks.map(track => track.fileName)).toEqual(['01 Part.m4b', '02 Part.wav']);
  await server.json(`/api/books/${book.id}/progress`, 'PUT', {
    trackId: book.tracks[0].id, positionSeconds: resumeAt, bookPositionSeconds: resumeAt,
    durationSeconds: PART_SECONDS, intentionalSeek: true
  });
  await page.goto(server.url);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await page.getByLabel('Username', { exact: true }).fill('owner');
  await page.getByLabel('Password', { exact: true }).fill('fixture-password-123');
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await page.locator('.book-row').filter({ hasText: 'Long Book' }).click();
  return book;
}

const start = (page: Page) => page.getByRole('button', { name: 'Play Long Book', exact: true }).first().click();
const position = (page: Page) => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.currentTime);
const source = (page: Page) => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.currentSrc);
const playing = (page: Page) => page.locator('audio').evaluate((audio: HTMLAudioElement) => !audio.paused);
const isFragmented = (url: string) => new URL(url).searchParams.get('fragmented') === '1';

/** Every position the page saves, on the server or in its own checkpoint. */
function savedPositions(page: Page) {
  const saved: number[] = [];
  page.on('request', request => {
    if (request.method() === 'PUT' && new URL(request.url()).pathname.endsWith('/progress')) {
      saved.push(request.postDataJSON().bookPositionSeconds);
    }
  });
  return saved;
}

test('a long M4B resumes, seeks and hands over to the next file from its fragmented stream', async ({ page, server }) => {
  const streams: string[] = [];
  page.on('request', request => { if (request.url().includes('/stream')) streams.push(request.url()); });
  const book = await openLongBook(page, server, 1500);
  await start(page);
  await expect.poll(() => position(page)).toBeGreaterThan(1500.5);
  expect(await position(page)).toBeLessThan(1510);
  expect(await page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.duration)).toBeCloseTo(PART_SECONDS, 0);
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
    const saved = savedPositions(page);
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(1501);
    expect(await position(page)).toBeLessThan(1510);
    expect(failed).toBeGreaterThan(0);
    expect(isFragmented(await source(page))).toBe(false);
    expect(await playing(page)).toBe(true);
    await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
    await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeGreaterThan(1500);
    expect(Math.min(...saved)).toBeGreaterThanOrEqual(1500);
  });
}

for (const state of ['playing', 'paused'] as const) {
  test(`a fragmented stream that breaks at a seek while ${state} continues from the stored file`, async ({ page, server }) => {
    const book = await openLongBook(page, server, 600);
    const saved = savedPositions(page);
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(601);
    expect(isFragmented(await source(page))).toBe(true);
    if (state === 'paused') {
      await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
      await expect.poll(() => playing(page)).toBe(false);
    }
    let damaged = 0;
    await page.route(/[?&]fragmented=1/, async route => {
      damaged += 1;
      const reply = await route.fetch();
      await route.fulfill({ response: reply, body: Buffer.alloc((await reply.body()).length, 0xa5) });
    });
    // Far past anything the browser has buffered, so it has to ask again.
    const seek = page.getByRole('slider', { name: /^Playback position/ }).first();
    await seek.fill('2000');
    await seek.press('Tab');
    const soughtAt = saved.length;
    if (state === 'paused') {
      await expect.poll(() => damaged).toBeGreaterThan(0);
      await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.seeking)).toBe(false);
      expect(await playing(page)).toBe(false);
      await start(page);
    }
    await expect.poll(async () => isFragmented(await source(page)), { timeout: 20_000 }).toBe(false);
    expect(await source(page)).toContain(book.tracks[0].id);
    await expect.poll(() => position(page)).toBeGreaterThan(2001);
    expect(await position(page)).toBeLessThan(2015);
    expect(damaged).toBeGreaterThan(0);
    expect(await playing(page)).toBe(true);
    await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
    await expect.poll(async () => (await server.progress(book.id))?.positionSeconds).toBeGreaterThan(2000);
    expect(Math.min(...saved)).toBeGreaterThanOrEqual(600);
    // Neither the old place nor the end of the part, which nobody heard.
    expect(Math.min(2000, ...saved.slice(soughtAt))).toBe(2000);
    expect(Math.max(...saved)).toBeLessThan(2030);
  });
}

for (const state of ['playing', 'paused'] as const) {
  test(`seeking a ${state} track to its very end is the end, not a broken stream`, async ({ page, server }) => {
    const book = await openLongBook(page, server, 600);
    const plain: string[] = [];
    page.on('request', request => {
      const url = request.url();
      if (url.includes(`${book.tracks[0].id}/stream`) && !isFragmented(url)) plain.push(url);
    });
    await start(page);
    await expect.poll(() => position(page)).toBeGreaterThan(601);
    if (state === 'paused') {
      await page.getByRole('button', { name: 'Pause', exact: true }).first().click();
      await expect.poll(() => playing(page)).toBe(false);
    }
    await page.locator('audio').evaluate((audio: HTMLAudioElement) => { audio.currentTime = audio.duration; });
    if (state === 'paused') {
      await expect.poll(() => position(page)).toBeCloseTo(PART_SECONDS, 0);
      await expect.poll(() => page.locator('audio').evaluate((audio: HTMLAudioElement) => audio.seeking)).toBe(false);
      expect(await playing(page)).toBe(false);
      await start(page);
    }
    await expect.poll(() => source(page), { timeout: 15_000 }).toContain(book.tracks[1].id);
    expect(plain).toEqual([]);
  });
}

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
