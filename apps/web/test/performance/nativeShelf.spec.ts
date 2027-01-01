import { expect, test } from '@playwright/test';
import config from '../../capacitor.config';
import { library } from './fixtures';

declare global {
  interface Window { checkedCovers: Set<string> }
}

test('a phone opens the local shelf before tag reads, distant artwork and gift transfers', async ({ page }) => {
  const books = library(250).map((book, index) => ({
    ...book, id: `device:${index}`, source: 'device',
    ...(index === 1 ? { author: null } : { tagReaderVersion: 1, localCoverPath: `device-library/${index}/art.jpg` }),
    tracks: book.tracks.map(track => ({ ...track, localFilePath: `device-library/${index}/${track.fileName}` }))
  }));
  const errors: string[] = [];
  const scripts: string[] = [];
  // Leave one old import waiting for its ID3 album title until the launch
  // cover has gone. The other books have already had their tags read.
  const title = 'Fixture Book 0001 from tags';
  const bytes = Buffer.concat([
    Buffer.from('ID3'), Buffer.from([3, 0, 0, 0, 0, 0, title.length + 11]),
    Buffer.from('TALB'), Buffer.from([0, 0, 0, title.length + 1, 0, 0, 3]), Buffer.from(title)
  ]);
  let allowTags: () => void;
  const gate = new Promise<void>(resolve => { allowTags = resolve; });
  await page.route('**/device-library/1/*.wav', async route => {
    await gate;
    await route.fulfill({ body: bytes, contentType: 'audio/mpeg' });
  });
  page.on('pageerror', error => errors.push(error.message));
  page.on('request', request => {
    if (request.resourceType() === 'script') scripts.push(new URL(request.url()).pathname);
  });
  await page.addInitScript(({ books, size }) => {
    localStorage.setItem('operalibre.localMode', 'true');
    localStorage.setItem('operalibre.deviceLibrary.v1', JSON.stringify(books));
    window.checkedCovers = new Set();
    Object.assign(window, {
      androidBridge: {},
      Capacitor: {
        PluginHeaders: [
          { name: 'App', methods: [{ name: 'getLaunchUrl', rtype: 'promise' }, { name: 'addListener' }] },
          { name: 'Filesystem', methods: ['stat', 'getUri', 'readdir'].map(name => ({ name, rtype: 'promise' })) }
        ],
        convertFileSrc: (uri: string) => uri,
        nativeCallback: () => '1',
        nativePromise: async (plugin: string, method: string, { path }: { path?: string } = {}) => {
          if (plugin !== 'Filesystem') return;
          if (method === 'readdir') return { files: [] };
          if (path?.endsWith('.wav')) return { type: 'file', size, uri: `${location.origin}/${path}` };
          if (!path?.endsWith('/art.jpg')) throw new Error('Missing file');
          window.checkedCovers.add(path);
          return { type: 'file', size: 100, uri: `${location.origin}/icons/icon-192.png?cover=${path}` };
        }
      }
    });
  }, { books, size: bytes.length });
  await page.goto(config.server!.appStartPath!);
  const rows = page.locator('.book-row');
  await expect(rows).toHaveCount(books.length);
  await expect(rows.first().locator('.cover-art-frame')).toHaveClass(/is-loaded/);
  await expect(page.locator('.native-launch-cover')).toHaveCount(0);
  const checked = await page.evaluate(() => Array.from(window.checkedCovers));
  const lastCover = books[books.length - 1].localCoverPath;
  expect(checked.length).toBeLessThan(books.length / 2);
  expect(checked).not.toContain(lastCover);
  expect(scripts.find(path => path.includes('ExperimentalGiftRoute'))).toBeUndefined();
  await expect(rows.nth(1)).toContainText('Fixture Book 0001');
  allowTags!();
  await expect(rows.nth(1)).toContainText(title);
  await rows.last().scrollIntoViewIfNeeded();
  await expect(rows.last()).toBeInViewport();
  await expect(rows.last().locator('.cover-art-frame')).toHaveClass(/is-loaded/);
  expect(await rows.last().locator('img').getAttribute('src')).toContain(lastCover);
  expect(errors).toEqual([]);
});
