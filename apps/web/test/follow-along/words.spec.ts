import { test, expect, type Page } from '@playwright/test';
import type { FixtureControls } from './reader';

declare global { interface Window { followFixture: FixtureControls } }
async function open(page: Page, query: string, highlighted = true) {
  await page.goto(`http://127.0.0.1:5187/test/follow-along/reader.html?uneven${query}`);
  await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
  if (highlighted) await expect(page.locator('.readalong-highlight').first()).toBeVisible();
}
/** Narrate up to a moment, then say which page the reader rests on. */
async function pageAt(page: Page, time: number) {
  return page.evaluate(async time => {
    window.followFixture.setPosition(time);
    const r = window.__operalibreReader!.rendition;
    const shown = () => r.currentLocation()?.start?.displayed?.page ?? 0;
    for (let quiet = 0, last = shown(); quiet < 6;) {
      await new Promise(requestAnimationFrame);
      await r.q.enqueue(() => undefined);
      quiet = shown() === last ? quiet + 1 : 0;
      last = shown();
    }
    return shown();
  }, time);
}
async function pagesThroughSentence(page: Page) {
  const pages: number[] = [];
  for (let time = 1; time < 30; time += 1) pages.push(await pageAt(page, time));
  return pages;
}
async function answer(page: Page, href: string) {
  await expect.poll(() => page.evaluate(() => window.followFixture.wordRequests.map(request => request.href))).toContain(href);
  await page.evaluate(href => {
    const { wordRequests, complete } = window.followFixture;
    const asked = wordRequests.filter(request => request.href === href);
    asked[asked.length - 1].answer(complete.fragments.filter(fragment => fragment.href === href));
  }, href);
}

test('words fetched by chapter turn pages at the same moments as a complete map', async ({ page }) => {
  await open(page, '');
  const whole = await pagesThroughSentence(page);
  expect(new Set(whole).size).toBeGreaterThan(1);
  await open(page, '&wordless', false);
  await answer(page, 'c1.xhtml');
  await answer(page, 'c2.xhtml');
  await expect(page.locator('.readalong-highlight').first()).toBeVisible();
  // Leave the opening sentence and come back, as its words may have come after it.
  await pageAt(page, 61);
  expect(await pagesThroughSentence(page)).toEqual(whole);
});

test('words arriving within a sentence never turn the page back', async ({ page }) => {
  await open(page, '');
  const whole = await pagesThroughSentence(page);
  await open(page, '&wordless');
  let early = 0;
  let turned = 0;
  for (let time = 1; time < 30 && !early; time += 1) {
    turned = await pageAt(page, time);
    // The estimate has turned a page the words would not have turned yet.
    if (turned > whole[time - 1]) early = time;
  }
  expect(early).toBeGreaterThan(0);
  await answer(page, 'c1.xhtml');
  await expect.poll(() => page.evaluate(() => window.followFixture.wordRequests.length)).toBe(2);
  let last = turned;
  for (let time = early; time < 30; time += 1) {
    const now = await pageAt(page, time);
    expect(now).toBeGreaterThanOrEqual(last);
    last = now;
  }
});

test('a map replaced between the requests keeps the sentences it opened with', async ({ page }) => {
  await open(page, '&wordless');
  await expect.poll(() => page.evaluate(() => window.followFixture.wordRequests.length)).toBe(1);
  await page.evaluate(() => {
    const { wordRequests, complete } = window.followFixture;
    wordRequests[0].answer([{ ...complete.fragments[0], startSeconds: 0.5 }]);
  });
  await expect.poll(() => page.evaluate(() => window.followFixture.wordRequests.map(request => request.href))).toEqual(['c1.xhtml', 'c2.xhtml']);
  await pageAt(page, 61);
  await expect.poll(() => page.evaluate(() => window.__operalibreReader!.rendition.getContents()[0]?.document.body.textContent)).toContain('lantern keeper');
  await expect(page.locator('.readalong-highlight').first()).toBeVisible();
});

test('the reader asks for the map without words, and for the whole one when it must', async ({ page }) => {
  await open(page, '');
  const asked: string[] = [];
  let mode: 'current' | 'older' | 'too-large' | 'offline' = 'current';
  await page.route('**/api/books/one/sync*', async route => {
    const url = new URL(route.request().url());
    asked.push(url.search);
    const wordless = url.searchParams.get('words') === '0' && mode !== 'older';
    if (wordless && mode === 'offline') return route.abort();
    if (wordless && mode === 'too-large') return route.fulfill({ status: 413, json: { message: 'Sync map is too large to slice.' } });
    await route.fulfill({ headers: { ETag: `"${url.search}"` }, json: { version: 2, precision: 'sentence', fragments: [
      { startSeconds: 0, endSeconds: 1, href: 'c1.xhtml', text: 'One', ...(wordless ? {} : { words: [[0, 1, 0, 3]] }) }
    ] } });
  });
  const read = () => page.evaluate(async () => {
    const api: typeof import('../../src/api') = await import(/* @vite-ignore */ `${location.origin}/src/api.ts`);
    const map = await api.getSyncMapToRead('one').catch(() => null);
    return map && { omitted: map.wordsOmitted ?? false, words: map.fragments[0].words?.length ?? 0, wholeEtag: api.getCachedSyncMapEtag('one') };
  });
  expect(await read()).toEqual({ omitted: true, words: 0, wholeEtag: null });
  mode = 'older';
  expect(await read()).toEqual({ omitted: false, words: 1, wholeEtag: null });
  mode = 'offline';
  expect(await read()).toBeNull();
  expect(asked.splice(0)).toEqual(['?words=0', '?words=0', '?words=0']);
  mode = 'too-large';
  expect(await read()).toEqual({ omitted: false, words: 1, wholeEtag: '""' });
  expect(asked).toEqual(['?words=0', '']);
});
