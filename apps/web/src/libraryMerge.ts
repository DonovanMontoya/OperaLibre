import type { Book } from "./types";
import { deviceBookMatchesServer, normalizedAsin, normalizedBookTitle, progressTimestamp, serverRevisionFromSummary } from "./reliability.ts";
import { mergeDeviceReadingFiles } from "./deviceEpub.ts";

function editionCandidates(books: Book[]) {
  const titles = new Map<string, Book[]>();
  const asins = new Map<string, Book[]>();
  function add(index: Map<string, Book[]>, key: string, book: Book) {
    const group = index.get(key);
    if (group) group.push(book);
    else index.set(key, [book]);
  }
  for (const book of books) {
    add(titles, normalizedBookTitle(book.title), book);
    const asin = normalizedAsin(book.asin);
    if (asin) add(asins, asin, book);
  }

  return (book: Book) => {
    const byTitle = titles.get(normalizedBookTitle(book.title)) ?? [];
    const asin = normalizedAsin(book.asin);
    // An ASIN can match across different titles. Copies without one still
    // need the title and track checks, even when an ASIN match exists.
    if (!asin) return byTitle;
    return [...(asins.get(asin) ?? []), ...byTitle.filter((copy) => !normalizedAsin(copy.asin))];
  };
}

/** Attach an equivalent device copy without hiding ambiguous editions. */
export function mergeLibraryBooks(serverBooks: Book[], deviceBooks: Book[]): Book[] {
  const onDevice = deviceBooks.length ? editionCandidates(deviceBooks) : null;
  const onServer = onDevice ? editionCandidates(serverBooks) : null;
  const unmatched = new Set(deviceBooks.map((book) => book.id));
  const merged = serverBooks.map((serverBook) => {
    const candidates = onDevice?.(serverBook).filter((candidate) =>
      unmatched.has(candidate.id) && deviceBookMatchesServer(candidate, serverBook)
    );
    if (candidates?.length !== 1) return { ...serverBook, tags: serverBook.tags ?? [], source: "server" as const };
    const deviceBook = candidates[0];
    if (onServer?.(deviceBook).filter((candidate) => deviceBookMatchesServer(deviceBook, candidate)).length !== 1) {
      return { ...serverBook, tags: serverBook.tags ?? [], source: "server" as const };
    }
    unmatched.delete(deviceBook.id);
    const deviceProgressIsNewer = !!deviceBook.progress && (
      !serverBook.progress || progressTimestamp(deviceBook.progress.updatedAt) > progressTimestamp(serverBook.progress.updatedAt)
    );
    const serverRevision = serverRevisionFromSummary(serverBook.progress);
    const deviceRevision = deviceBook.progress?.serverUpdatedAt;
    const latestServerRevision = deviceRevision && (!serverRevision || progressTimestamp(deviceRevision) > progressTimestamp(serverRevision))
      ? deviceRevision : serverRevision;
    return {
      ...serverBook,
      ...mergeDeviceReadingFiles(serverBook, deviceBook),
      tags: serverBook.tags ?? [],
      source: "server" as const,
      deviceBookId: deviceBook.id,
      // Displaying the device position must not discard the server revision
      // just observed by the shelf, or turn its local clock into that revision.
      progress: deviceProgressIsNewer
        ? { ...deviceBook.progress!, serverUpdatedAt: latestServerRevision ?? null, finishedMarkedAt: serverBook.progress?.finishedMarkedAt }
        : serverBook.progress,
      tracks: serverBook.tracks.map((track, index) => ({ ...track, localFilePath: deviceBook.tracks[index]?.localFilePath }))
    };
  });
  return [...merged, ...deviceBooks.filter((book) => unmatched.has(book.id))];
}

/** An upload adds files; it must not roll back playback that advanced during the request. */
export function libraryAfterUpload(current: Book[], serverBooks: Book[], deviceBooks: Book[]): Book[] {
  const previous = new Map(current.map((book) => [book.id, book]));
  return mergeLibraryBooks(serverBooks, deviceBooks).map((book) => {
    const progress = previous.get(book.id)?.progress;
    return progress && (!book.progress || progressTimestamp(progress.updatedAt) > progressTimestamp(book.progress.updatedAt))
      ? { ...book, progress }
      : book;
  });
}
