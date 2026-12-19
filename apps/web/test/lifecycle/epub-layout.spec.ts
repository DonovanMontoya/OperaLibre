import { test, expect } from '@playwright/test';
import JSZip from 'jszip';
import { useViteServer } from './viteServer';

const site = useViteServer();

test('mixed EPUB pages preserve reading order, saved positions and publisher dimensions', async ({ page }) => {
  const zip = new JSZip();
  zip.file('META-INF/container.xml', '<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>');
  zip.file('OPS/book.opf', `<package><metadata><meta property="rendition:layout">pre-paginated</meta></metadata>
    <manifest>
      <item id="rtl" href="rtl.xhtml" media-type="application/xhtml+xml"/>
      <item id="vertical" href="vertical.xhtml" media-type="application/xhtml+xml"/>
      <item id="fixed" href="fixed.xhtml" media-type="application/xhtml+xml"/>
      <item id="pic" href="img/a&amp;b.png" media-type="image/png"/>
    </manifest>
    <spine page-progression-direction="rtl">
      <itemref idref="rtl" properties="rendition:layout-reflowable"/>
      <itemref idref="vertical" properties="rendition:layout-reflowable"/>
      <itemref idref="fixed"/><itemref idref="pic"/>
    </spine></package>`);
  zip.file('OPS/rtl.xhtml', `<html><body><p>${'مرحبا بالعالم '.repeat(400)}</p></body></html>`);
  zip.file('OPS/vertical.xhtml', `<html style="writing-mode:vertical-rl"><body><p>${'縦書きの本'.repeat(750)}</p></body></html>`);
  zip.file('OPS/fixed.xhtml', '<html><head><meta name="viewport" content="width=1200,height=1600"/></head><body><div style="width:1200px;height:1600px">Page</div></body></html>');
  zip.file('OPS/img/a&b.png', 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=', { base64: true });
  await page.goto(site.url + 'test/follow-along/reader.html');
  const result = await page.evaluate(async (bytes) => {
    const path = '/src/epub/index.ts';
    const { openEpub }: typeof import('../../src/epub/index.ts') = await import(path);
    const book = openEpub(new Uint8Array(bytes).buffer);
    const host = document.createElement('div');
    host.style.cssText = 'position:fixed;left:0;top:0;width:360px;height:600px';
    document.body.append(host);
    const reader = book.renderTo(host);
    reader.themes.register('test', { body: { padding: '0 5% !important' } });
    reader.themes.select('test');
    const chapters = [];
    for (const index of [0, 1]) {
      await reader.display(index);
      const contents = reader.getContents()[0];
      const first = contents.document.createRange();
      first.setStart(contents.document.querySelector('p')!.firstChild!, 0);
      first.setEnd(first.startContainer, 1);
      const startX = () => first.getBoundingClientRect().left + contents.window.frameElement!.getBoundingClientRect().left;
      const opening = startX();
      await reader.next();
      const next = startX();
      const saved = reader.currentLocation()!.start.cfi;
      await reader.prev();
      const previous = startX();
      await reader.display(2);
      await reader.display(saved);
      chapters.push({ opening, next, previous, page: reader.currentLocation()!.start.displayed.page });
    }
    await reader.display(2);
    const bounds = () => reader.getContents()[0].document.querySelector('div')!.getBoundingClientRect().toJSON();
    const portrait = bounds();
    reader.resize(600, 400);
    const landscape = bounds();
    await reader.next();
    const image = reader.getContents()[0].document.images[0];
    const bitmap = [reader.currentLocation()!.start.index, reader.currentLocation()!.start.displayed.total,
      image?.naturalWidth, image?.ownerDocument.body.innerText.length];
    reader.destroy();
    book.destroy();
    return { chapters, portrait, landscape, bitmap };
  }, Array.from(await zip.generateAsync({ type: 'uint8array' })));
  for (const chapter of result.chapters) {
    expect(chapter.opening).toBeGreaterThanOrEqual(0);
    expect(chapter.opening).toBeLessThan(360);
    expect(chapter.next).toBeGreaterThan(360);
    expect(chapter.previous).toBe(chapter.opening);
    expect(chapter.page).toBe(2);
  }
  expect(result.portrait).toMatchObject({ width: 360, height: 480, x: 0, y: 60 });
  expect(result.landscape).toMatchObject({ width: 300, height: 400, x: 150, y: 0 });
  expect(result.bitmap).toEqual([3, 1, 1, 0]);
});
