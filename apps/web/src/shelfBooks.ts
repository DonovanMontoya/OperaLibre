import { useRef } from "react";
import { readingStatus } from "./bookProgress.ts";
import { progressTimestamp } from "./reliability.ts";
import type { Book, BookInfo, BookProgress } from "./types.ts";

/**
 * Everything the shelf may know about a book's progress. Each value moves in
 * the steps a reader can see, so a save that changes none of them leaves the
 * shelf alone. A row that needs more has to add it here, and what is here is
 * always compared, so it can never show late.
 */
type ShelfProgress = Pick<BookProgress, "status"> & {
  /** Rounded up to the minute, as the row words it. */
  remainingSeconds: number | null;
  /** A whole number. */
  percentComplete: number | null;
  /** Place among the books in progress, 0 being the last one listened to. */
  recency: number | null;
};

/**
 * A book as the shelf draws it. It holds no listening position, so it is not a
 * `Book` and cannot be handed to anything that plays, resumes, saves or caches
 * one. Look the book up by id instead.
 */
export type ShelfBook = BookInfo & { progress: ShelfProgress | null };

type ShelfBooks = {
  books: readonly Book[];
  shown: ShelfBook[];
  recency: Recency;
};

type Recency = {
  /** Indexes of the books in progress, the last one listened to first. */
  order: number[];
  /** Each index's place in `order`. */
  places: ReadonlyMap<number, number>;
};

const inProgress = (book: Book | undefined) => !!book && readingStatus(book) === "inProgress";
const listenedAt = (book: Book) => progressTimestamp(book.progress!.updatedAt);

/** Whether `order` is still what sorting `books` again would give. */
function stillInOrder(order: number[], books: readonly Book[]) {
  let count = 0;
  for (const book of books) if (inProgress(book)) count += 1;
  if (count !== order.length) return false;
  let before = Infinity;
  for (let place = 0; place < order.length; place += 1) {
    const book = books[order[place]];
    if (!inProgress(book)) return false;
    const at = listenedAt(book);
    if (at > before || (at === before && order[place] < order[place - 1])) return false;
    before = at;
  }
  return true;
}

function recencyOf(books: readonly Book[]): Recency {
  const order = books.flatMap((book, index) => inProgress(book) ? [index] : [])
    .sort((a, b) => listenedAt(books[b]) - listenedAt(books[a]) || a - b);
  return { order, places: new Map(order.map((index, place) => [index, place])) };
}

function shelfBook(book: Book, recency: number | null): ShelfBook {
  const progress = book.progress;
  return {
    ...book,
    progress: progress ? {
      status: progress.status,
      // Missing, not only null, on some older servers.
      remainingSeconds: progress.remainingSeconds == null ? null : Math.ceil(progress.remainingSeconds / 60) * 60,
      percentComplete: progress.percentComplete == null ? null : Math.round(progress.percentComplete),
      recency
    } : null
  };
}

function sameFields<T extends object>(a: T, b: T) {
  for (const key in a) if (!Object.is(a[key], b[key])) return false;
  for (const key in b) if (!(key in a)) return false;
  return true;
}

function sameShelfBook({ progress: a, ...before }: ShelfBook, { progress: b, ...after }: ShelfBook) {
  return sameFields(before, after) && (a && b ? sameFields(a, b) : a === b);
}

/**
 * The shelf's books for `books`. A row keeps its identity while nothing it
 * draws has changed, and so does the list while no row has.
 */
export function nextShelfBooks(held: ShelfBooks | null, books: readonly Book[]): ShelfBooks {
  if (held?.books === books) return held;
  const recency = held && stillInOrder(held.recency.order, books) ? held.recency : recencyOf(books);
  const shown = books.map((book, index) => {
    const before = held?.shown[index];
    if (before && held.books[index] === book && held.recency === recency) return before;
    const next = shelfBook(book, recency.places.get(index) ?? null);
    return before && sameShelfBook(before, next) ? before : next;
  });
  const same = held?.shown.length === shown.length && shown.every((book, index) => book === held.shown[index]);
  return { books, shown: same ? held.shown : shown, recency };
}

/**
 * The library as the shelf draws it. Playback saves the listening position
 * every two seconds and each save rebuilds `books`; sorting, filtering and
 * drawing a large shelf that often stalls the page.
 */
export function useShelfBooks(books: Book[]): ShelfBook[] {
  const held = useRef<ShelfBooks | null>(null);
  held.current = nextShelfBooks(held.current, books);
  return held.current.shown;
}
