import type { BookRating } from "./api.ts";
import type { Book } from "./types.ts";

/**
 * The three answers to "How was it?": a heart, a thumbs up and a thumbs down.
 * The thumbs down travels as "fine", the word 0.5.8 used for its lowest
 * answer, so older apps and servers keep understanding it.
 */
export const RATING_LABELS: Record<BookRating, string> = {
  loved: "Loved it",
  liked: "Liked it",
  fine: "Not for me"
};

export const RATING_ORDER: readonly BookRating[] = ["loved", "liked", "fine"];

/** Sent on window when a rating is saved, so every place showing it agrees. */
export const BOOK_RATING_EVENT = "operalibre:book-rating";

export type BookRatingChange = { bookId: string; rating: BookRating | null };

export function announceBookRating(change: BookRatingChange) {
  window.dispatchEvent(new CustomEvent<BookRatingChange>(BOOK_RATING_EVENT, { detail: change }));
}

/** Only a finish this recent is worth asking about. */
export const RATING_PROMPT_WINDOW_MS = 14 * 24 * 60 * 60 * 1000;

/** Books whose prompt was shown, remembered per server and listener. */
const RATING_PROMPT_SEEN_LIMIT = 200;

export function ratingPromptSeenKey(serverKey: string, userId: string) {
  return `operalibre.ratingPrompt.seen.${serverKey}.${userId}`;
}

function progressTimeMs(value: string | undefined): number | null {
  if (!value) return null;
  const numeric = Number(value);
  if (Number.isFinite(numeric) && numeric > 0) return numeric;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : null;
}

/**
 * The one book worth asking about: the listener's most recent finish, if it
 * came within the window and has not been asked about before. Only the newest
 * counts, so the first launch after an update does not walk through every
 * book ever finished.
 */
export function pickRatingPromptBook(
  books: readonly Book[],
  { nowMs, seen, windowMs = RATING_PROMPT_WINDOW_MS }: { nowMs: number; seen: ReadonlySet<string>; windowMs?: number }
): Book | null {
  let newest: { book: Book; at: number } | null = null;
  for (const book of books) {
    if (book.source === "device" || book.progress?.status !== "finished") continue;
    const at = progressTimeMs(book.progress.updatedAt);
    if (at === null || nowMs - at > windowMs || at - nowMs > windowMs) continue;
    if (!newest || at > newest.at) newest = { book, at };
  }
  if (!newest || seen.has(newest.book.id)) return null;
  return newest.book;
}

export function readRatingPromptSeen(key: string): Set<string> {
  try {
    const parsed: unknown = JSON.parse(window.localStorage.getItem(key) ?? "[]");
    return new Set(Array.isArray(parsed) ? parsed.filter((id): id is string => typeof id === "string") : []);
  } catch {
    return new Set();
  }
}

export function rememberRatingPromptSeen(key: string, bookId: string) {
  try {
    const ids = [...readRatingPromptSeen(key)].filter((id) => id !== bookId);
    ids.push(bookId);
    window.localStorage.setItem(key, JSON.stringify(ids.slice(-RATING_PROMPT_SEEN_LIMIT)));
  } catch {
    // Without storage the prompt is still shown at most once per session.
  }
}

/**
 * Whether a change in the library is a reason to ask: the book that was
 * playing has just become finished. Marking other books finished by hand,
 * or the first load of the library, is not.
 */
export function finishedWhilePlaying(
  previousFinished: ReadonlySet<string> | null,
  books: readonly Book[],
  playbackBookId: string | null
): boolean {
  if (!previousFinished || !playbackBookId || previousFinished.has(playbackBookId)) return false;
  return books.some((book) => book.id === playbackBookId && book.progress?.status === "finished");
}
