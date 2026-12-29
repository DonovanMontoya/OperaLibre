import type { Book, BookProgress, Track } from "../src/types.ts";

// Complete records for tests that only care about a few fields. Each returns
// the real type without a cast, so a new required field, a renamed one or a
// wrong value fails typecheck here instead of passing as a partial object.
// Optional fields are left off, as an older server would leave them.

/** A server book with nothing known about it but its name, plus `overrides`. */
export function testBook(overrides: Partial<Book> = {}): Book {
  return {
    id: "book",
    title: "Book",
    author: null,
    narrator: null,
    durationSeconds: null,
    trackCount: overrides.tracks?.length ?? 0,
    coverArtUrl: null,
    coverArtContentType: null,
    description: null,
    genres: [],
    tags: [],
    publishedDate: null,
    asin: null,
    addedAt: "2026-01-01T00:00:00Z",
    readingFile: null,
    syncFile: null,
    chapters: [],
    metadata: {},
    tracks: [],
    progress: null,
    ...overrides
  };
}

export function testTrack(overrides: Partial<Track> = {}): Track {
  return {
    id: "track",
    title: "Track",
    fileName: "track.mp3",
    index: 0,
    durationSeconds: null,
    streamUrl: "/track.mp3",
    ...overrides
  };
}

/** Progress as the shelf lists it on a book. */
export function testBookProgress(overrides: Partial<BookProgress> = {}): BookProgress {
  return {
    status: "notStarted",
    bookPositionSeconds: 0,
    durationSeconds: null,
    remainingSeconds: null,
    percentComplete: null,
    updatedAt: "2026-01-01T00:00:00Z",
    ...overrides
  };
}
