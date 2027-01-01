import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import { library } from '../performance/fixtures';

const site = useViteServer();

type Engine = 'rust' | 'blood';
type Fake = {
  engine: Engine | undefined;
  other: { engine: Engine; version: string; canSwitch: boolean; message: string | null } | null;
  /** The release server cannot be reached. */
  offline: boolean;
  /** No server answers any more once the change was asked for. */
  gone?: boolean;
  channelOffline?: boolean;
  owner: boolean;
  /** Older Rust servers omit the engine when they answer. */
  arrives: Engine | undefined;
  arrivalVersion?: string;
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
    const currentVersion = fake.asked.length ? fake.arrivalVersion ?? '0.6.0' : '0.6.0';
    // The server is gone for a moment while the other one takes its place.
    if (away > 0 && path === '/api/update/channel') { away -= 1; return route.abort(); }
    if (fake.gone && fake.asked.length) return route.abort();
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user: user(), mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user();
    else if (path === '/api/books') body = library(1);
    else if (path === '/api/users') body = [user()];
    else if (path === '/api/update/channel') {
      if (fake.channelOffline) return route.fulfill({ status: 502, json: { message: 'Channel unavailable' } });
      body = { engine: fake.engine, channel: 'stable', currentVersion };
    } else if (path === '/api/update/install') {
      const request = route.request().postDataJSON();
      fake.asked.push(request);
      fake.engine = fake.arrives;
      away = 1;
      body = { version: request.version, restarting: true };
    } else if (path === '/api/update') {
      if (fake.offline) return route.fulfill({ status: 502, json: { message: 'Could not check for updates: offline' } });
      body = { engine: fake.engine, otherServer: fake.other, channel: 'stable', currentChannel: 'stable', currentVersion, latestVersion: '0.6.0',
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
      expect(dialog.message()).toContain(from === 'rust' ? 'Change to the Blood server 0.6.0?' : 'Go back to the standard server 0.6.0?');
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

test('the standard 0.5.9 server can confirm a return without an engine field', async ({ page }) => {
  const other = { ...offer('rust'), version: '0.5.9' };
  const fake = await openExperiments(page, { engine: 'blood', other, arrives: undefined, arrivalVersion: '0.5.9' });
  await entry(page).click();
  page.once('dialog', dialog => void dialog.accept());
  const reloaded = page.waitForEvent('load');
  await toggle(page).click();
  await reloaded;
  expect(fake.asked).toEqual([{ channel: 'stable', version: '0.5.9', engine: 'rust' }]);
});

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

test('the release status identifies Blood when the channel check fails', async ({ page }) => {
  await openExperiments(page, { engine: 'blood', other: offer('rust'), channelOffline: true });
  await entry(page).click();
  await expect(toggle(page)).toHaveAttribute('aria-checked', 'true');
  await expect(toggle(page)).toBeEnabled();
  await expect(page.getByText('The standard server is ready to install', { exact: false })).toBeVisible();
});

/** Two minutes without the other server. The page then asks how it went, and that request has a timeout of its own: moving the
 * clock on while it is under way would end it. */
async function waitInVain(page: Page) {
  let givenUp = false;
  page.on('request', request => { givenUp ||= new URL(request.url()).pathname === '/api/update'; });
  while (!givenUp) await page.clock.runFor(1_000);
}

test('a server that never answers again is not called unchanged', async ({ page }) => {
  await page.clock.install();
  await openExperiments(page, { gone: true });
  await entry(page).click();
  page.once('dialog', dialog => void dialog.accept());
  await toggle(page).click();
  await expect(page.getByText('The server is restarting', { exact: false })).toBeVisible();
  await waitInVain(page);
  await expect(page.getByText('The server has not confirmed the change.', { exact: false })).toBeVisible();
  await expect(page.getByText('did not change over', { exact: false })).toHaveCount(0);
});

for (const [reason, from, arrives, arrivalVersion] of [
  ['the previous server was restored', 'rust', 'rust', '0.6.0'],
  ['the previous server omits its engine', 'rust', undefined, '0.6.0'],
  ['the other engine reports a different version', 'rust', 'blood', '0.5.9'],
  ['an older standard server returns at the wrong version', 'blood', undefined, '0.5.9']
] as const) {
  test(`the switch reports the last update result when ${reason}`, async ({ page }) => {
    await page.clock.install();
    const other = offer(from === 'rust' ? 'blood' : 'rust');
    const fake = await openExperiments(page, { engine: from, other, arrives, arrivalVersion });
    await entry(page).click();
    page.once('dialog', dialog => void dialog.accept());
    fake.lastResult = 'Failed: The update failed and OperaLibre restored the previous version';
    await toggle(page).click();
    await expect(page.getByText('The server is restarting', { exact: false })).toBeVisible();
    await waitInVain(page);
    await expect(page.getByText('The server did not change over. Failed: The update failed', { exact: false })).toBeVisible();
    await expect(toggle(page)).toHaveAttribute('aria-checked', String(from === 'blood'));
    await expect(toggle(page)).toBeEnabled();
  });
}
