import { test, expect, type Page } from '@playwright/test';
import JSZip from 'jszip';
import { library } from '../performance/fixtures';
import { bar, holdAndSelect } from './readerPage';
import { useViteServer } from './viteServer';

const site = useViteServer();

async function ebook() {
  const zip = new JSZip();
  const files = [1, 2, 3].map((n) => `c${n}`);
  zip.file('mimetype', 'application/epub+zip');
  zip.file('META-INF/container.xml', '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>');
  zip.file('book.opf', `<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">fixture</dc:identifier><dc:title>Fixture</dc:title><dc:language>en</dc:language></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>${files.map((id) => `<item id="${id}" href="${id}.xhtml" media-type="application/xhtml+xml"/>`).join('')}</manifest><spine>${files.map((id) => `<itemref idref="${id}"/>`).join('')}</spine></package>`);
  zip.file('nav.xhtml', `<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Contents</title></head><body><nav epub:type="toc"><ol>${files.map((id, at) => `<li><a href="${id}.xhtml">Chapter ${at + 1}</a></li>`).join('')}</ol></nav></body></html>`);
  files.forEach((id, at) => zip.file(`${id}.xhtml`, `<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter ${at + 1}</title></head><body><h1>Chapter ${at + 1}</h1>${Array.from({ length: 30 }, (_, n) => `<p>Chapter ${at + 1}, paragraph ${n + 1}. The reader keeps this page while the narrator continues along the river. Returning to an earlier passage should always be possible.</p>`).join('')}</body></html>`));
  return zip.generateAsync({ type: 'nodebuffer' });
}

/** The opening words of a paragraph, where the reader would mark them. */
const marked = (bookId: string, chapter: number, paragraph: number, more: object = {}) => ({
  id: `${chapter}${String(paragraph).padStart(2, '0')}`.padStart(32, '0'), bookId, companionId: null,
  cfi: `epubcfi(/6/${chapter * 2}!/4/${paragraph * 2 + 2},/1:0,/1:23)`,
  text: `Chapter ${chapter}, paragraph ${paragraph}.`, chapter: `Chapter ${chapter}`, note: null,
  createdAt: '2026-10-01T00:00:00Z', updatedAt: '2026-10-01T00:00:00Z', ...more
});

async function setup(page: Page, answer: (bookId: string) => object[] | null, native = false) {
  const books = library(2);
  books[1].readingFile = { id: 'ebook', fileName: 'book.epub', extension: 'epub', contentType: 'application/epub+zip', url: '/book.epub' };
  const user = { id: 'reader', username: 'Reader', isAdmin: false, isOwner: false, allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
  const epub = await ebook();
  await page.addInitScript(() => {
    localStorage.setItem('operalibre.serverUrl', location.origin);
    localStorage.setItem('operalibre.clippingEnabled', '1');
  });
  await page.route(/\.epub(\?|$)/, (route) => route.fulfill({ contentType: 'application/epub+zip', body: epub }));
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname;
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') body = books;
    else if (path === '/api/me/libro') body = { connected: false, accounts: [], books: [], jobs: [] };
    else if (path === '/api/libation/status') body = { available: false, accounts: [], configured: false };
    else if (path.endsWith('/clips')) body = { clips: [], canExportAudio: false };
    else if (path.endsWith('/progress')) body = null;
    else if (path.endsWith('/highlights')) {
      const highlights = answer(path.split('/')[3]);
      if (!highlights) return route.abort('connectionfailed');
      body = { highlights };
    }
    else if (path.includes('/highlights/')) {
      const { editedAt, ...highlight } = route.request().postDataJSON();
      const [, , , bookId, , id] = path.split('/');
      body = { ...highlight, id, bookId, createdAt: editedAt, updatedAt: editedAt };
      answer(bookId)?.push(body as object);
    }
    await route.fulfill({ json: body });
  });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto(native ? `${site.url}test/duo-shell.html?platform=ios` : site.url);
  await page.getByRole('button', { name: 'List view', exact: true }).waitFor({ state: 'attached' });
  const openLibrary = page.getByRole('button', { name: 'Open library', exact: true });
  if (await openLibrary.isVisible()) await openLibrary.click();
  await page.getByRole('button', { name: 'List view', exact: true }).click();
  await expect(page.locator('.book-row')).toHaveCount(2);
  return books;
}

const tab = (page: Page) => page.getByRole('tab', { name: 'Highlights', exact: true });
const list = (page: Page) => page.locator('.book-highlights');
/** Whether the paragraph's first words are on the page the reader shows. */
const onPage = (page: Page, text: string) => page.evaluate((text) => {
  const stage = document.querySelector('.epub-stage')?.getBoundingClientRect();
  const frame = document.querySelector<HTMLIFrameElement>('.epub-stage iframe');
  const paragraph = Array.from(frame?.contentDocument?.querySelectorAll('p') ?? []).find((p) => p.textContent?.startsWith(text));
  if (!stage || !frame || !paragraph) return false;
  const x = frame.getBoundingClientRect().left + paragraph.getClientRects()[0].left;
  return x >= stage.left && x < stage.right;
}, text);

for (const [name, width, native] of [['phone app', 390, true], ['phone browser', 320, false], ['desktop', 1280, false]] as const) {
  test(`${name}: the book page lists its highlights and opens the reader at one`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 });
    await setup(page, (bookId) => [
      marked(bookId, 3, 12, { note: 'Ask about this one.' }), marked(bookId, 2, 20), marked(bookId, 2, 4)
    ], native);
    await page.locator('.book-row').nth(1).click();
    await tab(page).click();
    await expect(list(page).getByRole('button')).toHaveText([
      'Chapter 2, paragraph 4.', 'Chapter 2, paragraph 20.', 'Chapter 3, paragraph 12.Ask about this one.'
    ]);
    await expect(list(page).getByRole('heading')).toHaveText(['Chapter 2', 'Chapter 3']);
    for (const entry of await page.getByRole('tab').all()) {
      const box = (await entry.boundingBox())!;
      expect(box.x + box.width).toBeLessThanOrEqual(width);
    }
    await list(page).getByRole('button').nth(1).click();
    await expect.poll(() => onPage(page, 'Chapter 2, paragraph 20.')).toBe(true);
    // allow-sleep: the reader checks its opening page again for a few seconds
    await page.waitForTimeout(3000);
    expect(await onPage(page, 'Chapter 2, paragraph 20.')).toBe(true);
  });
}

test('a book with no ebook has no highlights tab, and an unreachable server is not called empty', async ({ page }) => {
  await setup(page, () => null);
  await page.locator('.book-row').nth(0).click();
  await expect(page.getByRole('tab', { name: 'Clips', exact: true })).toBeVisible();
  await expect(tab(page)).toHaveCount(0);
  await page.locator('.book-row').nth(1).click();
  await tab(page).click();
  await expect(page.getByText('No highlights on this device')).toBeVisible();
});

test('a highlight made in the reader is listed once it closes, and picking one leaves a way back', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const kept: object[] = [];
  const books = await setup(page, () => kept, true);
  await page.locator('.book-row').nth(1).click();
  await tab(page).click();
  await expect(page.getByText('No highlights yet')).toBeVisible();

  await page.getByRole('button', { name: /^Open read along/ }).click();
  await expect.poll(() => onPage(page, 'Chapter 1, paragraph 1.')).toBe(true);
  await holdAndSelect(page, 1, 'reader keeps');
  await bar(page, 'Highlight').click();
  await expect.poll(() => kept.length).toBe(1);
  kept.push(marked(books[1].id, 2, 20));
  await page.getByRole('button', { name: 'Close the reader' }).click();
  await expect(list(page).getByRole('button')).toHaveText(['reader keeps', 'Chapter 2, paragraph 20.']);

  await list(page).getByRole('button').nth(1).click();
  await expect.poll(() => onPage(page, 'Chapter 2, paragraph 20.')).toBe(true);
  await page.getByRole('button', { name: 'Appearance and sync', exact: true }).click();
  await page.getByRole('button', { name: 'Return to previous reading place' }).click();
  await expect.poll(() => onPage(page, 'Chapter 1, paragraph 1.')).toBe(true);
});
