import { expect, test, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';

const site = useViteServer();

declare global {
  interface Window { savedProvider?: unknown }
}

async function openOverview(page: Page, query = '') {
  await page.goto(`${site.url}test/chapter-notes-overview.html${query}`);
  await page.getByRole('button', { name: /Chapter notes/ }).click();
}

const group = (page: Page, title: string) =>
  page.locator('.admin-sync-book-group').filter({ has: page.locator('summary').getByText(title, { exact: true }) });

for (const width of [390, 1280]) {
  test(`the overview sorts books by what their notes need at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await openOverview(page);
    const incomplete = group(page, 'Incomplete');
    await expect(incomplete.locator('.admin-sync-book-link')).toHaveText(['Piranesi', 'Middlemarch', 'Stoner', 'Bleak House']);
    await expect(incomplete.getByText('Missing chapters 13, 41–45')).toBeVisible();
    await expect(incomplete.getByText('Missing chapter 7. No text to work from.')).toBeVisible();
    await expect(group(page, 'Complete').locator('.admin-sync-book-link')).toHaveCount(3);
    await expect(group(page, 'No text to work from').getByRole('button', { name: /Write notes/ })).toHaveCount(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);

    await page.getByRole('searchbox', { name: 'Filter books' }).fill('clarke');
    await expect(page.locator('.admin-sync-book-link')).toHaveText(['Piranesi', 'Jonathan Strange & Mr Norrell']);
  });
}

test('starting a book shows it in progress, and its title opens it', async ({ page }) => {
  await openOverview(page);
  const waiting = group(page, 'No notes yet');
  await waiting.getByRole('button', { name: 'Write notes: The Wind in the Willows', exact: true }).click();
  await expect(waiting.getByText('Waiting for other books to finish')).toBeVisible();
  await expect(waiting.getByRole('button', { name: 'Write notes: The Wind in the Willows', exact: true })).toHaveCount(0);
  await waiting.getByRole('button', { name: 'The Wind in the Willows', exact: true }).click();
  await expect(page).toHaveTitle('Opened The Wind in the Willows');
});

test('without a model the overview points to the model settings', async ({ page }) => {
  await openOverview(page, '?nomodel');
  await page.getByRole('button', { name: 'Choose a model', exact: true }).click();
  await expect(page.getByRole('tab', { name: 'Model and schedule' })).toBeFocused();
  await expect(page.getByRole('heading', { name: 'Model that writes the notes' })).toBeVisible();
});

test('an older server is named as the reason there is no list', async ({ page }) => {
  await openOverview(page, '?old');
  await expect(page.getByText('Update this server to see which books have chapter notes.')).toBeVisible();
});

test('an API key is the default, and a local model is saved without one', async ({ page }) => {
  await openOverview(page, '?nomodel');
  await page.getByRole('tab', { name: 'Model and schedule' }).click();
  const provider = page.getByRole('combobox', { name: 'Provider' });
  await expect(provider).toHaveValue('anthropic');
  await expect(page.getByRole('textbox', { name: 'API key' })).toBeVisible();
  await provider.selectOption('local');
  await expect(page.getByRole('textbox', { name: 'API key' })).toHaveCount(0);
  await expect(page.getByLabel(/^Address/)).toHaveValue('http://localhost:11434/v1');
  await page.getByLabel('Model', { exact: true }).fill('qwen3');
  await page.getByRole('button', { name: 'Save model' }).click();
  await expect.poll(() => page.evaluate(() => window.savedProvider)).toEqual({
    kind: 'openAiCompatible', model: 'qwen3', baseUrl: 'http://localhost:11434/v1', apiKey: ''
  });
  await expect(page.getByText('qwen3', { exact: true })).toBeVisible();
  await expect(provider).toHaveValue('local');
});
