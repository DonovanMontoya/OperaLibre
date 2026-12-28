import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import { library } from '../performance/fixtures';

const site = useViteServer();
const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAIAAAA2iEnWAAAAEElEQVR4nGPYYsMFRAwoFABBlwXdHiVjTAAAAABJRU5ErkJggg==', 'base64');
const file = { name: 'new-cover.png', mimeType: 'image/png', buffer: png };

test('artwork stays behind its placeholder until loaded and requests the display copy', async ({ page }, testInfo) => {
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  const imageUrls: string[] = [];
  await page.route('**/api/books/*/cover?*', async route => {
    imageUrls.push(route.request().url());
    await held;
    await route.fulfill({ contentType: 'image/png', body: png });
  });
  await page.goto(`${site.url}test/cover-editor.html`, { waitUntil: 'domcontentloaded' });
  const frame = page.getByTestId('current-cover').locator('.cover-art-frame');
  await expect(frame).toBeVisible();
  await expect(frame).not.toHaveClass(/is-loaded/);
  // The small copy stands in for the display one until that is here.
  await expect(frame.locator('img')).toHaveCount(2);
  for (const image of await frame.locator('img').all()) await expect(image).toHaveCSS('opacity', '0');
  await expect(frame.locator('.cover-art-placeholder')).toBeVisible();
  await expect.poll(() => imageUrls.some(url => url.includes('size=display') && !url.includes('size=thumb'))).toBe(true);
  await page.screenshot({ path: testInfo.outputPath('cover-loading.png') });
  release();
  await expect(frame).toHaveClass(/is-loaded/);
  await expect(frame.locator('img')).toHaveCSS('opacity', '1');
  await expect(frame.locator('.cover-art-placeholder')).toBeHidden();
  const ratio = await frame.evaluate(element => {
    const bounds = element.getBoundingClientRect();
    return bounds.width / bounds.height;
  });
  expect(ratio).toBeCloseTo(2 / 3, 2);
  await page.screenshot({ path: testInfo.outputPath('cover-loaded.png') });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await expect(frame.locator('img')).toHaveCSS('transition-duration', '0s');
});

test('the small copy stays on show when the display one fails, until a retry brings it', async ({ page }) => {
  let failDisplay!: () => void;
  const held = new Promise<void>(resolve => { failDisplay = resolve; });
  let answerRetry!: () => void;
  const retryHeld = new Promise<void>(resolve => { answerRetry = resolve; });
  let displayRequests = 0;
  await page.route('**/api/books/*/cover?*', async route => {
    // The small copy's address asks for both sizes.
    if (!route.request().url().includes('size=thumb')) {
      if (++displayRequests === 1) {
        await held;
        return route.fulfill({ status: 503 });
      }
      await retryHeld;
    }
    return route.fulfill({ contentType: 'image/png', body: png });
  });
  await page.goto(`${site.url}test/cover-editor.html`);
  const cover = page.getByTestId('current-cover');
  await expect(cover.locator('.cover-art-frame')).toHaveClass(/is-loaded/);
  // Notes any commit that puts the placeholder back.
  await cover.evaluate(element => {
    new MutationObserver(() => {
      if (!element.querySelector('.cover-art-frame.is-loaded')) element.dataset.lost = 'true';
    }).observe(element, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'src'] });
  });
  failDisplay();
  // The first retry comes after two to three seconds.
  await expect.poll(() => displayRequests).toBe(2);
  await expect(cover.locator('.cover-art-frame')).toHaveClass(/is-loaded/);
  await expect(cover.locator('img[src*="size=thumb"]')).toHaveCSS('opacity', '1');
  await expect(cover).not.toHaveAttribute('data-lost');
  answerRetry();
  await expect(cover.locator('img')).toHaveCount(1);
  await expect(cover.locator('img')).not.toHaveAttribute('src', /size=thumb/);
  await expect(cover.locator('.cover-art-frame')).toHaveClass(/is-loaded/);
  expect(displayRequests).toBe(2);
  await expect(cover).not.toHaveAttribute('data-lost');
});

test('the previous book\'s large cover never covers the next book\'s small one', async ({ page }) => {
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  await page.route('**/api/books/*/cover?*', async route => {
    const url = route.request().url();
    const next = !url.includes('/book-0/');
    if (next && !url.includes('size=thumb')) await held;
    return route.fulfill({ contentType: 'image/svg+xml',
      body: `<svg xmlns="http://www.w3.org/2000/svg" width="300" height="300"><rect width="300" height="300" fill="${next ? '#00f' : '#f00'}"/></svg>` });
  });
  await page.goto(`${site.url}test/cover-editor.html`);
  const frame = page.getByTestId('current-cover').locator('.cover-art-frame');
  await expect(frame.locator('img')).toHaveCount(1);
  await expect(frame).toHaveClass(/is-loaded/);
  await page.getByRole('button', { name: 'Next book' }).click();
  await expect(frame.locator('img')).toHaveCount(2);
  await expect(frame).toHaveClass(/is-loaded/);
  // An image handed a new address can keep painting the old picture until the
  // new one is here, which only the pixels show.
  const middle = async () => {
    const shot = (await frame.screenshot()).toString('base64');
    return page.evaluate(async data => {
      const image = new Image();
      image.src = `data:image/png;base64,${data}`;
      await image.decode();
      const context = document.createElement('canvas').getContext('2d')!;
      context.drawImage(image, -image.width / 2, -image.height / 2);
      return [...context.getImageData(0, 0, 1, 1).data.slice(0, 3)];
    }, shot);
  };
  // Polled past the fade; the large cover is still held back.
  await expect.poll(middle).toEqual([0, 0, 255]);
  release();
  await expect(frame.locator('img')).toHaveCount(1);
  await expect(frame).toHaveClass(/is-loaded/);
});

async function setup(page: Page, options: { override?: boolean; failCover?: boolean; pauseMetadata?: Promise<void>; native?: boolean } = {}) {
  const books = library(2).map(book => ({ ...book, coverArtUrl: `/api/books/${book.id}/cover?v=original`, coverArtContentType: 'image/png', hasCoverOverride: !!options.override }));
  const writes: { method: string; path: string; body: string | null }[] = [];
  let failCover = !!options.failCover;
  await page.route('**/api/books/**', async route => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    const method = request.method();
    const book = books.find(item => path.includes(item.id))!;
    if (method === 'GET') return route.fulfill({ contentType: 'image/png', body: png });
    writes.push({ method, path, body: request.postData() });
    if (path.endsWith('/metadata')) {
      if (options.pauseMetadata) await options.pauseMetadata;
      Object.assign(book, request.postDataJSON());
      return route.fulfill({ json: book });
    }
    if (failCover) return route.fulfill({ status: 400, json: { error: 'Invalid cover image.' } });
    book.hasCoverOverride = method === 'POST';
    book.coverArtUrl = `/api/books/${book.id}/cover?v=${method === 'POST' ? 'replacement' : 'restored'}`;
    return route.fulfill({ json: book });
  });
  await page.goto(`${site.url}test/cover-editor.html${options.native ? '?native' : ''}`);
  if (options.override) {
    // First exercise the actual upload flow to establish the override in client state.
    await page.getByRole('button', { name: 'Edit Info', exact: true }).click();
    await page.getByLabel('Choose cover', { exact: true }).setInputFiles(file);
    await page.getByRole('button', { name: 'Save Info', exact: true }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    writes.length = 0;
  }
  await page.getByRole('button', { name: 'Edit Info', exact: true }).click();
  await expect(page.getByRole('dialog')).toBeVisible();
  return { books, writes, succeed: () => { failCover = false; } };
}

for (const dismiss of ['Close metadata editor', 'Reset', 'Escape']) test(`${dismiss} discards unsaved info and the selected cover without an upload`, async ({ page }) => {
  const { writes } = await setup(page);
  await page.getByLabel('Title', { exact: true }).fill('Unsaved title');
  await page.getByLabel('Choose cover', { exact: true }).setInputFiles(file);
  await expect(page.getByAltText('Selected cover preview')).toBeVisible();
  if (dismiss === 'Escape') await page.keyboard.press('Escape');
  else await page.getByRole('button', { name: dismiss, exact: true }).click();
  if (dismiss !== 'Reset') await page.getByRole('button', { name: 'Edit Info', exact: true }).click();
  await expect(page.getByAltText('Selected cover preview')).toHaveCount(0);
  await expect(page.getByLabel('Title', { exact: true })).toHaveValue('Fixture Book 0000');
  expect(writes).toHaveLength(0);
});

test('upload saves exactly one file and immediately refreshes the displayed cover', async ({ page }) => {
  const { writes } = await setup(page);
  await page.getByLabel('Title', { exact: true }).fill('Retitled book');
  await page.getByLabel('Choose cover', { exact: true }).setInputFiles(file);
  await page.getByRole('button', { name: 'Save Info', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByTestId('current-cover').locator('img')).toHaveAttribute('src', /v=replacement/);
  expect(writes.map(write => write.method)).toEqual(['PUT', 'POST']);
  expect(writes[1].body?.match(/name="file"/g)).toHaveLength(1);
  expect(writes[1].body).toContain('filename="new-cover.png"');
  await expect(page.getByTestId('books')).toContainText('Retitled book');
});

test('restoring the original is pending until Save Info and refreshes its revision', async ({ page }) => {
  const { writes } = await setup(page, { override: true });
  await page.getByRole('button', { name: 'Restore original cover', exact: true }).click();
  await expect(page.getByRole('dialog').getByRole('status')).toHaveText('Original cover will be restored when you save.');
  expect(writes).toHaveLength(0);
  await page.getByRole('button', { name: 'Save Info', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByTestId('current-cover').locator('img')).toHaveAttribute('src', /v=restored/);
  expect(writes.map(write => write.method)).toEqual(['PUT', 'DELETE']);
});

test('partial failure explains saved info, retains the chosen file, and permits retry', async ({ page }) => {
  const context = await setup(page, { failCover: true });
  await page.getByLabel('Title', { exact: true }).fill('Saved despite cover error');
  await page.getByLabel('Choose cover', { exact: true }).setInputFiles(file);
  await page.getByRole('button', { name: 'Save Info', exact: true }).click();
  await expect(page.getByRole('alert')).toContainText('Book info was saved, but the cover update could not be confirmed.');
  await expect(page.getByAltText('Selected cover preview')).toBeVisible();
  await expect(page.getByTestId('books')).toContainText('Saved despite cover error');
  context.succeed();
  await page.getByRole('button', { name: 'Save Info', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
});

test('busy saves reject repeat submission and preserve playback advanced during the request', async ({ page }) => {
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  const { writes } = await setup(page, { pauseMetadata: pending });
  await page.getByLabel('Choose cover', { exact: true }).setInputFiles(file);
  await page.getByRole('button', { name: 'Save Info', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Saving...' })).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Close metadata editor', exact: true })).toBeDisabled();
  await page.getByRole('dialog').evaluate(form => { (form as HTMLFormElement).requestSubmit(); });
  await page.locator('#progress').evaluate(button => (button as HTMLButtonElement).click());
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toBeVisible();
  release();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  expect(writes).toHaveLength(2);
  await expect(page.getByTestId('books')).toContainText('"bookPositionSeconds":180');
});

test('a stale save never closes or alters the next book editor', async ({ page }) => {
  let release!: () => void;
  const pending = new Promise<void>(resolve => { release = resolve; });
  await setup(page, { pauseMetadata: pending });
  await page.getByLabel('Title', { exact: true }).fill('First book saved');
  await page.getByLabel('Choose cover', { exact: true }).setInputFiles(file);
  await page.getByRole('button', { name: 'Save Info', exact: true }).click();
  await page.locator('#navigate').evaluate(button => (button as HTMLButtonElement).click());
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.getByRole('button', { name: 'Edit Info', exact: true }).click();
  await page.getByLabel('Title', { exact: true }).fill('Second book unsaved');
  release();
  await expect(page.getByTestId('books')).toContainText('v=replacement');
  await expect(page.getByRole('dialog')).toBeVisible();
  await expect(page.getByLabel('Title', { exact: true })).toHaveValue('Second book unsaved');
  await expect(page.getByAltText('Selected cover preview')).toHaveCount(0);
});

test('invalid or oversized input is rejected before upload and the mobile editor stays usable', async ({ page }, testInfo) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const { writes } = await setup(page, { native: true });
  await page.getByLabel('Choose cover', { exact: true }).setInputFiles({ name: 'cover.svg', mimeType: 'image/svg+xml', buffer: Buffer.from('<svg/>') });
  await expect(page.getByRole('alert')).toContainText('Choose a JPEG, PNG, or WebP image.');
  await page.getByLabel('Choose cover', { exact: true }).setInputFiles({ name: 'huge.png', mimeType: 'image/png', buffer: Buffer.alloc(8 * 1024 * 1024 + 1) });
  await expect(page.getByRole('alert')).toContainText('8 MiB or smaller');
  await page.getByLabel('Choose cover', { exact: true }).setInputFiles(file);
  await expect(page.getByRole('alert')).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath('mobile-cover-editor.png') });
  await expect(page.getByRole('button', { name: 'Save Info', exact: true })).toBeInViewport();
  expect(writes).toHaveLength(0);
});

for (const native of [false, true]) for (const width of [390, 1440]) {
  test(`${native ? 'native' : 'web'} editor fields and actions stay separate and reachable at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await setup(page, { native });
    const bounds = await page.evaluate(() => ({
      fieldsBottom: document.querySelector('.metadata-edit-form')!.getBoundingClientRect().bottom,
      actionsTop: document.querySelector('.metadata-edit-actions')!.getBoundingClientRect().top
    }));
    expect(bounds.fieldsBottom).toBeLessThanOrEqual(bounds.actionsTop);
    const description = page.getByRole('textbox', { name: /^Description/ });
    await description.fill('Every field remains editable after scrolling.');
    await expect(description).toBeInViewport();
    await page.getByRole('button', { name: 'Save Info', exact: true }).scrollIntoViewIfNeeded();
    await expect(page.getByRole('button', { name: 'Save Info', exact: true })).toBeInViewport();
    // Both at the same moment: the sheet may still be sliding in.
    const save = await page.getByRole('button', { name: 'Save Info', exact: true }).elementHandle();
    const [resetBounds, saveBounds] = await page.getByRole('button', { name: 'Reset', exact: true })
      .evaluate((reset, other) => [reset.getBoundingClientRect().toJSON(), other!.getBoundingClientRect().toJSON()] as DOMRect[], save);
    expect(resetBounds.y).toBe(saveBounds.y);
    expect(resetBounds.x + resetBounds.width).toBeLessThan(saveBounds.x);
    await page.getByRole('button', { name: 'Close metadata editor', exact: true }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
  });
}
