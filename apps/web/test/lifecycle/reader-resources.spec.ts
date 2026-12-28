import { createServer } from 'node:http';
import { test, expect, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import type { EpubBook as Book, EpubSection as Section } from '../../src/epub/index.ts';
import type { Chapter, SyncMap } from '../../src/types';

type InspectionFixture = { createInspectionBook(): Promise<Book>; chapters: Chapter[]; map: SyncMap };

declare global {
  interface Window {
    forgetReaderResourceAccount(): Promise<void>;
  }
}

const site = useViteServer();

for (const otherTab of [false, true]) {
  test(`a sync map arriving after sign-out in ${otherTab ? "another tab" : "this tab"} is not kept`, async ({ page, context }) => {
    const url = `${site.url}test/reader-catch-up.html`;
    const accountKey = 'reader-resource-test-account';
    if (otherTab) {
      const secondPage = await context.newPage();
      await secondPage.goto(url);
      await page.exposeFunction('forgetReaderResourceAccount', () =>
        secondPage.evaluate(key => localStorage.removeItem(key), accountKey));
    }
    await page.goto(url);
    const written = await page.evaluate(async ({ accountKey, otherTab }) => {
      const modulePath = '/src/api.ts';
      const api: typeof import('../../src/api') = await import(modulePath);
      const writes: string[] = [];
      localStorage.setItem(accountKey, 'owner');
      api.setResponseSnapshotStore({
        keyFor: path => localStorage.getItem(accountKey) ? path : null,
        load: async () => null,
        save: async key => { writes.push(key); },
        remove: async () => {},
        forget: async () => {}
      });
      let send!: (response: Response) => void;
      const reply = new Promise<Response>(resolve => { send = resolve; });
      let started!: () => void;
      const fetching = new Promise<void>(resolve => { started = resolve; });
      window.fetch = () => {
        started();
        return reply;
      };
      const map = api.getSyncMapToRead('first-book');
      await fetching;
      if (otherTab) {
        await window.forgetReaderResourceAccount();
      } else {
        api.forgetAllSignIns();
      }
      send(Response.json({ fragments: [] }, { headers: { ETag: '"map"' } }));
      await map;
      return writes;
    }, { accountKey, otherTab });
    expect(written).toEqual([]);
  });
}

for (const inline of [false, true]) {
  test(`illustration inspection leaves the real EPUB cache untouched and preserves CFIs (inline: ${inline})`, async ({ page }) => {
    await page.goto(`${site.url}test/follow-along/reader.html${inline ? '?inline' : ''}`);
    await expect(page.locator('.epub-loading')).toHaveCount(0);
    const result = await page.evaluate(async () => {
      const fixturePath = '/test/follow-along/reader.tsx';
      const inspectionPath = '/src/readerIllustrationGaps.ts';
      const fixture: InspectionFixture = await import(fixturePath);
      const { findIllustrationGaps }: typeof import('../../src/readerIllustrationGaps') = await import(inspectionPath);
      const book = await fixture.createInspectionBook();
      const reads = new Map<string, number>();
      const read = book.readSectionHtml.bind(book);
      book.readSectionHtml = async (section, signal) => {
        reads.set(section.href, (reads.get(section.href) ?? 0) + 1);
        return read(section, signal);
      };
      try {
        const gaps = await findIllustrationGaps(book, fixture.map.fragments, fixture.chapters);
        const mostReads = Math.max(...reads.values());
        let retained = 0;
        book.spine.each((section: Section) => { if (section.document) retained++; });
        const targets: string[] = [];
        for (const gap of gaps) {
          if (!gap.cfi) continue;
          const range = await book.getRange(gap.cfi);
          const node = range.startContainer;
          targets.push(node instanceof Element ? node.localName : '#text');
        }
        // Inspection must also leave documents already owned by the renderer alone.
        const section = book.spine.get('c1.xhtml')!;
        await section.load(book.load.bind(book));
        const held = section.document;
        const again = await findIllustrationGaps(book, fixture.map.fragments, fixture.chapters);
        return { mostReads, retained, targets, gaps, again, preserved: held === section.document };
      } finally { book.destroy(); }
    });
    expect(result.mostReads).toBe(1);
    expect(result.retained).toBe(0);
    if (inline) expect(result.targets).toEqual(['svg', 'svg', 'svg']);
    expect(result.again).toEqual(result.gaps);
    expect(result.preserved).toBe(true);
    expect(result.gaps).toHaveLength(inline ? 3 : 2);
  });
}

test('an aborted illustration scan stops after its in-flight read without populating the EPUB cache', async ({ page }) => {
  await page.goto(`${site.url}test/follow-along/reader.html`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  const result = await page.evaluate(async () => {
    const fixturePath = '/test/follow-along/reader.tsx';
    const inspectionPath = '/src/readerIllustrationGaps.ts';
    const fixture: InspectionFixture = await import(fixturePath);
    const { findIllustrationGaps }: typeof import('../../src/readerIllustrationGaps') = await import(inspectionPath);
    const book = await fixture.createInspectionBook();
    const controller = new AbortController();
    const read = book.readSectionHtml.bind(book);
    let reads = 0;
    book.readSectionHtml = async (section) => {
      reads++;
      controller.abort();
      return read(section);
    };
    try {
      await findIllustrationGaps(book, fixture.map.fragments, fixture.chapters, controller.signal);
      return { reads, aborted: false, retained: -1 };
    } catch (error) {
      let retained = 0;
      book.spine.each((section: Section) => { if (section.document) retained++; });
      return { reads, aborted: error instanceof DOMException && error.name === 'AbortError', retained };
    } finally { book.destroy(); }
  });
  expect(result).toEqual({ reads: 1, aborted: true, retained: 0 });
});

test('a streamed image that failed before frame load recovers from the cached book', async ({ page }) => {
  let failedImage = false;
  await page.route('**/api/books/fixture/companions/ebook/entries/**', route => {
    if (route.request().method() === 'HEAD') return route.abort();
    const path = new URL(route.request().url()).pathname;
    if (path.endsWith('/container.xml')) return route.fulfill({ body: '<container><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>' });
    if (path.endsWith('/book.opf')) return route.fulfill({ body: '<package><manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/><item id="own" href="own.png" media-type="image/png"/></manifest><spine><itemref idref="c1"/></spine></package>' });
    if (path.endsWith('/c1.xhtml')) return route.fulfill({ body: '<html><head></head><body><img src="own.png" id="own"/></body></html>' });
    if (path.endsWith('/own.png')) failedImage = true;
    return route.abort();
  });
  await page.goto(site.url + 'test/reader-catch-up.html?streaming');
  const image = page.frameLocator('.epub-stage iframe').locator('#own');
  await expect(image).toHaveAttribute('src', /^blob:/);
  await expect(image).toHaveJSProperty('naturalWidth', 1);
  expect(failedImage).toBe(true);
});

test('stored text ordinals survive inline elements and comments', async ({ page }) => {
  await page.goto(site.url + 'test/reader-catch-up.html');
  const result = await page.evaluate(async () => {
    const modulePath = '/src/epub/cfi.ts';
    const { rangeFromCfi, cfiFromRange }: typeof import('../../src/epub/cfi') = await import(modulePath);
    const doc = new DOMParser().parseFromString('<p><em>First</em> tail<!-- split -->more</p>', 'text/html');
    return [1, 3].map(step => {
      const cfi = `epubcfi(/6/2[c1]!/4/2/${step}:2)`;
      const range = rangeFromCfi(cfi, doc)!;
      return [range.startContainer.textContent, range.startOffset, cfiFromRange(range, '/6/2[c1]') === cfi];
    });
  });
  expect(result).toEqual([[' tail', 2, true], ['more', 2, true]]);
});

/** Serves the follow-along book the way a real server does, one chapter at a time, and lets a test break the connection. */
async function streamedFollowBook(page: Page, answer: (chapter: string) => 'serve' | 'drop' | 'hang') {
  const chapters: string[] = [];
  await page.route('**/api/books/fixture/companions/ebook/entries/**', async (route) => {
    const path = new URL(route.request().url()).pathname.split('/entries/')[1];
    if (/^c\d\.xhtml$/.test(path)) chapters.push(path);
    if (path === 'META-INF/container.xml') return route.fulfill({ body: '<container><rootfiles><rootfile full-path="book.opf"/></rootfiles></container>' });
    if (path === 'book.opf') return route.fulfill({ body: `<package><manifest>${[1, 2, 3].map(n => `<item id="c${n}" href="c${n}.xhtml" media-type="application/xhtml+xml"/>`).join('')}</manifest><spine>${[1, 2, 3].map(n => `<itemref idref="c${n}"/>`).join('')}</spine></package>` });
    const decision = answer(path);
    if (decision === 'drop') return route.abort('connectionreset');
    if (decision === 'hang') return;
    const n = path[1];
    return route.fulfill({ contentType: 'application/xhtml+xml', body: `<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Chapter ${n}</title></head><body><h1>Chapter ${n}</h1>${Array.from({ length: 30 }, (_, i) => `<p>Chapter ${n}, paragraph ${i + 1}. The reader keeps this page.</p>`).join('')}</body></html>` });
  });
  await page.addInitScript(() => localStorage.setItem('operalibre.readerFollow', '1'));
  await page.goto(`${site.url}test/reader-catch-up.html?streaming&nocache&narration`);
  return chapters;
}
const narrationAt = (page: Page, seconds: number) => page.getByLabel('Narration position').fill(String(seconds));

test('following reaches the narrated chapter after the connection returns', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (error) => errors.push(error.message));
  let offline = false;
  await streamedFollowBook(page, (chapter) => offline && chapter !== 'c1.xhtml' ? 'drop' : 'serve');
  await narrationAt(page, 1);
  await expect(page.locator('.readalong-highlight').first()).toBeVisible();
  offline = true;
  const refused = page.waitForEvent('requestfailed', (request) => request.url().endsWith('/c2.xhtml'));
  await narrationAt(page, 41);
  await refused;
  // The page the listener had stays up during the outage.
  await expect(page.frameLocator('.epub-stage iframe').locator('h1')).toHaveText('Chapter 1');
  offline = false;
  await expect(page.frameLocator('.epub-stage iframe').locator('h1')).toHaveText('Chapter 2');
  await expect(page.locator('.readalong-highlight').first()).toBeVisible();
  expect(errors).toEqual([]);
});

test('a page turned by hand is kept when a chapter that failed to load becomes available', async ({ page }) => {
  let offline = false;
  const chapters = await streamedFollowBook(page, (chapter) => offline && chapter !== 'c1.xhtml' ? 'drop' : 'serve');
  await narrationAt(page, 1);
  await expect(page.locator('.readalong-highlight').first()).toBeVisible();
  offline = true;
  const refused = page.waitForEvent('requestfailed', (request) => request.url().endsWith('/c2.xhtml'));
  await narrationAt(page, 41);
  await refused;
  await page.getByRole('button', { name: 'Next page' }).click();
  offline = false;
  const asked = chapters.length;
  await page.waitForTimeout(2500); // allow-sleep: proves the retry, due after one second, does not happen
  await expect(page.frameLocator('.epub-stage iframe').locator('h1')).toHaveText('Chapter 1');
  expect(chapters.length).toBe(asked);
});

test('a chapter is only called picture-free when its parsed document holds no picture', async ({ page }) => {
  await page.goto(`${site.url}test/reader-catch-up.html`);
  const result = await page.evaluate(async () => {
    const modulePath = '/src/readerIllustrationGaps.ts';
    const { MAY_HOLD_PICTURE }: typeof import('../../src/readerIllustrationGaps') = await import(modulePath);
    const pieces = ['<img src="x"/>', '<ImG>', '<image/>', '<IMG\n>', '<s:svg xmlns:s="http://www.w3.org/2000/svg"><s:image/></s:svg>',
      '<é.x-1:img xmlns:é.x-1="u"/>', '<svg xmlns="http://www.w3.org/2000/svg"></svg>', '&pic;', '&#60;img/>', '&lt;img&gt;', '<![CDATA[', ']]>', '<!--', '-->', '--!>',
      '<', '</', '>', '/>', '"', ' ', 'img', 'svg', '<p>', '</p>', '<b', '<script>', '</script>', '<title>', '</title>', '<template>', '<table>', '<math>', '<imagex/>', 'prose'];
    const doctypes = ['', '', '<!DOCTYPE html>', '<!DOCTYPE html [<!ENTITY pic "<img/>">]>', '<!DOCTYPE html [<!ENTITY pic "&#60;&#105;mg/>">]>'];
    // A fixed seed, so a failure repeats.
    let seed = 20261226;
    const pick = <T,>(list: T[]) => { seed = (seed * 1103515245 + 12345) & 0x7fffffff; return list[Math.floor(seed / 0x80000000 * list.length)]; };
    const missed: string[] = [];
    let pictures = 0, free = 0;
    for (let run = 0; run < 20_000; run += 1) {
      const body = Array.from({ length: 1 + run % 9 }, () => pick(pieces)).join('');
      const html = `${pick(doctypes)}<html xmlns="http://www.w3.org/1999/xhtml"><body>${body}</body></html>`;
      const holds = (['application/xhtml+xml', 'text/html'] as const).some((type) => {
        const parsed = new DOMParser().parseFromString(html, type);
        return Array.from(parsed.getElementsByTagName('*')).some((element) => /^(img|svg|image)$/i.test(element.localName));
      });
      if (holds) pictures += 1;
      if (!MAY_HOLD_PICTURE.test(html)) { free += 1; if (holds) missed.push(html); }
    }
    return { missed, pictures, free };
  });
  expect(result.missed).toEqual([]);
  expect(result.pictures).toBeGreaterThan(1000);
  expect(result.free).toBeGreaterThan(1000);
});

test('stored EPUB chapters are each revalidated, and a replacement EPUB never shows an old chapter', async ({ page }) => {
  // A real server on another origin, so the browser's own cache answers as it does for the phone apps.
  let archive = 'a1-b1';
  let asked: string[] = [];
  const allowedOrigin = new URL(site.url).origin;
  const books = createServer((request, response) => {
    let entry: string;
    switch ((request.url ?? '').split('/entries/')[1]) {
      case 'META-INF/container.xml': entry = 'META-INF/container.xml'; break;
      case 'one.xhtml': entry = 'one.xhtml'; break;
      case 'two.xhtml': entry = 'two.xhtml'; break;
      default:
        response.writeHead(404);
        response.end();
        return;
    }
    const etag = `"${archive}-c0de-20"`;
    const unchanged = request.headers['if-none-match'] === etag;
    asked.push(`${unchanged ? 304 : 200} ${entry}`);
    response.writeHead(unchanged ? 304 : 200, {
      ETag: etag, 'Cache-Control': 'private, no-cache', 'Content-Type': 'application/xhtml+xml',
      'Access-Control-Allow-Origin': allowedOrigin, 'Access-Control-Allow-Credentials': 'true',
      'Access-Control-Expose-Headers': 'ETag', Vary: 'Origin'
    });
    response.end(unchanged ? undefined : `${entry} of ${archive}`);
  });
  await new Promise<void>(resolve => books.listen(0, '127.0.0.1', resolve));
  try {
    const address = books.address();
    if (!address || typeof address === 'string') throw new Error('Expected a port');
    await page.goto(`${site.url}test/reader-catch-up.html`);
    const read = async () => {
      asked = [];
      return page.evaluate(async source => {
        const module: typeof import('../../src/streamingEpub') = await import(/* @vite-ignore */ `${location.origin}/src/streamingEpub.ts`);
        const book = (await module.prepareStreamingEpub(source, new AbortController().signal))!;
        return Promise.all(['/one.xhtml', '/two.xhtml'].map(path => book.getText(path)));
      }, `http://127.0.0.1:${address.port}/api/books/one/companions/two`);
    };
    expect(await read()).toEqual(['one.xhtml of a1-b1', 'two.xhtml of a1-b1']);
    expect(asked.length).toBe(3);
    await page.reload();
    expect(await read()).toEqual(['one.xhtml of a1-b1', 'two.xhtml of a1-b1']);
    expect(asked.sort()).toEqual(['304 META-INF/container.xml', '304 one.xhtml', '304 two.xhtml']);
    archive = 'a1-b2';
    await page.reload();
    expect(await read()).toEqual(['one.xhtml of a1-b2', 'two.xhtml of a1-b2']);
  } finally {
    books.closeAllConnections();
    await new Promise(resolve => books.close(resolve));
  }
});
