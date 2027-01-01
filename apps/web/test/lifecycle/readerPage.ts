import { expect, type Page } from '@playwright/test';

export async function openReaderAt(page: Page, siteUrl: string, query = 'immersive&narration') {
  await page.goto(`${siteUrl}test/reader-catch-up.html?${query}`);
  await expect(page.locator('.epub-loading')).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => {
    const stage = document.querySelector<HTMLElement>('.epub-stage')!;
    const frame = stage.querySelector('iframe');
    return !!frame && frame.offsetHeight === stage.clientHeight
      && !!window.__operalibreReader?.rendition.currentLocation()?.start?.cfi;
  })).toBe(true);
}

/** Where some words of a paragraph are, in the window. */
export function words(page: Page, paragraph: number, text: string) {
  return page.evaluate(({ paragraph, text }) => {
    const frame = document.querySelector<HTMLIFrameElement>('.epub-stage iframe')!;
    const doc = frame.contentDocument!;
    const node = doc.querySelectorAll('p')[paragraph].firstChild as Text;
    const range = doc.createRange();
    range.setStart(node, node.data.indexOf(text));
    range.setEnd(node, node.data.indexOf(text) + text.length);
    const origin = frame.getBoundingClientRect();
    const boxes = Array.from(range.getClientRects());
    const first = boxes[0];
    const last = boxes[boxes.length - 1];
    return {
      start: { x: origin.left + first.left + 3, y: origin.top + first.top + first.height / 2 },
      end: { x: origin.left + last.right - 3, y: origin.top + last.top + last.height / 2 }
    };
  }, { paragraph, text });
}

/** Press and hold on the first words, then drag to the end of them. */
export async function holdAndSelect(page: Page, paragraph: number, text: string) {
  const place = await words(page, paragraph, text);
  await page.mouse.move(place.start.x, place.start.y);
  await page.mouse.down();
  await expect(page.locator('.epub-selection-box')).not.toHaveCount(0);
  await page.mouse.move(place.end.x, place.end.y, { steps: 6 });
  await page.mouse.up();
  await expect(page.locator('.epub-selection-bar')).toBeVisible();
}

export const position = (page: Page) => page.getByLabel('Narration position');
export const bar = (page: Page, name: string) => page.locator('.epub-selection-bar').getByRole('button', { name, exact: true });
