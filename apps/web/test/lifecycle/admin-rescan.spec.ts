import { test, expect } from '@playwright/test';
import { library } from '../performance/fixtures';
import { openAdministration, type Answer } from './adminPage';
import { useViteServer } from './viteServer';

const site = useViteServer();

test('a rescan is only called complete when the server did it', async ({ page }) => {
  let answer: Answer = { status: 500, json: { message: 'No' } };
  await openAdministration(page, site.url, { '/api/library/rescan': () => answer });
  // The shelf behind has a button of the same name.
  const rescan = page.getByRole('region', { name: 'Administration' }).getByRole('button', { name: 'Rescan library' });
  const complete = page.getByText('Library rescan complete.');

  await rescan.click();
  await expect(page.getByText('The library rescan did not finish.')).toBeVisible();
  await expect(complete).toHaveCount(0);

  answer = { json: library(1) };
  await rescan.click();
  await expect(complete).toBeVisible();

  answer = { status: 500, json: { message: 'No' } };
  await rescan.click();
  await expect(page.getByText('The library rescan did not finish.')).toBeVisible();
  await expect(complete).toHaveCount(0);
});

test('a rescan of a large library may take minutes', async ({ page }) => {
  await page.clock.install();
  await openAdministration(page, site.url);
  let finish = () => {};
  const finished = new Promise<void>(resolve => { finish = resolve; });
  await page.route('**/api/library/rescan', async route => {
    await finished;
    await route.fulfill({ json: library(1) }).catch(() => {});
  });
  const asked = page.waitForRequest('**/api/library/rescan');
  await page.getByRole('region', { name: 'Administration' }).getByRole('button', { name: 'Rescan library' }).click();
  await asked;
  await page.clock.runFor(5 * 60_000);
  finish();
  await expect(page.getByText('Library rescan complete.')).toBeVisible();
});
