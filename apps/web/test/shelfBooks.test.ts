import assert from "node:assert/strict";
import { test } from "node:test";
import { compactProgressLabel, readingStatus } from "../src/bookProgress.ts";
import type { buildCarLibrarySnapshot } from "../src/carLibrary.ts";
import type { cacheLibrary, downloadBookForOffline, getActiveBookBackgroundDownloads, isBookDownloaded } from "../src/offline.ts";
import { booksInProgress } from "../src/readingQueue.ts";
import * as reliability from "../src/reliability.ts";
import { nextShelfBooks, type ShelfBook } from "../src/shelfBooks.ts";
import type { Book, Progress } from "../src/types.ts";
import type { useBookCompletion } from "../src/useBookCompletion.ts";
import type { useCarPlay } from "../src/useCarPlay.ts";
import type { useOfflineDownloads } from "../src/useOfflineDownloads.ts";
import type { usePlaybackControls } from "../src/usePlaybackControls.ts";
import type { usePlayerNavigation } from "../src/usePlayerNavigation.ts";
import type { useProgressSync } from "../src/useProgressSync.ts";
import { loadHook } from "./hookHarness.ts";
import { library } from "./performance/fixtures.ts";
import { check, fc } from "./propertyCheck.ts";

const bookProgressLabel = loadHook("formatting", { "./reliability": reliability, "./api": {} }, "bookProgressLabel");

// Checked by `npm run typecheck`: a shelf book does not fit anywhere that
// plays, resumes, saves, downloads, caches or feeds the car. Loosening one of
// these to accept it turns its entry into a type error.
type Refuses<Wanted> = ShelfBook extends Wanted ? "a shelf book fits here" : "refused";
type Controls = ReturnType<typeof usePlaybackControls>;
type Downloads = ReturnType<typeof useOfflineDownloads>;
type Arg<F extends (...args: never[]) => unknown, N extends number = 0> = Parameters<F>[N];
const refused: {
  play: Refuses<Arg<Controls["playSelectedBook"]>>;
  resume: Refuses<Arg<Controls["resumeSelectedBook"]>>;
  preview: Refuses<Arg<Controls["continuePreview"]>>;
  seek: Refuses<Arg<Controls["seekBookPositionInBook"]>>;
  lastKnownProgress: Refuses<Arg<Arg<typeof usePlaybackControls>["lastKnownProgressFor"]>>;
  playing: Refuses<Arg<typeof usePlaybackControls>["playbackBook"]>;
  open: Refuses<Arg<ReturnType<typeof usePlayerNavigation>["selectBook"]>>;
  finish: Refuses<Arg<ReturnType<typeof useBookCompletion>["changeBookCompletion"]>>;
  save: Refuses<Arg<ReturnType<typeof useProgressSync>["storeCanonicalServerProgress"]>>;
  download: Refuses<Arg<Downloads["downloadForOffline"]>>;
  removeDownload: Refuses<Arg<Downloads["removeOfflineDownload"]>>;
  startDownload: Refuses<Arg<typeof downloadBookForOffline>>;
  downloaded: Refuses<Arg<typeof isBookDownloaded>>;
  reattachDownloads: Refuses<Arg<typeof getActiveBookBackgroundDownloads>[number]>;
  offlineLibrary: Refuses<Arg<typeof cacheLibrary, 1>[number]>;
  car: Refuses<Arg<typeof useCarPlay>["books"][number]>;
  carFeed: Refuses<Arg<typeof buildCarLibrarySnapshot>["books"][number]>;
} = {
  play: "refused", resume: "refused", preview: "refused", seek: "refused", lastKnownProgress: "refused",
  playing: "refused", open: "refused", finish: "refused", save: "refused", download: "refused",
  removeDownload: "refused", startDownload: "refused", downloaded: "refused", reattachDownloads: "refused",
  offlineLibrary: "refused", car: "refused", carFeed: "refused"
};

const HOURS = 3600;

/** What a progress save does to one book, through the same summary the app uses. */
function at(book: Book, position: number, over: Partial<Progress> = {}): Book {
  return {
    ...book,
    progress: reliability.summarizeBookProgress(book, {
      bookId: book.id, trackId: book.tracks[0]?.id ?? "", positionSeconds: position, bookPositionSeconds: position,
      durationSeconds: null, updatedAt: String(1_800_000_000 + position), ...over
    })
  };
}

/** A ten hour book per entry, that many seconds in, or never opened. */
const shelf = (...positions: Array<number | null>): Book[] => library(positions.length).map((book, index) => {
  const unopened = { ...book, durationSeconds: 10 * HOURS, progress: null };
  const position = positions[index];
  return position === null ? unopened : at(unopened, position);
});

const save = (books: Book[], index: number, position: number, over?: Partial<Progress>) =>
  books.map((book, each) => each === index ? at(book, position, over) : book);

test("a shelf book carries no listening position, in its type or in the object", () => {
  assert.ok(Object.values(refused).every((answer) => answer === "refused"));
  const [shown] = nextShelfBooks(null, shelf(1234)).shown;
  assert.deepEqual(Object.keys(shown.progress!).sort(), ["percentComplete", "recency", "remainingSeconds", "status"]);
  assert.ok(!JSON.stringify(shown.progress).includes("1234"));
});

test("a minute of two-second saves redraws the shelf once, and only the playing row", () => {
  let books = shelf(null, 100, 5000, null);
  let state = nextShelfBooks(null, books);
  // Playing the book makes it the last one listened to, which the queue shows.
  books = save(books, 1, 102, { updatedAt: "1900000000" });
  state = nextShelfBooks(state, books);
  let redraws = 0;
  for (let second = 4; second <= 62; second += 2) {
    books = save(books, 1, 100 + second, { updatedAt: String(1_900_000_000 + second) });
    const before = state.shown;
    state = nextShelfBooks(state, books);
    if (state.shown === before) continue;
    redraws += 1;
    assert.deepEqual(state.shown.map((book, index) => book === before[index]), [true, false, true, true]);
  }
  assert.equal(redraws, 1);
});

test("the media clock's renders between saves do no work", () => {
  const books = shelf(100, 5000);
  const state = nextShelfBooks(null, books);
  assert.equal(nextShelfBooks(state, books), state);
});

test("a server that leaves out the time left and percentage shows the same row", () => {
  const books = shelf(100).map((book) => ({ ...book, progress: { ...book.progress!, remainingSeconds: undefined, percentComplete: undefined } }));
  const [shown] = nextShelfBooks(null, JSON.parse(JSON.stringify(books))).shown;
  assert.equal(bookProgressLabel(shown), "In progress");
  assert.equal(compactProgressLabel(shown), "Started");
});

type Step = (books: Book[], now: number) => Book[];
const which = fc.nat(5);
const position = fc.oneof(fc.double({ min: 0, max: 10 * HOURS, noNaN: true }), fc.constantFrom(0, 0.4, 59.9, 60, 35_990, 36_000));
const change = (index: number, edit: (book: Book) => Book): Step =>
  (books) => books.map((book, each) => each === index % books.length ? edit(book) : book);
const spot = (book: Book) => book.progress?.bookPositionSeconds ?? 0;
const progressStep: fc.Arbitrary<Step> = fc.oneof(
  // The two-second save, rewinds from a fraction of a second to across tracks, and jumps ahead.
  fc.tuple(which, fc.oneof(fc.double({ min: 1.5, max: 3, noNaN: true }), fc.double({ min: -2, max: 0, noNaN: true }), fc.integer({ min: -9000, max: 9000 })))
    .map(([index, by]): Step => (books, now) => change(index, (book) => at(book, Math.max(0, spot(book) + by), { updatedAt: String(now) }))(books, now)),
  // Another device, or an offline save replayed late: any position, stamped at any time.
  fc.tuple(which, position, fc.integer({ min: 1_700_000_000, max: 1_900_000_000 }))
    .map(([index, to, when]) => change(index, (book) => at(book, to, { updatedAt: String(when) }))),
  fc.tuple(which, fc.boolean()).map(([index, finishedOverride]) => change(index, (book) => at(book, spot(book), { finishedOverride }))),
  which.map((index) => change(index, (book) => ({ ...book, progress: null })))
);
const libraryStep: fc.Arbitrary<Step> = fc.oneof(
  // A refresh, a sign-in as someone else, another server, an emptied shelf.
  fc.constant<Step>((books) => structuredClone(books)),
  fc.array(fc.option(position), { maxLength: 6 }).map((positions): Step => () => shelf(...positions)),
  fc.constant<Step>((books) => [...books].reverse()),
  fc.constant<Step>((books) => books.slice(1)),
  which.map((index) => change(index, (book) => ({ ...book, title: `${book.title}!` }))),
  which.map((index) => change(index, (book) => ({ ...book, durationSeconds: null, tracks: [] })))
);

test("property: after any run of changes the shelf is exactly what a full redraw would show", () => {
  check(fc.property(
    fc.array(fc.option(position), { minLength: 1, maxLength: 6 }),
    fc.array(fc.oneof({ weight: 4, arbitrary: progressStep }, { weight: 1, arbitrary: libraryStep }), { maxLength: 25 }),
    (positions, steps) => {
      let books = shelf(...positions);
      let state = nextShelfBooks(null, books);
      steps.forEach((step, tick) => {
        books = step(books, 1_800_100_000 + tick * 2);
        const before = state.shown;
        state = nextShelfBooks(state, books);
        assert.deepEqual(state.shown, nextShelfBooks(null, books).shown);
        // The rows read as they would from the library itself.
        const row = (book: Book | ShelfBook) => [book.title, readingStatus(book), bookProgressLabel(book), compactProgressLabel(book)];
        assert.deepEqual(state.shown.map(row), books.map(row));
        const recent = books.filter((book) => book.progress?.status === "inProgress")
          .sort((a, b) => reliability.progressTimestamp(b.progress!.updatedAt) - reliability.progressTimestamp(a.progress!.updatedAt));
        assert.deepEqual(booksInProgress(state.shown).map((book) => book.id), recent.map((book) => book.id));
        state.shown.forEach((book, index) => {
          const percent = books[index].progress?.percentComplete;
          if (percent != null) assert.ok(Math.abs(book.progress!.percentComplete! - percent) <= 0.5);
        });
        // And nothing redraws for a list that came out row for row the same.
        if (before.length === state.shown.length && before.every((book, index) => book === state.shown[index])) {
          assert.equal(state.shown, before);
        }
      });
    }
  ));
});
