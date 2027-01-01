import { test, expect, type Page } from '@playwright/test';
import { openAdministration } from './adminPage';
import { useViteServer } from './viteServer';

const site = useViteServer();

/** Installs 0.7.0. `restarting` says how the server answers `ms` after that. */
async function install(page: Page, restarting: (ms: number) => 'scanning' | 'gone' | 'updated') {
  await page.clock.install();
  let asked = 0;
  const now = () => page.evaluate(() => Date.now());
  let clock = 0;
  await openAdministration(page, site.url, {
    '/api/update': () => ({ json: {
      channel: 'stable', currentChannel: 'stable', currentVersion: '0.6.0', latestVersion: '0.7.0', updateAvailable: true, canAutoUpdate: true,
      platform: 'linux-x64', releaseUrl: 'https://example.test/', publishedAt: null, notes: null, message: null, lastUpdateResult: null
    } }),
    '/api/update/install': () => { asked = clock; return { json: { version: '0.7.0', restarting: true } }; },
    '/api/update/channel': () => {
      const state = asked ? restarting(clock - asked) : 'before';
      if (state === 'gone') return 'gone';
      if (state === 'scanning') return { status: 503, json: { message: 'Starting' }, headers: { 'retry-after': '2' } };
      return { json: { channel: 'stable', currentVersion: state === 'updated' ? '0.7.0' : '0.6.0' } };
    }
  });
  clock = await now();
  page.once('dialog', dialog => void dialog.accept());
  await page.getByRole('button', { name: 'Update server', exact: true }).click();
  await expect(page.getByText('The server is restarting.', { exact: false })).toBeVisible();
  return async (seconds: number) => {
    for (let passed = 0; passed < seconds; passed += 2) {
      clock += 2_000;
      await page.clock.runFor(2_000);
    }
  };
}

const unconfirmed = (page: Page) => page.getByText('The server has not confirmed the target version.', { exact: false });

test('the page waits for an updated server that is still scanning its library', async ({ page }) => {
  const wait = await install(page, ms => ms < 5 * 60_000 ? 'scanning' : 'updated');
  await wait(4 * 60);
  await expect(unconfirmed(page)).toHaveCount(0);
  const reloaded = page.waitForEvent('load');
  await wait(2 * 60);
  await reloaded;
});

test('the page gives up after two minutes when nothing answers', async ({ page }) => {
  const wait = await install(page, () => 'gone');
  await wait(2 * 60 + 10);
  await expect(unconfirmed(page)).toBeVisible();
});
