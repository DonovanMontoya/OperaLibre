import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import { library } from '../performance/fixtures';

const site = useViteServer();

type Engine = 'rust' | 'blood';
type Fake = {
  engine: Engine;
  other: { engine: Engine; version: string; canSwitch: boolean; message: string | null } | null;
  /** The release server cannot be reached. */
  offline: boolean;
  owner: boolean;
  /** What answers after the restart. */
  arrives: Engine;
  lastResult: string | null;
  asked: unknown[];
};

const offer = (engine: Engine) => ({ engine, version: '0.6.0', canSwitch: true, message: null });

async function openExperiments(page: Page, more: Partial<Fake> = {}) {
  const fake: Fake = { engine: 'rust', other: offer('blood'), offline: false, owner: true, arrives: 'blood', lastResult: null, asked: [], ...more };
  let away = 0;
  const user = () => ({ id: 'u', username: 'Ann', isAdmin: true, isOwner: fake.owner, allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' });
  await page.addInitScript(() => localStorage.setItem('operalibre.serverUrl', location.origin));
  await page.route('**/api/**', async route => {
    const path = new URL(route.request().url()).pathname;
    // The server is gone for a moment while the other one takes its place.
    if (away > 0 && path === '/api/update/channel') { away -= 1; return route.abort(); }
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user: user(), mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user();
    else if (path === '/api/books') body = library(1);
    else if (path === '/api/users') body = [user()];
    else if (path === '/api/update/channel') body = { engine: fake.engine, channel: 'stable', currentVersion: '0.6.0' };
    else if (path === '/api/update/install') {
      fake.asked.push(route.request().postDataJSON());
      fake.engine = fake.arrives;
      away = 1;
      body = { version: '0.6.0', restarting: true };
    } else if (path === '/api/update') {
      if (fake.offline) return route.fulfill({ status: 502, json: { message: 'Could not check for updates: offline' } });
      body = { engine: fake.engine, otherServer: fake.other, channel: 'stable', currentChannel: 'stable', currentVersion: '0.6.0', latestVersion: '0.6.0',
        updateAvailable: false, canAutoUpdate: true, platform: 'linux-x64', releaseUrl: 'https://example.test/', publishedAt: null, notes: null, message: null,
        lastUpdateResult: fake.lastResult };
    } else if (path === '/api/frontend-update') body = { currentVersion: '0.6.0', latestVersion: '0.6.0', updateAvailable: false, canAutoUpdate: true, releaseUrl: '', publishedAt: null, notes: null, message: null };
    else if (path === '/api/experimental-features/readalong-sync') body = { id: 'readalong-sync', installed: false, enabled: false, managed: true, canToggle: true, updateAvailable: false, canInstall: false, installedVersion: null, latestVersion: null, packageBytes: null, releaseUrl: null, cliPath: null, message: null };
    else if (path.startsWith('/api/experimental-features/')) body = { enabled: false, assistants: 0, listeners: 0, configured: false, canSend: false, provider: null, transcriptionAvailable: false };
    else if (path === '/api/profile/stats' || path === '/api/libation/status' || path === '/api/libation/setup' || path === '/api/me/libro') body = { accounts: [], books: [], jobs: [], checks: [], recentBooks: [], streakCalendar: [] };
    await route.fulfill({ json: body });
  });
  await enter(page);
  return fake;
}

async function enter(page: Page) {
  await page.goto(site.url);
  await page.getByRole('button', { name: 'Account menu' }).click();
  await page.getByRole('menuitem', { name: /^Administration/ }).click();
  await page.getByRole('navigation', { name: 'Admin sections' }).getByRole('button', { name: 'Experiments' }).click();
  await expect(page.getByRole('button', { name: /^Follow along/ }).first()).toBeVisible();
}

const entry = (page: Page) => page.getByRole('button', { name: /^Blood server/ }).first();
const toggle = (page: Page) => page.getByRole('switch', { name: 'Blood server' });

for (const from of ['rust', 'blood'] as const) {
  const to = from === 'rust' ? 'blood' : 'rust';
  test(`an owner changes from the ${from} server to the ${to} server`, async ({ page }) => {
    const fake = await openExperiments(page, { engine: from, other: offer(to), arrives: to });
    await entry(page).click();
    await expect(toggle(page)).toHaveAttribute('aria-checked', String(from === 'blood'));

    page.once('dialog', dialog => void dialog.dismiss());
    await toggle(page).click();
    expect(fake.asked).toEqual([]);

    page.once('dialog', dialog => {
      expect(dialog.message()).toContain(from === 'rust' ? 'Change to the Blood server?' : 'Go back to the standard server?');
      void dialog.accept();
    });
    fake.other = offer(from);
    const reloaded = page.waitForEvent('load');
    await toggle(page).click();
    await reloaded;
    expect(fake.asked).toEqual([{ channel: 'stable', version: '0.6.0', engine: to }]);
    await enter(page);
    await entry(page).click();
    await expect(toggle(page)).toHaveAttribute('aria-checked', String(to === 'blood'));
  });
}

test('nothing shows when no release has the other server, or to an administrator who is no owner', async ({ page }) => {
  const fake = await openExperiments(page, { other: null });
  await expect(entry(page)).toHaveCount(0);
  fake.other = offer('blood');
  fake.owner = false;
  await enter(page);
  await expect(entry(page)).toHaveCount(0);
});

test('the way back shows on a Blood server that cannot reach a release', async ({ page }) => {
  await openExperiments(page, { engine: 'blood', offline: true });
  await entry(page).click();
  await expect(toggle(page)).toHaveAttribute('aria-checked', 'true');
  await expect(toggle(page)).toBeDisabled();
  await expect(page.getByText('The latest release could not be read', { exact: false })).toBeVisible();
});

test('a server that did not take over is told with the reason', async ({ page }) => {
  await page.clock.install();
  const fake = await openExperiments(page, { arrives: 'rust' });
  await entry(page).click();
  page.once('dialog', dialog => void dialog.accept());
  fake.lastResult = 'Failed: The update failed and OperaLibre restored the previous version';
  await toggle(page).click();
  await expect(page.getByText('The server is restarting', { exact: false })).toBeVisible();
  await page.clock.runFor(130_000);
  await expect(page.getByText('The server did not change over. Failed: The update failed', { exact: false })).toBeVisible();
  await expect(toggle(page)).toHaveAttribute('aria-checked', 'false');
  await expect(toggle(page)).toBeEnabled();
});
