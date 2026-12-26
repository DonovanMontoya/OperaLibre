import { createReadStream } from 'node:fs';
import { mkdir, mkdtemp, readFile, rename, rm, stat, symlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { once } from 'node:events';
import { execFileSync } from 'node:child_process';
import { get, type IncomingMessage } from 'node:http';
import type { Page } from '@playwright/test';
import { test, expect, type AppServer } from './server';

// Compare every byte, including the tail, without retaining another complete track.
async function expectAudio(source: AsyncIterable<Buffer | string>, expected: Buffer) {
  let offset = 0;
  for await (const chunk of source) {
    if (typeof chunk === 'string' || !chunk.equals(expected.subarray(offset, offset + chunk.length))) {
      throw new Error(`Audio differs in chunk starting at byte ${offset}`);
    }
    offset += chunk.length;
  }
  expect(offset).toBe(expected.length);
}

async function openOwnerAdministration(page: Page, server: AppServer) {
  await page.goto(server.url);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await page.getByLabel('Username', { exact: true }).fill('owner');
  await page.getByLabel('Password', { exact: true }).fill('fixture-password-123');
  await page.getByLabel('Confirm password', { exact: true }).fill('fixture-password-123');
  const setup = page.waitForResponse(response => response.url().endsWith('/api/auth/setup') && response.request().method() === 'POST');
  await page.getByRole('button', { name: 'Create owner', exact: true }).click();
  server.token = (await (await setup).json()).token;
  await page.getByRole('button', { name: 'Account menu', exact: true }).click();
  await page.getByRole('menuitem', { name: /^Administration/ }).click();
}

test('the owner moves the library from Administration and resumes from the new folder', async ({ page, server }, testInfo) => {
  await openOwnerAdministration(page, server);
  const [book] = await server.books();
  const track = book.tracks[0];
  await server.json(`/api/books/${book.id}/progress`, 'PUT', { trackId: track.id, positionSeconds: 42, bookPositionSeconds: 42 });
  const folder = page.getByLabel('New folder on the server');
  const conflict = join(server.directory, 'Occupied folder');
  await mkdir(conflict);
  await writeFile(join(conflict, 'keep.txt'), 'existing content');
  await folder.fill(conflict);
  await page.getByRole('button', { name: 'Move library', exact: true }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'Unexpected entry' })).toBeVisible();
  await expect(folder).toHaveAttribute('aria-invalid', 'true');
  await page.locator('.admin-library-location').screenshot({ path: testInfo.outputPath('validation.png') });
  expect(await readFile(join(conflict, 'keep.txt'), 'utf8')).toBe('existing content');
  await expect(page.getByText('Current server folder', { exact: false })).toContainText(join(server.directory, 'library'));

  // Same-size conflicts can only be found by verifying the bytes after confirmation.
  const partial = join(server.directory, 'Partial copy');
  await mkdir(join(partial, book.title), { recursive: true });
  const existing = join(partial, book.title, '01 Track.wav');
  const different = await readFile(join(server.directory, 'library', book.title, '01 Track.wav'));
  different[different.length - 1] ^= 1;
  await writeFile(existing, different);
  await folder.fill(partial);
  await page.getByRole('button', { name: 'Move library', exact: true }).click();
  await page.getByRole('button', { name: 'Confirm move' }).click();
  await expect(page.getByRole('alert').filter({ hasText: 'Library move failed' })).toContainText('File contents differ');
  expect((await readFile(existing)).equals(different)).toBe(true);
  expect((await server.progress(book.id))?.positionSeconds).toBe(42);

  const destination = join(server.directory, 'New library');
  await folder.fill(destination);
  await expect(folder).toHaveAttribute('aria-invalid', 'false');
  await expect(page.getByText('Cannot use this folder')).toHaveCount(0);
  await page.getByRole('button', { name: 'Move library', exact: true }).click();
  const card = page.locator('.admin-library-location');
  await card.screenshot({ path: testInfo.outputPath('confirmation.png') });
  await page.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(folder).toBeEnabled();
  expect((await server.json<{state: string}>('/api/library/migration')).state).toBe('failed');

  // Keep an HTTP response larger than the socket buffers open until the source is detached.
  const audioPath = join(server.directory, 'library', book.title, '01 Track.wav');
  const audio = await readFile(audioPath);
  const large = Buffer.alloc(audio.length + 48 * 1024 * 1024, 23);
  audio.copy(large);
  large.writeUInt32LE(large.length - 8, 4);
  large.writeUInt32LE(large.length - 44, 40);
  await writeFile(audioPath, large);
  const streamUrl = `${server.url}/api/books/${book.id}/tracks/${track.id}/stream`;
  const headers = { Authorization: `Bearer ${server.token}` };
  const openStream = () => new Promise<IncomingMessage>((resolve, reject) => {
    get(streamUrl, { headers }, resolve).on('error', reject);
  });
  const pending = await openStream();
  expect(pending.statusCode).toBe(200);
  if (!pending.readableLength) await once(pending, 'readable');
  await page.getByRole('button', { name: 'Move library', exact: true }).click();
  // Hold the first status poll until the accepted POST's progress state is visible.
  // A fast disk can otherwise finish between consecutive browser frames.
  let resume!: () => void;
  const observed = new Promise<void>(resolve => { resume = resolve; });
  await page.route('**/api/library/migration', async route => {
    if (route.request().method() === 'GET') await observed;
    await route.continue();
  });
  await page.getByRole('button', { name: 'Confirm move' }).click();
  try {
    await expect(page.getByRole('progressbar', { name: 'Library move progress' })).toBeVisible();
  } finally { resume(); }
  const range = await page.request.get(streamUrl, { headers: { ...headers, Range: 'bytes=0-43' } });
  expect(range.status()).toBe(206);
  expect((await range.body()).equals(large.subarray(0, 44))).toBe(true);
  await expect(page.getByText('Library moved.', { exact: false })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText('Current server folder', { exact: false })).toContainText(destination);
  // Windows locks the parent directory while the response holds the file open.
  // Detach the track itself there so neither request can reopen the original path.
  if (process.platform === 'win32') await rename(audioPath, join(server.directory, 'original.wav'));
  else await rename(join(server.directory, 'library'), join(server.directory, 'original'));
  await expectAudio(pending, large);
  await card.screenshot({ path: testInfo.outputPath('complete.png') });
  expect((await server.progress(book.id))?.positionSeconds).toBe(42);
  const stream = await openStream();
  expect(stream.statusCode).toBe(200);
  await expectAudio(stream, large);
  await expectAudio(createReadStream(join(destination, book.title, '01 Track.wav')), large);
});

test('a conflicting confirmation follows the move already in progress', async ({ page, server }) => {
  await openOwnerAdministration(page, server);
  const original = join(server.directory, 'library');
  const other = join(server.directory, 'Other destination');
  await page.getByLabel('New folder on the server').fill(join(server.directory, 'My destination'));
  await page.getByRole('button', { name: 'Move library', exact: true }).click();
  let submitted = 0;
  let complete = false;
  await page.route('**/api/library/migration', route => {
    if (route.request().method() === 'POST') {
      submitted++;
      return route.fulfill({ status: 409, json: { error: 'A library move is in progress.' } });
    }
    return route.fulfill({ json: complete
      ? { state: 'complete', libraryRoot: other, destination: other }
      : { state: 'moving', libraryRoot: original, destination: other, completedBytes: 20, totalBytes: 100 } });
  });
  await page.getByRole('button', { name: 'Confirm move' }).click();
  await expect(page.getByRole('progressbar')).toHaveAttribute('value', '20');
  await expect(page.getByText('Moving the library to', { exact: false })).toContainText(other);
  complete = true;
  await expect(page.getByText('Library moved.', { exact: false })).toBeVisible();
  await expect(page.getByText('Current server folder', { exact: false })).toContainText(other);
  expect(submitted).toBe(1);
});

test('a verified move preserves native packet ranges and an uploaded cover from a linked library', async ({ server, request }) => {
  test.skip(process.platform === 'win32', 'Native packet streaming currently uses Unix file identity.');
  await server.stop();
  const library = join(server.directory, 'library');
  const original = join(server.directory, 'original');
  await rename(library, original);
  await symlink(original, library);
  const title = 'Packet Book';
  await mkdir(join(original, title));
  execFileSync('ffmpeg', ['-loglevel', 'error', '-f', 'lavfi', '-i', 'sine=frequency=440:duration=1',
    '-c:a', 'aac', '-movflags', '+faststart', join(original, title, 'track.m4a')]);
  await server.start();
  server.token = (await server.json<{token: string}>('/api/auth/setup', 'POST', {
    username: 'owner', password: 'fixture-password-123'
  })).token;
  const book = (await server.books()).find(b => b.tracks.some(t => t.fileName === 'track.m4a'))!;
  const track = book.tracks[0];
  const url = server.url + '/api/books/' + book.id;
  const headers = { Authorization: `Bearer ${server.token}` };
  const cover = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAIAAAA2iEnWAAAAEElEQVR4nGPYYsMFRAwoFABBlwXdHiVjTAAAAABJRU5ErkJggg==', 'base64');
  expect((await request.post(url + '/cover', { headers, multipart: {
    file: { name: 'cover.png', mimeType: 'image/png', buffer: cover }
  } })).ok()).toBe(true);
  const coverBefore = await (await request.get(url + '/cover', { headers })).body();
  const packet = url + '/tracks/' + track.id + '/packet-stream';
  const initial = await request.get(packet + '?op=bootstrap', { headers });
  expect(initial.ok()).toBe(true);
  const { revision, data } = await initial.json();
  const range = packet + '?op=range&offset=3&count=20&revision=' + revision;

  // On Linux exercise the real cross-device path when a writable tmpfs is available.
  const shm = process.platform === 'linux' ? await stat('/dev/shm').catch(() => null) : null;
  const volume = shm && shm.dev !== (await stat(original)).dev ? '/dev/shm' : server.directory;
  const dest = await mkdtemp(join(volume, 'operalibre-migration-'));
  try {
    await expect(server.json('/api/library/migration', 'POST', { destination: dest })).rejects.toThrow('400');
    await server.json('/api/library/migration', 'POST', { destination: dest, confirmed: true });
    await expect.poll(async () => (await server.json<{state: string}>('/api/library/migration')).state).toBe('complete');
    await rename(original, join(server.directory, 'detached'));
    const response = await request.get(range, { headers });
    expect(response.status()).toBe(200);
    expect(await response.body()).toEqual(Buffer.from(data, 'base64').subarray(3, 23));
    const coverAfter = await request.get(url + '/cover', { headers });
    expect(coverAfter.status()).toBe(200);
    expect(await coverAfter.body()).toEqual(coverBefore);
    const path = join(dest, title, 'track.m4a');
    const changed = await readFile(path);
    changed[changed.length - 1] ^= 1;
    await writeFile(path, changed);
    expect((await request.get(range, { headers })).status()).toBe(409);
    await server.restartAfterCrash();
    expect((await server.json<{libraryRoot: string}>('/api/library/migration')).libraryRoot).toBe(dest);
    expect((await server.books()).map(b => b.id)).toContain(book.id);
  } finally {
    await server.stop();
    await rm(dest, { recursive: true, force: true });
  }
});
