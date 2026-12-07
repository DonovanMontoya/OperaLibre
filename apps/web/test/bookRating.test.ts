import assert from "node:assert/strict";
import test from "node:test";
import { pickRatingPromptBook, RATING_LABELS, RATING_PROMPT_WINDOW_MS } from "../src/bookRating.ts";
import type { Book, BookProgress } from "../src/types.ts";

const NOW = Date.UTC(2026, 11, 7, 12);
const DAY = 24 * 60 * 60 * 1000;

function book(id: string, status: BookProgress["status"] | null, updatedAt: number | string, extra: Partial<Book> = {}): Book {
  const progress: BookProgress | null = status === null ? null : {
    status,
    bookPositionSeconds: 0,
    durationSeconds: 100,
    remainingSeconds: 0,
    percentComplete: 100,
    updatedAt: String(updatedAt)
  };
  return { id, title: id, progress, ...extra } as Book;
}

test("asks about the newest recent finish only", () => {
  const books = [
    book("older", "finished", NOW - 3 * DAY),
    book("newest", "finished", NOW - DAY),
    book("reading", "inProgress", NOW - 1000),
    book("untouched", null, NOW)
  ];
  assert.equal(pickRatingPromptBook(books, { nowMs: NOW, seen: new Set() })?.id, "newest");
});

test("a newest finish already asked about does not fall back to an older one", () => {
  const books = [book("older", "finished", NOW - 3 * DAY), book("newest", "finished", NOW - DAY)];
  // Otherwise closing the card would only bring up the book before it.
  assert.equal(pickRatingPromptBook(books, { nowMs: NOW, seen: new Set(["newest"]) }), null);
});

test("finishes outside the window and device books are not asked about", () => {
  assert.equal(pickRatingPromptBook([book("old", "finished", NOW - RATING_PROMPT_WINDOW_MS - 1)], { nowMs: NOW, seen: new Set() }), null);
  assert.equal(pickRatingPromptBook([book("local", "finished", NOW - DAY, { source: "device" })], { nowMs: NOW, seen: new Set() }), null);
  assert.equal(pickRatingPromptBook([book("odd", "finished", "not a time")], { nowMs: NOW, seen: new Set() }), null);
});

test("reads ISO progress times as well as milliseconds", () => {
  const iso = new Date(NOW - DAY).toISOString();
  assert.equal(pickRatingPromptBook([book("iso", "finished", iso)], { nowMs: NOW, seen: new Set() })?.id, "iso");
});

test("the thumbs down keeps the word older servers know", () => {
  assert.deepEqual(Object.keys(RATING_LABELS), ["loved", "liked", "fine"]);
  assert.equal(RATING_LABELS.fine, "Not for me");
});

test("only the playing book becoming finished is a reason to ask", async () => {
  const { finishedWhilePlaying } = await import("../src/bookRating.ts");
  const playing = book("playing", "finished", NOW);
  const other = book("other", "finished", NOW);
  assert.equal(finishedWhilePlaying(new Set(), [playing, other], "playing"), true);
  // The first load of the library is not a finish.
  assert.equal(finishedWhilePlaying(null, [playing], "playing"), false);
  // Marking some other book finished is not one either.
  assert.equal(finishedWhilePlaying(new Set(), [book("playing", "inProgress", NOW), other], "playing"), false);
  assert.equal(finishedWhilePlaying(new Set(["playing"]), [playing], "playing"), false);
  assert.equal(finishedWhilePlaying(new Set(), [other], null), false);
});
