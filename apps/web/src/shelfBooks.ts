import { useRef } from "react";
import { compactProgressLabel, readingStatus } from "./bookProgress";
import { bookProgressLabel } from "./formatting";
import type { Book } from "./types";

/** The longest a playing book's place on the shelf may trail the player. */
const SHELF_PROGRESS_MAX_AGE_MS = 60_000;

type ShelfBooks = {
  /** The library this was last checked against. */
  books: Book[];
  /** What the shelf draws: `books`, or an earlier copy that looks the same. */
  shown: Book[];
  shownAt: number;
  playingBookId: string | null;
  /** The playing book's position in `books`. */
  position: number;
};

/** Whether only the listening position moved, and no row would read differently for it. */
function looksTheSame(shown: Book, book: Book) {
  for (const key of new Set([...Object.keys(shown), ...Object.keys(book)]) as Set<keyof Book>) {
    if (key !== "progress" && shown[key] !== book[key]) return false;
  }
  return readingStatus(shown) === readingStatus(book)
    && bookProgressLabel(shown) === bookProgressLabel(book)
    && compactProgressLabel(shown) === compactProgressLabel(book);
}

/**
 * Keeps the shelf's copy of the library while the only thing that changed is
 * the playing book moving forward without changing what its row says. Anything
 * else (a pause, another book, a rewind, a finish, a refresh) shows at once.
 */
export function nextShelfBooks(held: ShelfBooks | null, books: Book[], playingBookId: string | null, now: number): ShelfBooks {
  if (held?.books === books && held.playingBookId === playingBookId) return held;
  const position = books.find((book) => book.id === playingBookId)?.progress?.bookPositionSeconds ?? 0;
  const keep = !!held
    && playingBookId !== null
    && held.playingBookId === playingBookId
    // Positions are rounded on their way through the server; a rewind is not.
    && position > held.position - 1
    && now - held.shownAt < SHELF_PROGRESS_MAX_AGE_MS
    && held.shown.length === books.length
    && held.shown.every((shown, index) => {
      const book = books[index];
      return shown === book || (shown.id === playingBookId && looksTheSame(shown, book));
    });
  return keep
    ? { ...held, books, position }
    : { books, shown: books, shownAt: now, playingBookId, position };
}

/**
 * The library as the shelf draws it. Playback saves the listening position
 * every two seconds and each save rebuilds `books`; sorting, filtering and
 * drawing a large shelf that often stalls the page.
 *
 * The playing book's position in here can be up to a minute old. Draw from it,
 * but look a book up in `books` by id before playing or resuming it.
 */
export function useShelfBooks(books: Book[], playingBookId: string | null): Book[] {
  const held = useRef<ShelfBooks | null>(null);
  held.current = nextShelfBooks(held.current, books, playingBookId, performance.now());
  return held.current.shown;
}
