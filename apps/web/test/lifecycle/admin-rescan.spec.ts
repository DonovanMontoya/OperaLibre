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
  await expect(page.getByText('The library was not rescanned.', { exact: false })).toBeVisible();
  await expect(complete).toHaveCount(0);

  answer = { json: library(1) };
  await rescan.click();
  await expect(complete).toBeVisible();

  answer = { status: 500, json: { message: 'No' } };
  await rescan.click();
  await expect(page.getByText('The library was not rescanned.', { exact: false })).toBeVisible();
  await expect(complete).toHaveCount(0);
});
