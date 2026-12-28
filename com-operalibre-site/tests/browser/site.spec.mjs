import { test, expect } from '@playwright/test';

test('landing assets, navigation and download destinations', async ({ page, baseURL }) => {
  const failures = [];
  const fonts = [];
  page.on('requestfailed', request => {
    if (request.url().startsWith(baseURL)) failures.push(`${request.failure()?.errorText} ${request.url()}`);
  });
  page.on('response', response => {
    const path = new URL(response.url()).pathname;
    if (path.startsWith('/assets/fraunces.')) fonts.push([path, response.headers()['content-type']]);
    if (response.url().startsWith(baseURL) && response.status() >= 400) failures.push(`${response.status()} ${response.url()}`);
  });
  page.on('pageerror', error => failures.push(error.message));
  await page.goto('/');
  expect(await page.evaluate(async () => (await document.fonts.load('24px Fraunces')).length)).toBe(1);
  expect(fonts).toEqual([['/assets/fraunces.woff2', 'font/woff2']]);
  for (const image of await page.locator('img').all()) {
    await image.scrollIntoViewIfNeeded();
    await expect(image).toHaveJSProperty('complete', true);
    await expect.poll(() => image.evaluate(img => img.naturalWidth)).toBeGreaterThan(0);
  }
  await expect(page.getByRole('link', { name: 'Download on the App Store' })).toHaveAttribute('href', 'https://apps.apple.com/app/operalibre/id6792065037');
  await expect(page.getByRole('link', { name: 'Join the TestFlight beta' })).toHaveAttribute('href', 'https://testflight.apple.com/join/x69Ffa33');
  await expect(page.getByRole('link', { name: 'Get the Android APK on GitHub' })).toHaveAttribute('href', 'https://github.com/DonovanMontoya/OperaLibre/releases/latest');
  await page.evaluate(() => window.scrollTo(0, 0));
  const menu = page.getByRole('button', { name: 'Menu' });
  if (await menu.isVisible()) {
    await menu.click();
    await expect(menu).toHaveAttribute('aria-expanded', 'true');
  }
  await page.locator('#site-nav').getByRole('link', { name: 'The apps' }).click();
  await expect(page).toHaveURL(/#apps$/);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1)).toBe(true);
  expect(failures).toEqual([]);
});

test('demo wrapper loads the interactive app', async ({ page, baseURL }) => {
  const failures = [];
  page.on('requestfailed', request => {
    if (request.url().startsWith(baseURL)) failures.push(`${request.failure()?.errorText} ${request.url()}`);
  });
  page.on('response', response => {
    if (response.url().startsWith(baseURL) && response.status() >= 400) failures.push(`${response.status()} ${response.url()}`);
  });
  await page.goto('/demo.html');
  await expect(page.frameLocator('#demo-frame').locator('body')).toContainText('Alice');
  await expect(page.getByRole('button', { name: 'Reset demo progress' })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1)).toBe(true);
  expect(failures).toEqual([]);
});

test('release demo plays bundled audio, follows the EPUB and resets progress', async ({ page }) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto('/demo.html');
  const app = page.frameLocator('#demo-frame');
  const library = app.getByRole('button', { name: 'Open library', exact: true });
  if (await library.isVisible()) await library.click();
  await app.getByRole('button', { name: /Alice’s Adventures in Wonderland/ }).click();
  await app.getByRole('button', { name: 'Play Alice’s Adventures in Wonderland', exact: true }).first().click();
  const audio = app.locator('audio');
  await expect.poll(() => audio.evaluate(a => a.duration)).toBeCloseTo(127.2, 1);
  await expect.poll(() => audio.evaluate(a => a.currentTime)).toBeGreaterThan(0);
  await expect(audio).toHaveJSProperty('paused', false);
  await app.getByRole('button', { name: 'Read along', exact: true }).click();
  await app.getByRole('button', { name: 'Follow narration', exact: true }).click();
  const chapter = app.frameLocator('iframe').locator('body');
  await expect(chapter).toContainText('Alice was beginning to get very tired');
  await expect(app.locator('body')).toContainText(/following (narration|by sentence)/i);
  await app.getByRole('button', { name: 'Pause', exact: true }).last().click();
  await expect(audio).toHaveJSProperty('paused', true);
  await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem('operalibre.demoProgress.demo-alice-wonderland') || '{}').bookPositionSeconds || 0)).toBeGreaterThan(0);
  await page.getByRole('button', { name: 'Reset demo progress' }).click();
  await expect(page.getByRole('status')).toContainText('Demo progress reset');
  await expect(app.locator('body')).toContainText(/not started/i);
  expect(await page.evaluate(() => Object.keys(localStorage).filter(key => key.startsWith('operalibre.demoProgress')))).toEqual([]);
  expect(errors).toEqual([]);
});
