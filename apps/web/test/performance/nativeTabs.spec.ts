import { expect, test } from '@playwright/test';
import config from '../../capacitor.config';
import { library } from './fixtures';

test('first visits keep the previous native tab visible until the new code arrives', async ({ page, browserName }) => {
  const books = library(1).map(book => ({
    ...book, id: 'device:0', source: 'device', tagReaderVersion: 1,
    tracks: book.tracks.map(track => ({ ...track, localFilePath: `device-library/0/${track.fileName}` }))
  }));
  await page.addInitScript(({ books, platform }) => {
    localStorage.setItem('operalibre.localMode', 'true');
    localStorage.setItem('operalibre.deviceLibrary.v1', JSON.stringify(books));
    Object.assign(window, {
      CapacitorCustomPlatform: { name: platform },
      Capacitor: { PluginHeaders: [], nativePromise: async () => undefined, nativeCallback: () => '' }
    });
  }, { books, platform: browserName === 'webkit' ? 'ios' : 'android' });

  const errors: string[] = [];
  page.on('pageerror', error => errors.push(error.message));
  const requested: string[] = [];
  let release!: () => void;
  await page.route(/\/assets\/(Profile|SettingsPage)-[^/]+\.js$/, async route => {
    const name = route.request().url().includes('/Profile-') ? 'Profile' : 'SettingsPage';
    requested.push(name);
    await new Promise<void>(resolve => { release = resolve; });
    await route.continue();
  });
  await page.goto(config.server!.appStartPath!);
  const tabs = page.getByRole('navigation', { name: 'Primary' });
  const shelf = page.locator('.book-row').first();
  const ledger = page.locator('.profile-shell');
  const settings = page.locator('.settings-shell');
  await expect(shelf).toBeVisible();
  await expect(page.locator('.native-launch-cover')).toHaveCount(0);
  expect(requested).toEqual([]);
  await tabs.getByRole('button', { name: 'Ledger' }).click();
  await expect.poll(() => requested).toEqual(['Profile']);
  await expect(shelf).toBeVisible();
  release();
  await expect(ledger.locator('.profile-headline')).toBeVisible();
  await expect(ledger).toHaveCSS('animation-name', 'none');

  await tabs.getByRole('button', { name: 'Settings' }).click();
  await expect.poll(() => requested).toEqual(['Profile', 'SettingsPage']);
  await expect(ledger.locator('.profile-headline')).toBeVisible();
  release();
  await expect(settings.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await expect(settings).toHaveCSS('animation-name', 'none');
  await tabs.getByRole('button', { name: 'Shelf' }).click();
  await expect(shelf).toBeVisible();
  expect(errors).toEqual([]);
});
