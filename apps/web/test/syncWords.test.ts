import assert from "node:assert/strict";
import { test } from "node:test";
import { narrationTextOffset } from "../src/readerPagination.ts";
import { addChapterWords, chaptersNeedingWords, loadChapterWords, sentenceWithWords } from "../src/syncWords.ts";
import type { SyncFragment } from "../src/types.ts";

const sentence = (start: number, href: string, words = false): SyncFragment => ({
  startSeconds: start, endSeconds: start + 4, href, text: "Four words are here.",
  ...(words ? { words: [[start, start + 3, 0, 4], [start + 3, start + 3.2, 5, 5], [start + 3.2, start + 3.5, 11, 3], [start + 3.5, start + 4, 15, 5]] } : {})
});
const book = () => [sentence(0, "a.xhtml#one"), sentence(5, "a.xhtml#two"), sentence(10, "b.xhtml"), sentence(15, "c.xhtml")];
const chapter = (href: string) => book().filter((item) => item.href.startsWith(href))
  .map((item) => sentence(item.startSeconds, item.href, true));
const signal = () => new AbortController().signal;

test("asks for the narrated chapter and the next one", () => {
  const fragments = book();
  assert.deepEqual(chaptersNeedingWords(fragments, -1), ["a.xhtml", "b.xhtml"]);
  assert.deepEqual(chaptersNeedingWords(fragments, 6), ["a.xhtml", "b.xhtml"]);
  assert.deepEqual(chaptersNeedingWords(fragments, 10), ["b.xhtml", "c.xhtml"]);
  assert.deepEqual(chaptersNeedingWords(fragments, 99), ["c.xhtml"]);
  assert.deepEqual(chaptersNeedingWords([], 0), []);
});

test("added words page exactly like a map that came with them, and the map stays as it was", () => {
  const fragments = book();
  const before = JSON.stringify(fragments);
  const whole = chapter("a.xhtml");
  assert.equal(addChapterWords(fragments, "a.xhtml", whole), true);
  for (let at = 0; at < 10; at += 0.1) {
    for (const index of [0, 1]) {
      assert.equal(narrationTextOffset(sentenceWithWords(fragments[index]), at), narrationTextOffset(whole[index], at));
    }
  }
  assert.equal(JSON.stringify(fragments), before);
  assert.equal(sentenceWithWords(fragments[2]), fragments[2]);
});

test("words of a replaced map are refused whole", () => {
  const changes: ((items: SyncFragment[]) => void)[] = [
    (items) => { items[1].startSeconds += 0.01; },
    (items) => { items[1].endSeconds += 0.01; },
    (items) => { items[1].text = "Four words were here."; },
    (items) => { items[1].href = "a.xhtml#other"; },
    (items) => { items.pop(); },
    (items) => { items.push(items[0]); },
    (items) => { items.length = 0; }
  ];
  for (const change of changes) {
    const fragments = book();
    const other = chapter("a.xhtml");
    change(other);
    assert.equal(addChapterWords(fragments, "a.xhtml", other), false);
    assert.ok(fragments.every((item) => sentenceWithWords(item) === item));
  }
});

test("each chapter is fetched once per map, one at a time", async () => {
  const fragments = book();
  const asked: string[] = [];
  let open = 0;
  const load = async (href: string) => {
    asked.push(href);
    assert.equal(++open, 1);
    await Promise.resolve();
    open -= 1;
    return chapter(href);
  };
  await loadChapterWords(fragments, ["a.xhtml", "b.xhtml"], load, signal());
  await loadChapterWords(fragments, ["b.xhtml", "c.xhtml"], load, signal());
  assert.deepEqual(asked, ["a.xhtml", "b.xhtml", "c.xhtml"]);
});

test("a failed chapter is asked for again, at most seven times, and closing stops it", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const settle = async () => { for (let turn = 0; turn < 10; turn += 1) await Promise.resolve(); };
  let asked = 0;
  let online = false;
  const load = async (href: string) => {
    asked += 1;
    if (!online) throw new TypeError("offline");
    return chapter(href);
  };
  const fragments = book();
  const recovered = loadChapterWords(fragments, ["a.xhtml"], load, signal());
  await settle();
  online = true;
  t.mock.timers.tick(1000);
  await recovered;
  assert.equal(asked, 2);
  assert.ok(sentenceWithWords(fragments[0]).words);

  online = false;
  asked = 0;
  const gaveUp = loadChapterWords(book(), ["a.xhtml"], load, signal());
  for (let turn = 0; turn < 20; turn += 1) {
    await settle();
    t.mock.timers.tick(30_000);
  }
  await gaveUp;
  assert.equal(asked, 7);

  asked = 0;
  const controller = new AbortController();
  const closed = loadChapterWords(book(), ["a.xhtml", "b.xhtml"], load, controller.signal);
  await settle();
  controller.abort();
  await closed;
  assert.equal(asked, 1);
});
