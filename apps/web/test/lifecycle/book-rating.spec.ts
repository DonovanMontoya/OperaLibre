import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';

const site = useViteServer();

/** The first question never gets its answer; the save gets the given one. */
async function rateBeforeTheAnswer(page: Page, status: number, message: string) {
  await page.route('**/api/books/*/rating', route => route.request().method() === 'PUT'
    ? route.fulfill({ status, json: { message } })
    : undefined);
  await page.goto(`${site.url}test/book-rating.html`);
  const save = page.waitForRequest(request => request.method() === 'PUT' && request.url().endsWith('/rating'));
  await page.getByRole('button', { name: 'Not for me' }).click();
  // Older servers know the thumbs down as "fine".
  expect((await save).postDataJSON()).toEqual({ rating: 'fine' });
}

test('a save an older server has no route for hides the rating row, for other books too', async ({ page }) => {
  await rateBeforeTheAnswer(page, 404, 'Unknown API route');
  const row = page.locator('.book-rating');
  await expect(row).toHaveCount(0);
  await page.getByRole('button', { name: 'Next book' }).click();
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  await expect(row).toHaveCount(0);
});

for (const [status, message] of [[500, 'Internal error'], [404, 'Book not found']] as const) {
  test(`a save that fails with ${status} "${message}" keeps the rating row and says so`, async ({ page }) => {
    await rateBeforeTheAnswer(page, status, message);
    await expect(page.getByRole('alert')).toHaveText('The rating could not be saved.');
    await expect(page.getByRole('button', { name: 'Not for me' })).toHaveAttribute('aria-pressed', 'false');
  });
}
