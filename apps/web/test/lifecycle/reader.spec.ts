import { test, expect, type Page } from '@playwright/test';
import { createServer as createHttpServer } from 'node:http';
import type { AddressInfo, Socket } from 'node:net';
import { useViteServer } from './viteServer';

// State the restore race test keeps on the reader debug hook.
declare global {
  interface OperaLibreReaderDebug {
    followLocationSkipped?: boolean;
    followArrived?: boolean;
    releaseRestore?: () => void;
  }
}

const site = useViteServer();

async function openReader(page: Page, narration = false) {
  if (narration) {
    await page.addInitScript(() => localStorage.setItem('operalibre.readerFollow', '1'));
  }
  await page.goto(`${site.url}test/reader-catch-up.html${narration ? '?narration' : ''}`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  await expect(page.locator('.epub-error')).toHaveCount(0);
}

const annotations = (page: Page) => page.evaluate(() =>
  Object.values(window.__operalibreReader!.rendition.annotations._annotations).map(value => value.cfiRange));

const place = (page: Page) => page.evaluate(() =>
  window.__operalibreReader?.rendition.currentLocation()?.start?.cfi);

for (const nestedToc of [false, true]) {
  test(`the immersive contents sheet navigates to the selected chapter (nested contents: ${nestedToc})`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.addInitScript(() => {
      if (window === window.top) localStorage.setItem('operalibre.readerFollow', '1');
    });
    await page.goto(`${site.url}test/reader-catch-up.html?immersive&narration${nestedToc ? "&nested-toc" : ""}`);
    await expect(page.frameLocator('.epub-stage iframe').locator('h1')).toHaveText('Chapter 1');
    await expect.poll(() => annotations(page)).toHaveLength(1);
    // A toolbar or viewport change can resize the page while the chapter
    // jump is queued. The old chapter must not remain the saved anchor.
    await page.evaluate(() => {
      const rendition = window.__operalibreReader!.rendition;
      const display = rendition.display.bind(rendition);
      rendition.display = async (target) => {
        if (target === 'c2.xhtml#start') {
          rendition.display = display;
          document.querySelector<HTMLElement>('.epub-stage')!.style.height = '400px';
          await new Promise(requestAnimationFrame);
          await new Promise(requestAnimationFrame);
        }
        return display(target);
      };
    });
    for (const chapter of [2, 3, 1, 2]) {
      await page.getByRole('button', { name: 'Contents', exact: true }).click();
      await page.locator('.epub-sheet').getByRole('button', { name: `Chapter ${chapter}`, exact: true }).click();
      await expect(page.locator('.epub-sheet')).toHaveCount(0);
      await expect(page.frameLocator('.epub-stage iframe').locator('h1')).toHaveText(`Chapter ${chapter}`);
      await expect(page.frameLocator('.epub-stage iframe').locator('h1')).toBeVisible();
      await expect.poll(() => page.evaluate(() =>
        window.__operalibreReader!.rendition.location?.start?.href)).toBe(`c${chapter}.xhtml`);
      await expect.poll(() => page.evaluate(() =>
        localStorage.getItem('operalibre.reader.catch-up-fixture.fixture.location'))).toBe(await place(page));
      await expect(page.getByRole('button', { name: 'Follow narration', exact: true })).toHaveAttribute('aria-pressed', 'false');
    }
    const selected = await place(page);
    await page.getByRole('button', { name: 'Close the reader', exact: true }).click();
    await page.getByRole('button', { name: 'Open ebook', exact: true }).click();
    await expect(page.frameLocator('.epub-stage iframe').locator('h1')).toHaveText('Chapter 2');
    await expect.poll(() => place(page)).toBe(selected);
  });
}

test('a resize before the first page reports its location lays the page out again', async ({ page }) => {
  // epub.js reports the first location a frame after the page is shown. Hold
  // that report back and narrow the reader in the gap, as a fold, rotation
  // or late toolbar row can.
  await page.addInitScript(() => {
    let reader: OperaLibreReaderDebug | undefined;
    Object.defineProperty(window, '__operalibreReader', {
      configurable: true,
      get: () => reader,
      set(value: OperaLibreReaderDebug) {
        reader = value;
        const report = value.rendition.reportLocation.bind(value.rendition);
        let first = true;
        value.rendition.reportLocation = () => {
          if (!first) return report();
          first = false;
          // Report only after epub.js has handled the narrower stage, and so
          // after the reader's own resize handler has run.
          const resized = new Promise<void>(resolve => value.rendition.once('resized', resolve));
          document.getElementById('root')!.style.width = '900px';
          return resized.then(report);
        };
      }
    });
  });
  await page.goto(`${site.url}test/reader-catch-up.html`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect.poll(() => page.evaluate(() =>
    window.__operalibreReader!.rendition.currentLocation()?.start?.href)).toContain('c1.xhtml');
  await expect(page.frameLocator('.epub-stage iframe').locator('p').first()).toBeVisible();
});

test('Focus preserves the EPUB host and rendition through resizing and returning inline', async ({ page }) => {
  await openReader(page);
  const stage = await page.locator('.epub-stage').elementHandle();
  const rendition = await page.evaluateHandle(() => window.__operalibreReader!.rendition);
  for (const focus of [true, false, true, false]) {
    await page.getByRole('button', { name: focus ? 'Open reader focus mode' : 'Close the reader', exact: true }).click();
    expect(await stage!.evaluate(element => element === document.querySelector('.epub-stage'))).toBe(true);
    expect(await rendition.evaluate(value => value === window.__operalibreReader!.rendition)).toBe(true);
    await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
    await page.setViewportSize(focus ? { width: 1000, height: 700 } : { width: 1440, height: 900 });
    await expect.poll(() => page.evaluate(() => {
      const stage = document.querySelector('.epub-stage')!.getBoundingClientRect();
      const container = window.__operalibreReader!.rendition.manager!.container.getBoundingClientRect();
      return Math.abs(stage.width - container.width) + Math.abs(stage.height - container.height);
    })).toBeLessThan(3);
  }
  // The viewport has resized, but epub.js may still be calculating its new
  // location. Wait for that location before comparing the next page turn.
  await expect.poll(() => place(page)).toBeTruthy();
  const before = await place(page);
  await page.getByRole('button', { name: 'Next page', exact: true }).click();
  await expect.poll(async () => (await place(page)) ?? before).not.toBe(before);
});

test('a book without a sentence map offers no Follow control', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('operalibre.readerFollow', '1'));
  await page.goto(`${site.url}test/reader-catch-up.html`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.getByRole('button', { name: /follow/i })).toHaveCount(0);
});

test('Follow starts off and keeps the reader choice on reopening', async ({ page }) => {
  await page.goto(`${site.url}test/reader-catch-up.html?narration`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Follow narration', exact: true })).toHaveAttribute('aria-pressed', 'false');
  await expect.poll(() => annotations(page)).toHaveLength(0);

  await page.getByRole('button', { name: 'Follow narration', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Stop following narration', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('button', { name: 'Close ebook', exact: true }).click();
  await page.getByRole('button', { name: 'Open ebook', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Stop following narration', exact: true })).toHaveAttribute('aria-pressed', 'true');

  await page.getByRole('button', { name: 'Stop following narration', exact: true }).click();
  await page.getByRole('button', { name: 'Close ebook', exact: true }).click();
  await page.getByRole('button', { name: 'Open ebook', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Follow narration', exact: true })).toHaveAttribute('aria-pressed', 'false');
});

for (const timing of ['before the follow location', 'after the follow location'] as const) {
  test(`a restore finishing ${timing} cannot strand narration`, async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 600 });
    await openReader(page, true);
    await expect.poll(() => annotations(page)).toHaveLength(1);
    const initial = await place(page);
    await page.evaluate(timing => {
      const reader = window.__operalibreReader!;
      const rendition = reader.rendition;
      const saved = rendition.currentLocation()!.start.cfi;
      if (timing === 'before the follow location') {
        const report = rendition.reportLocation.bind(rendition);
        let skipped = false;
        rendition.reportLocation = () => {
          if (!skipped && rendition.currentLocation()?.start?.cfi !== saved) {
            // A location report runs on the next animation frame. Simulate the
            // stale restore replacing the page before that first report runs.
            skipped = true;
            reader.followLocationSkipped = true;
            return Promise.resolve();
          }
          return report();
        };
      }
      rendition.on('relocated', (location: { start?: { cfi?: string } }) => {
        if (location.start?.cfi !== saved) reader.followArrived = true;
      });
      const manager = rendition.manager!;
      const display = manager.display.bind(manager);
      let held = false;
      manager.display = (section, target) => {
        if (!held && target === saved) {
          held = true;
          // epub.js releases the rendition queue when the next display starts,
          // even though this manager operation (e.g. waiting on assets) is still
          // in flight. Let it finish after the narrated page has already landed.
          return new Promise<void>(resolve => { reader.releaseRestore = () => resolve(display(section, target)); });
        }
        return display(section, target);
      };
      void rendition.display(saved);
    }, timing);
    await expect.poll(() => page.evaluate(() => !!window.__operalibreReader?.releaseRestore)).toBe(true);
    await page.getByLabel('Narration position').fill('51');
    await expect.poll(place.bind(null, page)).not.toBe(initial);
    await expect.poll(() => page.evaluate(timing => {
      const reader = window.__operalibreReader!;
      return !!(timing === 'before the follow location' ? reader.followLocationSkipped : reader.followArrived);
    }, timing)).toBe(true);
    const narrated = await place(page);
    await page.evaluate(async () => {
      const reader = window.__operalibreReader!;
      reader.releaseRestore!();
      await reader.rendition.q.enqueue(() => undefined);
      await reader.rendition.q.enqueue(() => undefined);
    });
    await expect.poll(() => place(page)).toBe(narrated);
    await expect.poll(() => annotations(page)).toHaveLength(1);
    await page.getByRole('button', { name: 'Previous page', exact: true }).click();
    await expect.poll(() => place(page)).not.toBe(narrated);
    const manual = await place(page);
    await page.getByLabel('Narration position').fill('52');
    await expect.poll(() => annotations(page)).toHaveLength(0);
    expect(await place(page)).toBe(manual);
  });
}

for (const failure of ['missing sentence', 'CFI conversion'] as const) {
  test(`${failure} clears the previous narration mark and cannot revive it on updates or relayout`, async ({ page }) => {
    await openReader(page, true);
    await expect.poll(() => annotations(page)).toHaveLength(1);
    const original = await annotations(page);
    if (failure === 'CFI conversion') {
      await page.evaluate(() => {
        const contents = window.__operalibreReader!.rendition.getContents()[0];
        const original = contents.cfiFromRange;
        contents.cfiFromRange = function(range) {
          contents.cfiFromRange = original;
          throw new Error(`Fixture CFI failure: ${range.toString()}`);
        };
      });
    }
    const failedPosition = failure === 'missing sentence' ? 11 : 21;
    await page.getByLabel('Narration position').fill(String(failedPosition));
    await expect.poll(() => annotations(page)).toHaveLength(0);
    await expect(page.locator('.readalong-highlight')).toHaveCount(0);
    const failedPlace = await place(page);
    await page.getByLabel('Narration position').fill(String(failedPosition + 1));
    expect(await place(page)).toBe(failedPlace);
    await page.getByRole('button', { name: /^Appearance/ }).click();
    await page.getByRole('button', { name: 'sepia', exact: true }).click();
    await page.keyboard.press('Escape');
    await page.setViewportSize({ width: 1100, height: 750 });
    await expect.poll(() => annotations(page)).toHaveLength(0);
    await page.getByLabel('Narration position').fill(String(failedPosition + 2));
    expect(await annotations(page)).toEqual([]);
    if (failure === 'missing sentence') {
      await page.getByLabel('Narration position').fill('21');
      await expect.poll(() => annotations(page)).toHaveLength(1);
      expect(await annotations(page)).not.toEqual(original);
    }
    expect(failedPlace).toBeTruthy();
    await page.getByLabel('Narration position').fill('31');
    await expect.poll(() => page.evaluate(() =>
      window.__operalibreReader!.rendition.currentLocation()?.start?.href)).toContain('c2.xhtml');
    await expect.poll(() => annotations(page)).toHaveLength(0);
    await page.getByLabel('Narration position').fill('41');
    await expect.poll(() => annotations(page)).toHaveLength(1);
    await page.getByRole('button', { name: 'Stop following narration', exact: true }).click();
    await expect.poll(() => annotations(page)).toHaveLength(0);
  });
}

test('immersive reading keeps place controls in the sheet and returns to the saved page quietly', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`${site.url}test/reader-catch-up.html?immersive`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect.poll(() => place(page)).toBeTruthy();
  const saved = await place(page);
  await expect(page.locator('.epub-reader > .epub-catch-up')).toHaveCount(0);
  await expect(page.getByRole('button', { name: /Go to listening chapter/ })).toHaveCount(0);

  await page.getByRole('button', { name: 'Appearance and sync', exact: true }).click();
  const sheet = page.getByRole('dialog', { name: 'Appearance and sync' });
  await sheet.getByRole('button', { name: /Go to listening chapter/ }).click();
  await expect.poll(() => page.evaluate(() =>
    window.__operalibreReader!.rendition.currentLocation()?.start?.href)).toContain('c2.xhtml');
  await sheet.getByRole('button', { name: 'Return to previous reading place', exact: true }).click();
  await expect.poll(() => place(page)).toBe(saved);
  await expect(sheet.getByRole('status')).toHaveCount(0);

  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  await expect(page.locator('.epub-reader > .epub-catch-up')).toHaveCount(0);
  await expect(page.getByText('Returned to your previous reading place.')).toHaveCount(0);
});

for (const markup of ['standard', 'mixed-case', 'cdata', 'comment', 'processing-instruction']) {
  test(`a book that references another host loads only what it carries itself (${markup})`, async ({ page }) => {
    const requests: string[] = [];
    let connections = 0;
    const sockets = new Set<Socket>();
    const tracker = createHttpServer((request, response) => {
      requests.push(request.url!);
      response.setHeader('access-control-allow-origin', '*');
      response.end();
    });
    tracker.on('connection', socket => {
      connections += 1;
      sockets.add(socket);
      socket.on('close', () => sockets.delete(socket));
    });
    await new Promise<void>(resolve => tracker.listen(0, '127.0.0.1', resolve));
    try {
      const origin = `http://127.0.0.1:${(tracker.address() as AddressInfo).port}`;
      await page.goto(`${site.url}test/reader-catch-up.html?tracker=${encodeURIComponent(origin)}&trackerMarkup=${markup}`);
      await expect(page.locator('.epub-loading')).toHaveCount(0);
      await expect(page.locator('.epub-error')).toHaveCount(0);
      const chapter = page.frameLocator('.epub-stage iframe');
      // The book's own image and stylesheet arrive, so the page has finished
      // asking for everything it references.
      await expect.poll(() => chapter.locator('#own').evaluate((image: HTMLImageElement) => image.naturalWidth)).toBe(1);
      await expect(chapter.locator('h1')).toHaveCSS('text-decoration-line', 'underline');
      await chapter.locator('body').evaluate(() => document.fonts.ready.then(() => undefined));
      await expect(chapter.locator('p').first()).toBeVisible();
      await expect(chapter.locator('link[rel~="preconnect"], link[rel~="dns-prefetch"], link[rel~="prefetch"]')).toHaveCount(0);
      expect(connections).toBe(0);
      // A request the test makes itself proves the listener was reachable.
      await page.evaluate(target => fetch(`${target}/reachable`).then(() => undefined), origin);
      expect(requests).toEqual(['/reachable']);
    } finally {
      sockets.forEach(socket => socket.destroy());
      await new Promise(resolve => tracker.close(resolve));
    }
  });
}

test('external links cannot navigate away from the mounted chapter', async ({ page }) => {
  await openReader(page);
  const body = page.frameLocator('.epub-stage iframe').locator('body');
  const blocked = await body.evaluate(element => {
    const link = element.ownerDocument.createElement('a');
    link.href = 'https://example.invalid/other';
    element.appendChild(link);
    const event = new MouseEvent('click', { bubbles: true, cancelable: true });
    link.dispatchEvent(event);
    return event.defaultPrevented;
  });
  expect(blocked).toBe(true);
});

test('a superseded chapter leaves only the newest iframe mounted', async ({ page }) => {
  await openReader(page);
  await page.evaluate(async () => {
    const rendition = window.__operalibreReader!.rendition;
    const stage = document.querySelector('.epub-stage')!;
    // Hold the first frame before its load handler can publish the document.
    const pending = new Promise<void>(resolve => {
      const hold = (event: Event) => {
        if (!(event.target instanceof HTMLIFrameElement)) return;
        stage.removeEventListener('load', hold, true);
        event.stopImmediatePropagation();
        resolve();
      };
      stage.addEventListener('load', hold, true);
    });
    const first = rendition.display('c2.xhtml');
    await pending;
    await rendition.display('c1.xhtml');
    await first;
  });
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  await expect(page.frameLocator('.epub-stage iframe').locator('h1')).toHaveText('Chapter 1');
});
