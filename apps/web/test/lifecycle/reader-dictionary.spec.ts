import { test, expect, type Page } from '@playwright/test';
import { bar, holdAndSelect, openReaderAt, position, words } from './readerPage';
import { useViteServer } from './viteServer';

const site = useViteServer();

const openReader = (page: Page, query?: string) => openReaderAt(page, site.url, query);

test.describe('the book’s own dictionary', () => {
  test.use({ viewport: { width: 402, height: 874 } });
  const definition = (page: Page) => page.locator('.epub-definition');

  for (const markup of ['paragraphs', 'capitals', 'table', 'layout', 'headings', 'unlisted']) {
    test(`a printed glossary explains a word (${markup})`, async ({ page }) => {
      await openReader(page, `immersive&chapter-notes&glossary=${markup}`);
      await holdAndSelect(page, 0, 'narrator');
      await expect(definition(page)).toContainText('One who carries a story aloud.');
      await expect(definition(page)).not.toContainText('From the notes');
    });
  }

  test('a printed glossary holds back what the reader has not met', async ({ page }) => {
    await openReader(page, 'immersive&glossary=paragraphs');
    await holdAndSelect(page, 0, 'river');
    await expect(definition(page)).toHaveText('RIVERThe long water.');
    await definition(page).click();
    const sheet = page.getByRole('dialog', { name: 'RIVER' });
    await expect(sheet).toContainText('mentions things you may not have read yet');
    await expect(sheet).not.toContainText('Tide-Walker');
    await sheet.getByRole('button', { name: 'Show it anyway' }).click();
    await expect(sheet).toContainText('It hides the Tide-Walker.');
  });

  test('a glossary that shares a file with the story is printed in full only on its own page', async ({ page }) => {
    await openReader(page, 'immersive&glossary=capitals&shared-file');
    await holdAndSelect(page, 0, 'river');
    await expect(definition(page)).toHaveText('RIVERThe long water.');
    await page.keyboard.press('Escape');
    // Opened by its own place: how many pages the glossary takes depends on the fonts.
    await page.evaluate(async () => {
      const { rendition } = window.__operalibreReader!;
      await rendition.display('c1.xhtml#gloss');
      const [contents] = rendition.getContents();
      const entry = contents.document.createRange();
      entry.selectNodeContents(contents.document.querySelectorAll('p')[33]);
      await rendition.display(contents.cfiFromRange(entry));
    });
    await holdAndSelect(page, 33, 'RIVER');
    await expect(definition(page)).toContainText('It hides the Tide-Walker.');
  });

  test('a name counts as met only from where the page mentions it', async ({ page }) => {
    await openReader(page, 'immersive&glossary=paragraphs&late-name');
    await holdAndSelect(page, 1, 'river');
    await expect(definition(page)).toHaveText('RIVERThe long water.');
    await page.keyboard.press('Escape');
    await holdAndSelect(page, 2, 'river');
    await expect(definition(page)).toContainText('It hides the Tide-Walker.');
  });

  test('chapter notes explain a word, and keep quiet about chapters ahead', async ({ page }) => {
    await openReader(page, 'immersive&narration&chapter-notes');
    await holdAndSelect(page, 0, 'river');
    await expect(definition(page)).toContainText('the slow water');
    // The definition is as wide as the buttons, and clear of the words it explains.
    const place = await words(page, 0, 'river');
    const box = (await page.locator('.epub-selection-bar').boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(8);
    expect(box.x + box.width).toBeLessThanOrEqual(394);
    expect(box.y > place.end.y || box.y + box.height < place.start.y).toBe(true);
    await definition(page).click();
    const sheet = page.getByRole('dialog', { name: 'River' });
    await expect(sheet).toContainText('belongs to the herons');
    await expect(sheet).toContainText('From the chapter notes for Chapter 1');
    await sheet.getByRole('button', { name: 'Done' }).click();
    await expect(page.locator('.epub-selection')).toHaveCount(0);

    await holdAndSelect(page, 1, 'passage');
    await expect(bar(page, 'Highlight')).toBeVisible();
    await expect(definition(page)).toHaveCount(0);
    await page.keyboard.press('Escape');
    // Heard as far as the chapter that explains it.
    await position(page).fill('2000');
    await holdAndSelect(page, 1, 'passage');
    await expect(definition(page)).toContainText('gives the ending away');
  });

  test('chapters that share a file do not count as reached', async ({ page }) => {
    await openReader(page, 'immersive&chapter-notes&one-file');
    await holdAndSelect(page, 0, 'river');
    await expect(definition(page)).toContainText('the slow water');
    await page.keyboard.press('Escape');
    await holdAndSelect(page, 1, 'passage');
    await expect(definition(page)).toHaveCount(0);
  });

  for (const width of [320, 375]) {
    test(`every button fits a ${width}px page`, async ({ page }) => {
      await page.setViewportSize({ width, height: 667 });
      await page.addInitScript(() => Object.assign(window, { Capacitor: { PluginHeaders: [{ name: 'Dictionary', methods: [] }] } }));
      await openReader(page, 'immersive&narration&chapter-notes');
      await holdAndSelect(page, 0, 'river');
      await expect(definition(page)).toBeVisible();
      await expect(page.locator('.epub-selection-actions button')).toHaveCount(6);
      const row = (await page.locator('.epub-selection-actions').boundingBox())!;
      expect(row.x).toBeGreaterThanOrEqual(0);
      expect(row.x + row.width).toBeLessThanOrEqual(width);
      expect(await page.locator('.epub-selection-actions button').evaluateAll((buttons) =>
        buttons.every((button) => button.scrollWidth <= button.clientWidth))).toBe(true);
    });
  }

  test('a note on a word becomes its definition everywhere in the book', async ({ page }) => {
    await openReader(page, 'immersive&chapter-notes');
    await holdAndSelect(page, 0, 'river');
    await definition(page).click();
    await page.getByRole('button', { name: 'Write my own' }).click();
    await page.getByRole('textbox', { name: 'Note' }).fill('The one from the prologue.');
    await page.getByRole('button', { name: 'Save' }).click();
    await holdAndSelect(page, 1, 'river');
    await expect(definition(page)).toContainText('The one from the prologue.');
    await definition(page).click();
    await expect(page.getByRole('dialog')).toContainText('Your note');
    await page.getByRole('button', { name: 'Edit note' }).click();
    await expect(page.getByRole('textbox', { name: 'Note' })).toHaveValue('The one from the prologue.');
  });
});
