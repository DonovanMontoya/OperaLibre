import { coverMediaKind } from "./bookCover.ts";
import { assertWholeBody, optionalCompanionDownload } from "./companionCache.ts";
import type { Book } from "./types";
import { offlineCompanions } from "./offlineReadiness.ts";
import { holdStaleBuildReload } from "./staleBuild.ts";

/**
 * Browser download storage. Tracks are stored one by one, and a record exists
 * only once its whole track is stored, so a book counts as downloaded only
 * when every track has one (`isBookDownloaded`). A connection that drops part
 * way keeps the tracks already stored, and the next attempt skips them and
 * resumes from the first missing one: on a weak link a long book would
 * otherwise start again from nothing each time. Cancelling, or storage
 * refusing a write, removes the unfinished book's audio instead, since a
 * partial book is not shown as downloaded and nothing else would clear it.
 */
export async function downloadWebBook(
  book: Pick<Book, "tracks" | "coverArtUrl" | "companions" | "syncFile"> & Partial<Pick<Book, "readingFile">>,
  resolveUrl: (path: string) => string,
  save: (kind: string, blob: Blob) => Promise<void>,
  remove: (kind: string) => Promise<void>,
  onProgress: (completed: number, total: number) => void,
  signal?: AbortSignal,
  exists: (kind: string) => Promise<boolean> = async () => false
) {
  // A reload onto a new frontend build would cut the download off.
  const release = holdStaleBuildReload();
  try {
    await storeWebBook(book, resolveUrl, save, remove, onProgress, signal, exists);
  } finally {
    release();
  }
}

async function storeWebBook(
  book: Parameters<typeof downloadWebBook>[0],
  resolveUrl: (path: string) => string,
  save: (kind: string, blob: Blob) => Promise<void>,
  remove: (kind: string) => Promise<void>,
  onProgress: (completed: number, total: number) => void,
  signal: AbortSignal | undefined,
  exists: (kind: string) => Promise<boolean>
) {
  const total = book.tracks.length;
  // Records written by this attempt, which a cancel or a refused write removes.
  const written: string[] = [];
  const storageErrors = new WeakSet<object>();
  let downloadedCover: Blob | null = null;
  async function download(kind: string, url: string, label: string) {
    signal?.throwIfAborted();
    if (await exists(kind)) return;
    signal?.throwIfAborted();
    const response = await fetch(resolveUrl(url), { signal });
    if (!response.ok) throw new Error(`Could not download ${label} (${response.status}).`);
    const blob = await response.blob();
    assertWholeBody(response, blob.size);
    signal?.throwIfAborted();
    try {
      await save(kind, blob);
    } catch (error) {
      if (error && typeof error === "object") storageErrors.add(error);
      throw error;
    }
    written.push(kind);
    if (kind === coverMediaKind(book)) downloadedCover = blob;
    signal?.throwIfAborted();
  }

  const trackKinds = book.tracks.map((track) => `track:${track.id}`);
  // Tracks an earlier attempt that lost its connection left behind, or every
  // track of a book whose audio is already complete.
  let resumed: string[] = [];
  let missingAudio = false;
  try {
    signal?.throwIfAborted();
    const present = await Promise.all(trackKinds.map((kind) => exists(kind)));
    resumed = trackKinds.filter((_, index) => present[index]);
    missingAudio = resumed.length < trackKinds.length;
    let completed = 0;
    for (const [index, track] of book.tracks.entries()) {
      if (!present[index]) await download(trackKinds[index], track.downloadUrl ?? track.streamUrl, track.title);
      onProgress(++completed, total);
    }
    // Covers, ebooks and sync maps are optional; cancellation is not.
    if (book.coverArtUrl) {
      await optionalCompanionDownload(
        () => download(coverMediaKind(book), book.coverArtUrl!, "cover art"), signal
      );
    }
    for (const companion of offlineCompanions({ ...book, readingFile: book.readingFile ?? null })) {
      await optionalCompanionDownload(
        () => download(`companion:${companion.id}`, companion.url, companion.fileName), signal
      );
    }
    if (book.syncFile) {
      await optionalCompanionDownload(
        () => download("sync", book.syncFile!.url, "read-along sync"), signal
      );
    }
    signal?.throwIfAborted();
  } catch (error) {
    const lostConnection = !signal?.aborted && !(error && typeof error === "object" && storageErrors.has(error));
    if (!lostConnection) {
      // A book whose audio was already complete keeps it: this attempt only
      // fetched its extras. Otherwise nothing of the unfinished book stays.
      const discard = missingAudio ? [...written, ...resumed] : written;
      await Promise.all(discard.map((key) => remove(key).catch(() => undefined)));
    }
    throw error;
  }
  // Keep the last complete download available if newer server artwork has not
  // been downloaded yet. This optional alias must never fail or roll back audio.
  if (downloadedCover && coverMediaKind(book) !== "cover") {
    await save("cover", downloadedCover).catch(() => undefined);
  }
}
