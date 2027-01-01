import assert from "node:assert/strict";
import test from "node:test";
import { ApiError, bookUnavailable, saveWasRejected } from "../src/apiError.ts";
import {
  changedNow, currentHighlights, deliverHighlights, type Highlight, type HighlightDelivery, highlightStore, newHighlight, queueChange
} from "../src/highlights.ts";
import { layOutQuote, quoteFileName, quoteLines } from "../src/quoteCard.ts";
import { wordBounds } from "../src/readerSelection.ts";
import { createTapCounter, DOUBLE_CLICK_MS, DOUBLE_TAP_MS } from "../src/readerTaps.ts";
import { memoryStorage } from "./memoryStorage.ts";

const highlight = (id: string, bookId = "book", note: string | null = null): Highlight => ({
  id, bookId, companionId: null, cfi: "epubcfi(/6/2!/4/2/1:0)", text: `Passage ${id}`, chapter: null, note,
  createdAt: "2026-01-01T00:00:00Z", updatedAt: "2026-01-01T00:00:00Z"
});

test("a tap waits for a second one only where a second would do something", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  let now = 0;
  const pass = (ms: number) => {
    now += ms;
    t.mock.timers.tick(ms);
  };
  const seen: string[] = [];
  const taps = createTapCounter(() => now);
  const single = () => seen.push("single");
  const double = () => seen.push("double");

  taps.tap(10, 10, single, double);
  assert.deepEqual(seen, []);
  pass(DOUBLE_TAP_MS);
  assert.deepEqual(seen.splice(0), ["single"]);

  taps.tap(10, 10, single, double);
  pass(120);
  taps.tap(12, 11, single, double);
  pass(1000);
  assert.deepEqual(seen.splice(0), ["double"], "a pair never counts as a single tap too");

  taps.tap(10, 10, single, double);
  pass(120);
  taps.tap(90, 10, single, double);
  pass(1000);
  assert.deepEqual(seen.splice(0), ["single"], "taps far apart are not a pair; the last one counts");

  taps.wait(single, DOUBLE_CLICK_MS);
  pass(400);
  assert.deepEqual(seen, [], "a click leaves the browser time to call it a double one");
  pass(100);
  assert.deepEqual(seen.splice(0), ["single"]);

  taps.tap(10, 10, single, null);
  assert.deepEqual(seen.splice(0), ["single"]);

  taps.tap(10, 10, single, double);
  taps.reset();
  pass(1000);
  assert.deepEqual(seen, []);
});

test("finds the word under a caret with its punctuation", () => {
  const text = "“Well,” she said—quietly.";
  const word = (offset: number) => {
    const bounds = wordBounds(text, offset);
    return bounds && text.slice(...bounds);
  };
  assert.equal(word(2), "“Well,”");
  assert.equal(word(7), "“Well,”", "a caret after the last letter");
  assert.equal(word(13), "said");
  assert.equal(word(20), "quietly.");
  assert.equal(wordBounds("a   b", 2), null);
  assert.equal(wordBounds("", 0), null);
});

test("selects one word, not the whole line, in a script without spaces", () => {
  const text = "吾輩は猫である。名前はまだ無い。";
  const bounds = wordBounds(text, 3)!;
  assert.equal(text.slice(...bounds), "猫");
});

test("a highlight is on the page at once and leaves it when removed", () => {
  const kept = highlight("a");
  const noted = highlight("a", "book", "Remember this");
  let queue = queueChange([], kept, false);
  queue = queueChange(queue, noted, false);
  assert.equal(queue.length, 1, "a later edit replaces the waiting one");
  assert.deepEqual(currentHighlights([], queue, "book"), [noted]);
  assert.deepEqual(currentHighlights([], queue, "other"), []);
  assert.deepEqual(currentHighlights([kept], queueChange(queue, noted, true), "book"), []);
});

test("changes wait for the server and are sent in order", async () => {
  const store = highlightStore(memoryStorage(), "scope", "book");
  store.queue.write(queueChange(queueChange([], highlight("a"), false), highlight("b"), false));
  const sent: string[] = [];
  let answer: HighlightDelivery["kind"] = "waiting";
  const deliver = () => deliverHighlights(store.queue, async (change) => {
    sent.push(change.highlight.id);
    return answer === "refused" ? { kind: "refused", message: "No" }
      : answer === "saved" ? { kind: "saved", highlight: change.highlight } : { kind: answer };
  }, () => undefined);

  await deliver();
  assert.deepEqual(sent.splice(0), ["a"], "an unreachable server stops the queue");
  assert.equal(store.queue.read().length, 2);
  answer = "held";
  await deliver();
  assert.deepEqual(sent.splice(0), ["a", "b"], "one held change does not block the next");
  assert.equal(store.queue.read().length, 2);
  answer = "saved";
  await deliver();
  assert.equal(store.queue.read().length, 0);
});

test("a note written while its highlight is being saved is sent as well", async () => {
  const store = highlightStore(memoryStorage(), "scope", "book");
  store.queue.write(queueChange([], highlight("a"), false));
  const sent: (string | null)[] = [];
  await deliverHighlights(store.queue, async ({ highlight: current }) => {
    if (sent.length === 0) store.queue.write(queueChange(store.queue.read(), highlight("a", "book", "Later"), false));
    sent.push(current.note);
    return { kind: "saved", highlight: current };
  }, () => undefined);
  assert.deepEqual(sent, [null, "Later"]);
  assert.deepEqual(store.queue.read(), []);
});

test("a full device keeps the change until the reader closes, and says so", () => {
  const storage = memoryStorage();
  const store = highlightStore({ ...storage, setItem: () => { throw new Error("full"); } }, "scope", "book");
  assert.equal(store.saved.write([highlight("a")]), false);
  assert.equal(store.saved.read().length, 1);
});

test("a new highlight gets an id the server accepts and stays within its bounds", () => {
  const made = newHighlight({ bookId: "b", companionId: null, cfi: "epubcfi(/6/2!/4)", text: "🎭".repeat(10_001), chapter: "C" });
  assert.match(made.id, /^[0-9a-f]{32}$/);
  assert.equal(Array.from(made.text).length, 10_000);
});

test("a change is never dated before the version it changes", () => {
  const seen = { ...highlight("a"), updatedAt: "2026-06-01T00:00:00.000Z" };
  assert.equal(changedNow(seen, Date.parse("2026-06-02T00:00:00Z")).updatedAt, "2026-06-02T00:00:00.000Z");
  assert.equal(changedNow(seen, Date.parse("2026-05-01T00:00:00Z")).updatedAt, "2026-06-01T00:00:00.001Z");
});

test("a refused save is told from one the book or the server has to come back for", () => {
  const failures = [400, 409, 413, 422, 403, 404, 401, 429, 500].map((status) => new ApiError("No", status));
  assert.deepEqual(failures.filter(saveWasRejected).map(({ status }) => status), [400, 409, 413, 422]);
  assert.deepEqual(failures.filter(bookUnavailable).map(({ status }) => status), [403, 404]);
});

const measure = (text: string, size: number) => Array.from(text).length * size * 0.5;

test("a quote is set as large as it fits, with every word kept", () => {
  const short = layOutQuote("The lamp burned low.", 872, 760, measure);
  const text = "The reader keeps this page while the narrator continues along the river. ".repeat(6).trim();
  const long = layOutQuote(text, 872, 760, measure);
  assert.ok(short.size > long.size);
  assert.equal(long.shortened, false);
  assert.equal(long.lines.join(" "), text);
  assert.ok(long.lines.every((line) => measure(line, long.size) <= 872));
});

test("a quote too long for one picture ends with an ellipsis and says so", () => {
  const layout = layOutQuote("word ".repeat(3000), 872, 760, measure);
  assert.equal(layout.shortened, true);
  assert.match(layout.lines[layout.lines.length - 1], /…$/);
  assert.ok(layout.lines.length * layout.size * 1.36 <= 760);
});

test("quote lines keep paragraphs and split text without spaces", () => {
  assert.deepEqual(quoteLines("One.\nTwo.", 20, 800, measure), ["One.", "Two."]);
  const lines = quoteLines("吾輩は猫である。名前はまだ無い。", 40, 100, measure);
  assert.ok(lines.length > 1 && lines.every((line) => measure(line, 40) <= 100));
});

test("a quote's file name leaves out what a file system refuses", () => {
  assert.equal(quoteFileName("Who? What: A/B"), "Who What A B - quote.png");
  assert.equal(quoteFileName("//"), "Book - quote.png");
});
