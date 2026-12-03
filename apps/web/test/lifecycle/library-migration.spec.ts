import { mkdir, readFile, rename, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { get, type IncomingMessage } from 'node:http';
import { test, expect } from './server';

test('the owner moves the library from Administration and resumes from the new folder', async ({ page, server }, testInfo) => {
  await page.goto(server.url);
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await page.getByLabel('Username', { exact: true }).fill('owner');
  await page.getByLabel('Password', { exact: true }).fill('fixture-password-123');
  await page.getByLabel('Confirm password', { exact: true }).fill('fixture-password-123');
  const setup = page.waitForResponse(response => response.url().endsWith('/api/auth/setup') && response.request().method() === 'POST');
  await page.getByRole('button', { name: 'Create owner', exact: true }).click();
  server.token = (await (await setup).json()).token;
  const [book] = await server.books();
  const track = book.tracks[0];
  await server.json(`/api/books/${book.id}/progress`, 'PUT', { trackId: track.id, positionSeconds: 42, bookPositionSeconds: 42 });
  await page.getByRole('button', { name: 'Account menu', exact: true }).click();
  await page.getByRole('menuitem', { name: /^Administration/ }).click();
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

  const destination = join(server.directory, 'New library');
  await folder.fill(destination);
  await expect(folder).toHaveAttribute('aria-invalid', 'false');
  await expect(page.getByText('Cannot use this folder')).toHaveCount(0);
  await page.getByRole('button', { name: 'Move library', exact: true }).click();
  const card = page.locator('.admin-library-location');
  await card.screenshot({ path: testInfo.outputPath('confirmation.png') });
  await page.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(folder).toBeEnabled();
  expect((await server.json<{state: string}>('/api/library/migration')).state).toBe('idle');

  // Keep an HTTP response larger than the socket buffers open until the source is detached.
  const audioPath = join(server.directory, 'library', book.title, '01 Track.wav');
  const audio = await readFile(audioPath);
  const large = Buffer.concat([audio, Buffer.alloc(48 * 1024 * 1024, 23)]);
  large.writeUInt32LE(large.length - 8, 4);
  large.writeUInt32LE(large.length - 44, 40);
  await writeFile(audioPath, large);
  const streamUrl = `${server.url}/api/books/${book.id}/tracks/${track.id}/stream`;
  const headers = { Authorization: `Bearer ${server.token}` };
  const pending = await new Promise<IncomingMessage>((resolve, reject) => {
    get(streamUrl, { headers }, response => response.once('readable', () => resolve(response))).on('error', reject);
  });
  expect(pending.statusCode).toBe(200);
  await page.getByRole('button', { name: 'Move library', exact: true }).click();
  await page.getByRole('button', { name: 'Confirm move' }).click();
  await expect(page.getByRole('progressbar', { name: 'Library move progress' })).toBeVisible();
  const range = await page.request.get(streamUrl, { headers: { ...headers, Range: 'bytes=0-43' } });
  expect(range.status()).toBe(206);
  expect((await range.body()).equals(large.subarray(0, 44))).toBe(true);
  await expect(page.getByText('Library moved.', { exact: false })).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText('Current server folder', { exact: false })).toContainText(destination);
  await rename(join(server.directory, 'library'), join(server.directory, 'original'));
  const chunks: Buffer[] = [];
  for await (const chunk of pending) chunks.push(chunk);
  expect(Buffer.concat(chunks).equals(large)).toBe(true);
  await card.screenshot({ path: testInfo.outputPath('complete.png') });
  expect((await server.progress(book.id))?.positionSeconds).toBe(42);
  const stream = await page.request.get(`${server.url}/api/books/${book.id}/tracks/${track.id}/stream`, {
    headers: { Authorization: `Bearer ${server.token}` }
  });
  expect(stream.ok()).toBe(true);
  expect((await stream.body()).equals(await readFile(join(destination, book.title, '01 Track.wav')))).toBe(true);
});
