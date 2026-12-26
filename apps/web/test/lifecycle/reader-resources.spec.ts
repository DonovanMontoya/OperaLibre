import { test, expect } from '@playwright/test';
import { useViteServer } from './viteServer';
import type { EpubBook as Book, EpubSection as Section } from '../../src/epub/index.ts';
import type { Chapter, SyncMap } from '../../src/types';

type InspectionFixture = { createInspectionBook(): Promise<Book>; chapters: Chapter[]; map: SyncMap };

const site = useViteServer();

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
      book.readSectionHtml = async (section) => {
        reads.set(section.href, (reads.get(section.href) ?? 0) + 1);
        return read(section);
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
