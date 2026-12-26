import assert from "node:assert/strict";
import { test } from "node:test";
import * as bookProgress from "../src/bookProgress.ts";
import * as reliability from "../src/reliability.ts";
import type { Book, Progress } from "../src/types.ts";
import { loadHook } from "./hookHarness.ts";
import { library } from "./performance/fixtures.ts";

const bookProgressLabel = loadHook("formatting", { "./reliability": reliability, "./api": {} }, "bookProgressLabel");
const nextShelfBooks: (...args: any[]) => Shelf = loadHook("shelfBooks", {
  react: { useRef: () => ({}) },
  "./bookProgress": bookProgress,
  "./formatting": { bookProgressLabel }
}, "nextShelfBooks");
type Shelf = { books: Book[]; shown: Book[] };
const next = (held: Shelf | null, books: Book[], playingBookId: string | null, now: number) =>
  nextShelfBooks(held, books, playingBookId, now);

const HOURS = 3600;

/** A ten hour book per entry, each `position` seconds in, or never opened. */
function shelf(...positions: Array<number | null>): Book[] {
  return library(positions.length).map((book, index) => at({ ...book, durationSeconds: 10 * HOURS, progress: null }, positions[index]));
}

/** What a progress save does to one book, through the same summary the app uses. */
function at(book: Book, position: number | null, over: Partial<Progress> = {}): Book {
  if (position === null) return book;
  return {
    ...book,
    progress: reliability.summarizeBookProgress(book, {
      bookId: book.id, trackId: book.tracks[0]?.id ?? "", positionSeconds: position, bookPositionSeconds: position,
      durationSeconds: null, updatedAt: String(1_800_000_000 + position), ...over
    })
  };
}

const save = (books: Book[], id: string, position: number, over?: Partial<Progress>) =>
  books.map((book) => book.id === id ? at(book, position, over) : book);

test("a minute of two-second saves redraws the shelf only when the time left changes", () => {
  let books = shelf(null, 100, 5000, null);
  const id = books[1].id;
  let state = next(null, books, id, 0);
  let redraws = 0;
  for (let second = 2; second <= 60; second += 2) {
    books = save(books, id, 100 + second);
    const before = state.shown;
    state = next(state, books, id, second * 1000 - 1000);
    if (state.shown !== before) redraws += 1;
    const shown = state.shown[1];
    assert.equal(bookProgressLabel(shown), bookProgressLabel(books[1]), `row text at ${second} s`);
    assert.equal(shown.progress!.status, books[1].progress!.status);
    assert.equal(state.books, books, "the library itself is never replaced");
  }
  assert.equal(redraws, 1);
});

test("pausing, switching books, rewinding, finishing and marking unplayed all show at once", () => {
  const start = shelf(100, 5000);
  const [first, second] = start.map((book) => book.id);
  const playing = next(null, start, first, 0);
  const moved = save(start, first, 104);
  const holding = next(playing, moved, first, 2000);
  assert.equal(holding.shown, start, "precondition: the save alone is held back");

  assert.equal(next(holding, moved, null, 2100).shown, moved, "pause");
  assert.equal(next(holding, moved, second, 2100).shown, moved, "another book");
  const finished = save(moved, first, 106, { finishedOverride: true });
  assert.equal(next(holding, finished, first, 4000).shown, finished, "finish");
  const reset = moved.map((book) => book.id === first ? { ...book, progress: null } : book);
  assert.equal(next(holding, reset, first, 4000).shown, reset, "mark as not started");

  // Still ahead of the copy on the shelf, so only the previous save shows it.
  const ahead = next(holding, save(start, first, 118), first, 4000);
  assert.equal(ahead.shown, start);
  const rewound = save(start, first, 108);
  assert.equal(next(ahead, rewound, first, 4100).shown, rewound, "rewind");
});

test("the first position saved for a new book shows at once", () => {
  const books = shelf(null, 50);
  const playing = next(null, books, books[0].id, 0);
  const started = save(books, books[0].id, 2);
  assert.equal(next(playing, started, books[0].id, 2000).shown, started);
});

test("a change to any other book, or to anything but progress, shows at once", () => {
  const books = shelf(100, 5000);
  const id = books[0].id;
  const playing = next(null, books, id, 0);
  const elsewhere = save(books, books[1].id, 5002);
  assert.equal(next(playing, elsewhere, id, 100).shown, elsewhere, "another device moved another book");
  const renamed = books.map((book) => book.id === id ? { ...book, title: "New title" } : book);
  assert.equal(next(playing, renamed, id, 100).shown, renamed);
  const gained = books.map((book) => book.id === id ? { ...book, deviceBookId: "device:1" } : book);
  assert.equal(next(playing, gained, id, 100).shown, gained, "a field the old copy did not have");
  assert.equal(next(playing, books.slice(1), id, 100).shown.length, 1, "a removed book");
  const reordered = [...books].reverse();
  assert.equal(next(playing, reordered, id, 100).shown, reordered);
});

test("a book of unknown length still refreshes within about a minute", () => {
  let books = shelf(100).map((book) => at({ ...book, durationSeconds: null, tracks: [] }, 100));
  const id = books[0].id;
  let state = next(null, books, id, 0);
  let trailed = 0;
  for (let second = 2; second <= 300; second += 2) {
    books = save(books, id, 100 + second);
    state = next(state, books, id, second * 1000);
    trailed = Math.max(trailed, 100 + second - state.shown[0].progress!.bookPositionSeconds);
  }
  assert.ok(trailed > 30 && trailed < 60, `trailed by ${trailed} s`);
});

test("the media clock's renders between saves do no work", () => {
  const books = shelf(100, 5000);
  const state = next(null, books, books[0].id, 0);
  assert.equal(next(state, books, books[0].id, 500_000), state);
});
