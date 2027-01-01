import { test, expect, type Page, type Request, type Route } from '@playwright/test';
import { bar, holdAndSelect, openReaderAt, position, words } from './readerPage';
import { useViteServer } from './viteServer';

const site = useViteServer();

const openReader = (page: Page, query?: string) => openReaderAt(page, site.url, query);
const saved = (page: Page) => page.locator('.epub-stage svg .reader-saved-highlight');
const place = (page: Page) => page.evaluate(() => window.__operalibreReader!.rendition.currentLocation()?.start?.cfi);
const notes = (page: Page) => page.locator('.epub-highlight-list');

/** Two clicks the browser counts as a double one, further apart than two taps may be. */
async function slowDoubleClick(page: Page, { x, y }: { x: number; y: number }) {
  await page.mouse.click(x, y);
  // allow-sleep: the gap is what is being tested
  await page.waitForTimeout(380);
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
}

/** Drag the mouse over words the browser selects itself. */
async function dragAndSelect(page: Page, paragraph: number, text: string) {
  const { start, end } = await words(page, paragraph, text);
  const from = { x: start.x - 3, y: start.y };
  const to = { x: end.x + 3, y: end.y };
  if (page.context().browser()?.browserType().name() === 'chromium') {
    // Playwright's own drag tracking stalls in the chapter's scriptless frame.
    const mouse = await page.context().newCDPSession(page);
    const send = (type: 'mousePressed' | 'mouseMoved' | 'mouseReleased', x: number, y: number) =>
      mouse.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons: 1, clickCount: 1 });
    await send('mousePressed', from.x, from.y);
    for (const part of [0.25, 0.5, 0.75, 1]) await send('mouseMoved', from.x + (to.x - from.x) * part, from.y);
    await send('mouseReleased', to.x, to.y);
  } else {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 4 });
    await page.mouse.up();
  }
  await expect(page.locator('.epub-selection-bar')).toBeVisible();
  return start;
}

/** Keep highlights as a server would, or answer with what `answer` returns. */
async function serveHighlights(page: Page, answer: (request: Request, id: string | undefined) => Parameters<Route['fulfill']>[0] | 'away' | null) {
  const kept = new Map<string, Record<string, unknown>>();
  await page.route('**/api/books/fixture/highlights**', async (route) => {
    const request = route.request();
    const id = new URL(request.url()).pathname.split('/')[5];
    const answered = answer(request, id);
    if (answered === 'away') return route.abort('connectionfailed');
    if (answered) return route.fulfill(answered);
    if (request.method() === 'GET') return route.fulfill({ json: { highlights: [...kept.values()] } });
    if (request.method() === 'DELETE') {
      kept.delete(id);
      return route.fulfill({ status: 204 });
    }
    const { editedAt, ...body } = request.postDataJSON();
    kept.set(id, { ...body, id, bookId: 'fixture', createdAt: '2026-01-01T00:00:00Z', updatedAt: editedAt });
    return route.fulfill({ json: kept.get(id) });
  });
  return kept;
}

async function openHighlightList(page: Page) {
  await page.getByRole('button', { name: 'Contents', exact: true }).click();
  await page.getByRole('button', { name: /^Highlights/ }).click();
}

test.describe('full screen', () => {
  test.use({ viewport: { width: 402, height: 874 } });

  test('one tap on a sentence shows and hides the bars; two play from it', async ({ page }) => {
    await openReader(page);
    const { start } = await words(page, 1, 'paragraph 2');
    await page.mouse.click(start.x, start.y);
    await expect(page.locator('.epub-reader.chrome-hidden')).toHaveCount(1);
    await expect(position(page)).toHaveValue('0');
    await page.mouse.dblclick(start.x, start.y);
    await expect(position(page)).toHaveValue('20');
    // The pair was not also read as single taps.
    await expect(page.locator('.epub-reader.chrome-hidden')).toHaveCount(1);
  });

  test('holding selects words, and highlighting keeps them across a reopen', async ({ page }) => {
    await openReader(page);
    await holdAndSelect(page, 1, 'reader keeps this page');
    await expect(position(page)).toHaveValue('0');
    await bar(page, 'Highlight').click();
    await expect(page.locator('.epub-selection')).toHaveCount(0);
    await expect(saved(page)).toHaveCount(1);

    await page.reload();
    await openReader(page);
    await expect(saved(page)).toHaveCount(1);
    const { start } = await words(page, 1, 'reader keeps');
    await page.mouse.click(start.x, start.y);
    const sheet = page.getByRole('dialog', { name: 'Highlight' });
    await expect(sheet.locator('blockquote')).toHaveText('reader keeps this page');
    await sheet.getByLabel('Note').fill('The river again');
    await sheet.getByRole('button', { name: 'Save' }).click();
    await expect(sheet).toHaveCount(0);

    await page.getByRole('button', { name: 'Contents', exact: true }).click();
    await page.getByRole('button', { name: /^Highlights/ }).click();
    const entry = page.locator('.epub-highlight-list button').first();
    await expect(entry).toContainText('The river again');
    await entry.click();
    await expect(page.locator('.epub-sheet')).toHaveCount(0);

    await page.mouse.click(start.x, start.y);
    await sheet.getByRole('button', { name: 'Remove' }).click();
    await expect(saved(page)).toHaveCount(0);
  });

  test('a note is only kept once it is saved', async ({ page }) => {
    await openReader(page);
    await holdAndSelect(page, 1, 'reader keeps');
    await bar(page, 'Note').click();
    const sheet = page.getByRole('dialog', { name: 'Add a note' });
    await expect(sheet.getByLabel('Note')).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(sheet).toHaveCount(0);
    await expect(saved(page)).toHaveCount(0);

    await holdAndSelect(page, 1, 'reader keeps');
    await bar(page, 'Note').click();
    await sheet.getByLabel('Note').fill('Kept');
    await sheet.getByRole('button', { name: 'Save' }).click();
    await expect(saved(page)).toHaveCount(1);
  });

  test('a selection grows by its handle, and a tap puts it away without moving anything', async ({ page }) => {
    await openReader(page);
    await holdAndSelect(page, 1, 'reader keeps');
    const before = await place(page);
    const knob = (await page.locator('.epub-selection-handle.end').boundingBox())!;
    const target = await words(page, 1, 'narrator continues');
    await page.mouse.move(knob.x, knob.y + knob.height / 2);
    await page.mouse.down();
    await page.mouse.move(target.end.x, target.end.y, { steps: 6 });
    await page.mouse.up();
    await bar(page, 'Quote').click();
    const quote = page.getByRole('dialog', { name: 'Share quote' });
    await expect(quote.getByRole('img')).toHaveAttribute('aria-label', /: reader keeps this page while the narrator continues$/);
    await page.keyboard.press('Escape');
    await expect(quote).toHaveCount(0);

    await holdAndSelect(page, 1, 'reader keeps');
    const other = await words(page, 3, 'narrator');
    await page.mouse.click(other.start.x, other.start.y);
    await expect(page.locator('.epub-selection')).toHaveCount(0);
    await expect(page.locator('.epub-reader.chrome-hidden')).toHaveCount(0);
    expect(await place(page)).toBe(before);
  });

  test('the page waits for a selection while the narration reads on', async ({ page }) => {
    await openReader(page);
    await page.getByRole('button', { name: 'Follow narration', exact: true }).click();
    const before = await place(page);
    await holdAndSelect(page, 1, 'reader keeps');
    await position(page).evaluate((input: HTMLInputElement) => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, '45');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await expect(position(page)).toHaveValue('45');
    // allow-sleep: nothing should happen, so there is no event to wait for
    await page.waitForTimeout(600);
    expect(await place(page)).toBe(before);
    await bar(page, 'Highlight').click();
    await expect.poll(() => page.evaluate(() => window.__operalibreReader!.rendition.currentLocation()?.start?.href)).toContain('c2');
  });

  test('a quote becomes a picture in the chosen look', async ({ page }) => {
    await openReader(page);
    await holdAndSelect(page, 1, 'Returning to an earlier passage should always be possible.');
    await bar(page, 'Quote').click();
    const quote = page.getByRole('dialog', { name: 'Share quote' });
    const looks = quote.getByRole('group', { name: 'Look' });
    await expect(looks.getByRole('button', { name: 'Paper' })).toHaveAttribute('aria-pressed', 'true');
    await expect(looks.getByRole('button', { name: 'Cover' })).toHaveCount(0);
    const corner = () => quote.locator('canvas').evaluate((canvas: HTMLCanvasElement) =>
      Array.from(canvas.getContext('2d')!.getImageData(4, 4, 1, 1).data.slice(0, 3)));
    await expect.poll(corner).toEqual([246, 239, 223]);
    await looks.getByRole('button', { name: 'Night' }).click();
    await expect.poll(corner).toEqual([23, 20, 17]);
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'canShare', { configurable: true, value: undefined });
      Object.defineProperty(navigator, 'share', { configurable: true, value: undefined });
    });
    const download = page.waitForEvent('download');
    await quote.getByRole('button', { name: 'Share image' }).click();
    expect((await download).suggestedFilename()).toBe('Catch-up fixture - quote.png');
  });

  test('a slow double click plays once, and a slow pair in the margin only turns pages', async ({ page }) => {
    await openReader(page);
    const { start } = await words(page, 1, 'paragraph 2');
    await slowDoubleClick(page, start);
    await expect(position(page)).toHaveValue('20');
    await slowDoubleClick(page, { x: 396, y: start.y });
    await expect(position(page)).toHaveValue('20');
  });

  test('a highlight is filed under the chapter on the page, not the one being narrated', async ({ page }) => {
    await openReader(page, 'immersive&narration&narrated-title');
    await holdAndSelect(page, 1, 'reader keeps');
    await bar(page, 'Highlight').click();
    await openHighlightList(page);
    await expect(notes(page).getByRole('heading')).toHaveText('Chapter 1');
  });

  test('a highlight is edited, removed and brought back from the list alone', async ({ page }) => {
    await openReader(page);
    await holdAndSelect(page, 1, 'reader keeps');
    await bar(page, 'Highlight').click();
    await openHighlightList(page);
    const sheet = page.getByRole('dialog', { name: 'Highlight' });
    const edit = page.getByRole('button', { name: 'Edit highlight: reader keeps' });
    await edit.focus();
    await page.keyboard.press('Enter');
    await sheet.getByLabel('Note').fill('From the list');
    await sheet.getByRole('button', { name: 'Save' }).click();
    await expect(notes(page)).toContainText('From the list');
    await edit.click();
    await sheet.getByRole('button', { name: 'Remove' }).click();
    await expect(saved(page)).toHaveCount(0);
    await page.getByRole('button', { name: 'Undo' }).click();
    await expect(saved(page)).toHaveCount(1);
    await expect(page.getByRole('button', { name: 'Undo' })).toHaveCount(0);
  });

  test('a link is followed under the finger, and one out of the book is not', async ({ page }) => {
    await openReader(page, 'immersive&narration&link');
    const link = (index: number) => page.evaluate((index) => {
      const frame = document.querySelector<HTMLIFrameElement>('.epub-stage iframe')!;
      const origin = frame.getBoundingClientRect();
      const box = frame.contentDocument!.querySelectorAll('p a')[index].getClientRects()[0];
      return { x: origin.left + box.left + box.width / 2, y: origin.top + box.top + box.height / 2 };
    }, index);
    const before = await place(page);
    const outside = await link(1);
    await page.mouse.click(outside.x, outside.y);
    await expect(page.locator('.epub-reader')).toHaveClass(/chrome-hidden/);
    expect(await place(page)).toBe(before);
    const inside = await link(0);
    await page.mouse.click(inside.x, inside.y);
    await expect.poll(() => page.evaluate(() => window.__operalibreReader!.rendition.currentLocation()?.start?.href)).toBe('c2.xhtml');
    await expect(position(page)).toHaveValue('0');
  });

  test('the copy shortcut and button copy a drawn selection, over plain http as well', async ({ page }) => {
    await page.addInitScript(() => {
      Object.defineProperty(navigator, 'clipboard', { value: undefined });
      document.addEventListener('copy', () => {
        document.documentElement.dataset.copied = (document.activeElement as HTMLTextAreaElement).value;
      });
    });
    await openReader(page);
    const copied = () => page.evaluate(() => document.documentElement.dataset.copied);
    await holdAndSelect(page, 1, 'reader keeps');
    await page.keyboard.press('ControlOrMeta+c');
    await expect.poll(copied).toBe('reader keeps');
    await expect(bar(page, 'Copied')).toBeVisible();
    const elsewhere = await words(page, 3, 'paragraph');
    await page.mouse.click(elsewhere.start.x, elsewhere.start.y);
    await expect(page.locator('.epub-selection')).toHaveCount(0);
    await holdAndSelect(page, 2, 'narrator continues');
    await bar(page, 'Copy').or(bar(page, 'Copied')).click();
    await expect.poll(copied).toBe('narrator continues');
  });

  test('marks added together are drawn in one go', async ({ page }) => {
    await openReader(page);
    const drawings = await page.evaluate(async () => {
      const { rendition } = window.__operalibreReader!;
      const svg = document.querySelector('.epub-stage .epub-view > svg')!;
      const contents = rendition.getContents()[0];
      const before = svg.childElementCount;
      const counts: number[] = [];
      for (const paragraph of Array.from(contents.document.querySelectorAll('p')).slice(0, 3)) {
        const range = contents.document.createRange();
        range.selectNodeContents(paragraph.firstChild!);
        rendition.annotations.highlight(contents.cfiFromRange(range), 'test-mark', {});
        counts.push(svg.childElementCount - before);
      }
      await Promise.resolve();
      return [...counts, svg.childElementCount - before];
    });
    expect(drawings).toEqual([0, 0, 0, 3]);
  });

  test('a swipe still turns the page and never selects', async ({ page }) => {
    await openReader(page);
    const before = await place(page);
    const { start } = await words(page, 1, 'narrator');
    await page.mouse.move(300, start.y);
    await page.mouse.down();
    await page.mouse.move(120, start.y, { steps: 5 });
    await page.mouse.up();
    await expect.poll(() => place(page)).not.toBe(before);
    await expect(page.locator('.epub-selection')).toHaveCount(0);
  });
});

test('highlights reach the server, and wait for it when it is away', async ({ page }) => {
  await page.setViewportSize({ width: 402, height: 874 });
  let away = false;
  const kept = await serveHighlights(page, () => away ? 'away' : null);
  await openReader(page, 'immersive&narration&sync-highlights');
  await holdAndSelect(page, 1, 'reader keeps');
  await bar(page, 'Highlight').click();
  await expect.poll(() => kept.size).toBe(1);

  away = true;
  await holdAndSelect(page, 2, 'narrator continues');
  await bar(page, 'Highlight').click();
  await expect(saved(page)).toHaveCount(2);
  await page.getByRole('button', { name: 'Contents', exact: true }).click();
  await page.getByRole('button', { name: /^Highlights/ }).click();
  await expect(page.getByText('Waiting for the server')).toHaveCount(1);
  away = false;
  await page.evaluate(() => window.dispatchEvent(new Event('online')));
  await expect.poll(() => kept.size).toBe(2);
  await expect(page.getByText('Waiting for the server')).toHaveCount(0);
});

test.describe('a server that keeps highlights', () => {
  test.use({ viewport: { width: 402, height: 874 } });
  const open = (page: Page) => openReader(page, 'immersive&narration&sync-highlights');
  async function mark(page: Page) {
    await holdAndSelect(page, 1, 'reader keeps');
    await bar(page, 'Highlight').click();
  }

  test('a server that comes back on its own is found without the device going offline', async ({ page }) => {
    await page.clock.install();
    let status = 500;
    const sent: string[] = [];
    const kept = await serveHighlights(page, (request, id) => {
      if (request.method() === 'GET') return null;
      sent.push(id!);
      return status === 200 ? null : { status, json: { message: 'Not now' } };
    });
    await open(page);
    await mark(page);
    await holdAndSelect(page, 2, 'narrator continues');
    await bar(page, 'Highlight').click();
    await expect.poll(() => sent.length).toBe(2);
    expect(new Set(sent).size, 'a struggling server stops the queue at its first change').toBe(1);
    status = 200;
    await page.clock.fastForward(31_000);
    await expect.poll(() => kept.size).toBe(2);
  });

  test('a server too old for highlights leaves nothing waiting', async ({ page }) => {
    let puts = 0;
    await serveHighlights(page, (request) => {
      if (request.method() === 'PUT') puts += 1;
      return { status: 404, json: { message: 'Not found' } };
    });
    await open(page);
    await mark(page);
    await holdAndSelect(page, 2, 'narrator continues');
    await bar(page, 'Highlight').click();
    await expect.poll(() => puts).toBe(2);
    await openHighlightList(page);
    await expect(notes(page).getByRole('listitem')).toHaveCount(2);
    await expect(page.getByText('Waiting for the server')).toHaveCount(0);
  });

  test('the last change made wins, whichever device made it', async ({ page }) => {
    const edits: { method: string; at: number }[] = [];
    let elsewhere: 'newer' | 'removed' | null = null;
    const kept = await serveHighlights(page, (request, id) => {
      if (request.method() === 'GET') return null;
      const at = request.method() === 'DELETE' ? new URL(request.url()).searchParams.get('editedAt') : request.postDataJSON().editedAt;
      edits.push({ method: request.method(), at: Date.parse(at) });
      if (request.method() === 'PUT' && elsewhere === 'newer') {
        const newer = { ...kept.get(id!), note: 'From the tablet', updatedAt: '2099-01-01T00:00:00Z' };
        kept.set(id!, newer);
        return { json: newer };
      }
      return request.method() === 'PUT' && elsewhere === 'removed' ? { status: 410, json: { message: 'Removed' } } : null;
    });
    const edit = async (note: string) => {
      await page.getByRole('button', { name: /^Edit highlight/ }).click();
      const sheet = page.getByRole('dialog', { name: 'Highlight' });
      await sheet.getByLabel('Note').fill(note);
      await sheet.getByRole('button', { name: 'Save' }).click();
    };
    await open(page);
    await mark(page);
    await openHighlightList(page);
    elsewhere = 'newer';
    await edit('From the phone');
    await expect(notes(page)).toContainText('From the tablet');
    elsewhere = null;
    await edit('Seen, then changed');
    await expect.poll(() => edits.length).toBe(3);
    expect(edits[2].at, 'an edit to what the reader saw is dated after it').toBe(Date.parse('2099-01-01T00:00:00.001Z'));
    await expect(notes(page)).toContainText('Seen, then changed');

    await page.getByRole('button', { name: /^Edit highlight/ }).click();
    await page.getByRole('button', { name: 'Remove' }).click();
    await expect.poll(() => kept.size).toBe(0);
    await page.getByRole('button', { name: 'Undo' }).click();
    await expect.poll(() => kept.size).toBe(1);
    expect(edits.slice(-2).map(({ method }) => method)).toEqual(['DELETE', 'PUT']);
    expect(edits[4].at).toBeGreaterThan(edits[3].at);

    elsewhere = 'removed';
    // The list went back to the chapters while it was empty.
    await page.getByRole('button', { name: /^Highlights/ }).click();
    await edit('Too late');
    await expect(saved(page)).toHaveCount(0);
    await expect(page.locator('.epub-passage-notice')).toHaveCount(0);
  });
});

test.describe('reading room', () => {
  test('a slow double click still plays from the sentence', async ({ page }) => {
    await openReader(page, 'narration');
    const { start } = await words(page, 1, 'paragraph 2');
    await slowDoubleClick(page, start);
    await expect(position(page)).toHaveValue('20');
    await expect(page.locator('.epub-selection')).toHaveCount(0);
  });

  test('Escape and Follow both put a selection away', async ({ page }) => {
    await openReader(page, 'narration');
    await dragAndSelect(page, 1, 'reader keeps');
    await page.keyboard.press('Escape');
    await expect(page.locator('.epub-selection')).toHaveCount(0);
    await dragAndSelect(page, 2, 'narrator continues');
    await page.getByRole('button', { name: 'Follow narration', exact: true }).click();
    await expect(page.locator('.epub-selection')).toHaveCount(0);
    await expect(page.locator('.epub-stage svg .readalong-highlight')).toHaveCount(1);
  });

  test('one click leaves the narration alone and a double click plays from the sentence', async ({ page }) => {
    await openReader(page, 'narration');
    const { start } = await words(page, 1, 'paragraph 2');
    await page.mouse.click(start.x, start.y);
    // allow-sleep: the click must stay a click after the time for a second has passed
    await page.waitForTimeout(500);
    await expect(position(page)).toHaveValue('0');
    await page.mouse.dblclick(start.x, start.y);
    await expect(position(page)).toHaveValue('20');
    await expect(page.locator('.epub-selection')).toHaveCount(0);
  });

  test('text selected with the mouse can be highlighted and found in the rail', async ({ page }) => {
    await openReader(page, 'narration');
    const start = await dragAndSelect(page, 1, 'reader keeps this page');
    await bar(page, 'Highlight').click();
    await expect(saved(page)).toHaveCount(1);
    await expect(page.locator('.epub-selection')).toHaveCount(0);
    await page.locator('.epub-rail').getByRole('button', { name: /^Highlights/ }).click();
    await expect(page.locator('.epub-rail .epub-highlight-list')).toContainText('reader keeps this page');
    await page.mouse.click(start.x, start.y);
    await expect(page.getByRole('dialog', { name: 'Highlight' })).toBeVisible();
  });

  // WebKit delivers no events from the chapter, so the app catches them there.
  test('the reading room works where the chapter hears no clicks', async ({ page }) => {
    await page.addInitScript(() => Object.defineProperty(navigator, 'vendor', { get: () => 'Apple Computer, Inc.' }));
    await openReader(page, 'narration');
    const before = await place(page);
    const { start, end } = await words(page, 1, 'reader keeps this page');
    await page.mouse.click(start.x, start.y);
    await page.mouse.move(end.x, end.y);
    await page.mouse.down();
    await page.mouse.move(start.x, start.y, { steps: 6 });
    await page.mouse.up();
    await bar(page, 'Highlight').click();
    await expect(saved(page)).toHaveCount(1);
    expect(await place(page)).toBe(before);
    await expect(position(page)).toHaveValue('0');
    await page.mouse.dblclick(start.x, start.y);
    await expect(position(page)).toHaveValue('20');
  });
});
