import type { AuthUser, Book } from "./types";
import { cacheLibrary, cancelBookOfflineDownload, downloadBookForOffline, downloadCandidates, getBookOfflineReadiness, isBookDownloaded, removeBookDownload } from "./offline";
import { getServerStorageKey, mediaUrl } from "./api";
import { offlineDownloadMessage, type OfflineReadiness } from "./offlineReadiness";
import { errorMessage } from "./formatting";
import { type Dispatch, type RefObject, type SetStateAction, useEffect, useMemo, useRef, useState } from "react";
import { importAudiobookFromDevice, removeDeviceBook } from "./localLibrary";
import type { ServerCapabilities } from "./serverCapabilities";
import type { DeviceNotice } from "./ConfirmDialogs";
import type { DeviceDownloadActivity } from "./SettingsCards";
import type { LibrarySource } from "./shelfSort";
import type { NativeTab } from "./nativeTabs";

/** Whether both lists hold the same books with the same file records behind them. */
function sameOfflineFiles(previous: Book[], books: Book[]) {
  return previous.length === books.length && previous.every((before, index) => {
    const book = books[index];
    return before === book || (before.id === book.id
      && before.tracks === book.tracks
      && before.readingFile === book.readingFile
      && before.companions === book.companions
      && before.syncFile === book.syncFile
      && before.coverArtUrl === book.coverArtUrl);
  });
}

export function useOfflineDownloads({
  audioRef,
  books,
  booksRef,
  capabilities,
  clearPlaybackSession,
  currentUser,
  downloadStatus,
  loadBooks,
  pausePlayback,
  persistProgress,
  playbackBook,
  stopCarPlaybackForRemoval,
  setActiveDownloads,
  setBooks,
  setDeviceImport,
  setDownloadStatus,
  setDownloadedBookIds,
  setLibrarySource,
  setNativeTab,
  setPlaybackBookId,
  setSelectedBookId
}: {
  audioRef: RefObject<HTMLAudioElement | null>;
  books: Book[];
  booksRef: RefObject<Book[]>;
  capabilities: ServerCapabilities;
  clearPlaybackSession: () => void;
  currentUser: AuthUser;
  downloadStatus: DeviceNotice | null;
  loadBooks: () => Promise<void>;
  pausePlayback: (audio: HTMLAudioElement | null | undefined) => void;
  persistProgress: () => Promise<void>;
  playbackBook: Book | null;
  stopCarPlaybackForRemoval: (bookId: string) => Promise<void>;
  setActiveDownloads: Dispatch<SetStateAction<Record<string, DeviceDownloadActivity>>>;
  setBooks: Dispatch<SetStateAction<Book[]>>;
  setDeviceImport: Dispatch<SetStateAction<{ completed: number; total: number; } | null>>;
  setDownloadStatus: Dispatch<SetStateAction<DeviceNotice | null>>;
  setDownloadedBookIds: Dispatch<SetStateAction<Set<string>>>;
  setLibrarySource: Dispatch<SetStateAction<LibrarySource>>;
  setNativeTab: Dispatch<SetStateAction<NativeTab>>;
  setPlaybackBookId: Dispatch<SetStateAction<string | null>>;
  setSelectedBookId: Dispatch<SetStateAction<string | null>>;
}) {
  const downloadAbortControllersRef = useRef<Map<string, AbortController>>(new Map());
  const activeDownloadIdsRef = useRef<Set<string>>(new Set());
  const retryDownloadIdsRef = useRef<Set<string>>(new Set());
  const cancellationsRef = useRef<Map<string, Promise<void>>>(new Map());
  const scanUpdates = useRef<Map<string, OfflineReadiness | null> | null>(null);
  const [readiness, setReadiness] = useState<Record<string, OfflineReadiness>>({});
  const [online, setOnline] = useState(navigator.onLine !== false);
  const scope = getServerStorageKey();
  const scanned = useRef<{ books: Book[]; scope: string; key: string } | null>(null);
  const scanKey = useMemo(() => {
    const last = scanned.current;
    // Every progress save rebuilds `books` around the same files, and spelling
    // out each track of a large library takes long enough to stall the page.
    const key = last?.scope === scope && sameOfflineFiles(last.books, books) ? last.key : JSON.stringify([scope, books.map((book) => [
      book.id, book.tracks.map((track) => [track.id, track.fileName, track.localFilePath]),
      book.readingFile, book.companions, book.syncFile, book.coverArtUrl
    ])]);
    scanned.current = { books, scope, key };
    return key;
  }, [books, scope]);

  useEffect(() => {
    const update = () => setOnline(navigator.onLine !== false);
    window.addEventListener("online", update);
    window.addEventListener("offline", update);
    update();
    return () => {
      window.removeEventListener("online", update);
      window.removeEventListener("offline", update);
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    // A transfer or removal can finish after the key inventory was taken.
    // Its individual check wins over both stages of this scan.
    const updates = new Map<string, OfflineReadiness | null>();
    scanUpdates.current = updates;
    void (async () => {
      // Scan one book at a time so a large shelf cannot flood IndexedDB or
      // the native file bridge. Audio alone decides whether a book plays
      // offline, so publish it before inspecting companions and sync maps.
      const downloaded: Book[] = [];
      const shelf = booksRef.current;
      const candidates = await downloadCandidates(shelf, scope).catch(() => shelf);
      for (const book of candidates) {
        if (cancelled) return;
        if (await isBookDownloaded(book).catch(() => false)) downloaded.push(book);
      }
      if (cancelled) return;
      const ids = new Set(downloaded.map((book) => book.id));
      for (const [id, state] of updates) {
        if (state?.audio) ids.add(id);
        else ids.delete(id);
      }
      setDownloadedBookIds(ids);
      const states: Record<string, OfflineReadiness> = {};
      for (const book of downloaded) {
        if (cancelled) return;
        const state = await getBookOfflineReadiness(book, true).catch(() => null);
        if (state) states[book.id] = state;
      }
      if (cancelled) return;
      for (const [id, state] of updates) {
        if (state) states[id] = state;
        else delete states[id];
      }
      scanUpdates.current = null;
      setReadiness(states);
    })();
    return () => {
      cancelled = true;
      scanUpdates.current = null;
    };
  }, [scanKey, scope, booksRef, setDownloadedBookIds]);

  async function refreshReadiness(book: Book) {
    const state = await getBookOfflineReadiness(book);
    if (getServerStorageKey() !== scope) return state;
    scanUpdates.current?.set(book.id, state);
    setReadiness((existing) => ({ ...existing, [book.id]: state }));
    setDownloadedBookIds((existing) => {
      const next = new Set(existing);
      if (state.audio) next.add(book.id);
      else next.delete(book.id);
      return next;
    });
    return state;
  }

  async function downloadForOffline(book: Book, retryMissing = false) {
    if (!capabilities.downloads) return;
    if (activeDownloadIdsRef.current.has(book.id)) return;
    activeDownloadIdsRef.current.add(book.id);
    if (retryMissing) retryDownloadIdsRef.current.add(book.id);
    const abortController = new AbortController();
    downloadAbortControllersRef.current.set(book.id, abortController);
    if (!retryMissing && playbackBook?.id === book.id) {
      persistProgress();
    }
    setDownloadStatus(null);
    setActiveDownloads((existing) => ({
      ...existing,
      [book.id]: { bookId: book.id, title: book.title, fraction: null, state: "queued", queuedAt: Date.now() }
    }));
    let readinessRefreshed = false;
    try {
      // Native jobs can finish while the WebView is closed. Save their shelf
      // before handing the transfer to the OS as well as after completion.
      await cacheLibrary(currentUser.id, booksRef.current.filter((candidate) => candidate.source !== "device"));
      await downloadBookForOffline(book, mediaUrl, (done, total, percent, state) => {
        const fraction = total > 0 ? Math.min(1, (done + (percent ?? 0) / 100) / total) : null;
        setActiveDownloads((existing) => ({
          ...existing,
          [book.id]: {
            bookId: book.id,
            title: book.title,
            fraction,
            state: state === "queued" ? "queued" : "running",
            queuedAt: existing[book.id]?.queuedAt ?? Date.now()
          }
        }));
      }, abortController.signal, retryMissing);
      // The files and the catalogue are one offline feature. Re-persist the
      // current authorized shelf after the transfer so a quick app kill cannot
      // leave durable audio with no metadata from which to render or play it.
      await cacheLibrary(
        currentUser.id,
        booksRef.current.filter((candidate) => candidate.source !== "device")
      );
      const state = await refreshReadiness(book);
      readinessRefreshed = true;
      if (getServerStorageKey() === scope) {
        setDownloadStatus({ bookId: book.id, message: offlineDownloadMessage(book.title, state) });
      }
    } catch (downloadError) {
      if (abortController.signal.aborted) return;
      setDownloadStatus({
        bookId: book.id,
        message: `${book.title}: ${errorMessage(downloadError, "Download failed.")}`
      });
    } finally {
      await cancellationsRef.current.get(book.id)?.catch(() => undefined);
      if (!readinessRefreshed) await refreshReadiness(book).catch(() => undefined);
      if (downloadAbortControllersRef.current.get(book.id) === abortController) {
        downloadAbortControllersRef.current.delete(book.id);
      }
      activeDownloadIdsRef.current.delete(book.id);
      retryDownloadIdsRef.current.delete(book.id);
      cancellationsRef.current.delete(book.id);
      setActiveDownloads((existing) => {
        const next = { ...existing };
        delete next[book.id];
        return next;
      });
    }
  }

  async function cancelOfflineDownload(book: Pick<Book, "id" | "title">) {
    const abortController = downloadAbortControllersRef.current.get(book.id);
    if (!abortController) return;
    const retryMissing = retryDownloadIdsRef.current.has(book.id);
    const cancellation = cancelBookOfflineDownload(book, retryMissing);
    cancellationsRef.current.set(book.id, cancellation);
    abortController.abort();
    setDownloadStatus({ bookId: book.id, message: `${book.title} download cancelled` });
    try {
      await cancellation;
    } catch (error) {
      setDownloadStatus({
        bookId: book.id,
        message: `${book.title}: ${errorMessage(error, "Could not cancel the download.")}`
      });
    }
  }

  useEffect(() => () => {
    for (const controller of downloadAbortControllersRef.current.values()) controller.abort();
    downloadAbortControllersRef.current.clear();
  }, []);

  async function importFromDevice() {
    setDownloadStatus(null);
    try {
      setDeviceImport({ completed: 0, total: 0 });
      const book = await importAudiobookFromDevice((completed, total) => setDeviceImport({ completed, total }));
      setBooks((existing) => [...existing, book]);
      setDownloadedBookIds((existing) => new Set(existing).add(book.id));
      setSelectedBookId(book.id);
      setPlaybackBookId(book.id);
      setLibrarySource("local");
      setDownloadStatus({ bookId: book.id, message: `${book.title} added from this device` });
      setNativeTab("shelf");
    } catch (error) {
      const message = errorMessage(error, "The audiobook could not be imported.");
      if (!/cancel/i.test(message)) setDownloadStatus({ message, source: "deviceImport" });
    } finally {
      setDeviceImport(null);
    }
  }

  async function deleteDeviceBook(book: Book) {
    const deviceBookId = book.deviceBookId ?? book.id;
    if (!window.confirm(`Remove ${book.title} from this device? Your listening progress will be kept.`)) return;
    const removingActiveBook =
      playbackBook?.deviceBookId === deviceBookId || playbackBook?.id === deviceBookId;
    if (removingActiveBook) {
      persistProgress();
    }
    if (removingActiveBook) pausePlayback(audioRef.current);
    await removeDeviceBook(deviceBookId);
    if (removingActiveBook && book.source === "device") clearPlaybackSession();
    await loadBooks();
    setDownloadStatus({ message: "Device copy removed" });
  }

  async function removeOfflineDownload(book: Book) {
    if (!window.confirm(`Remove the downloaded copy of ${book.title} from this device? Your listening progress will be kept.`)) return;
    if (playbackBook?.id === book.id) {
      // Checkpoint before teardown; removing the local source must not start
      // a remote stream that may be unavailable while listening offline.
      void persistProgress();
      clearPlaybackSession();
    }
    try {
      await stopCarPlaybackForRemoval(book.id);
    } catch (error) {
      setDownloadStatus({ bookId: book.id, message: errorMessage(error, "Could not stop playback to remove the download") });
      return;
    }
    await deleteDownloadedCopy(book);
    setDownloadStatus({ bookId: book.id, message: "Download removed" });
  }

  async function deleteDownloadedCopy(book: Book) {
    await removeBookDownload(book);
    await refreshReadiness(book).catch(() => undefined);
    if (getServerStorageKey() !== scope) return;
    scanUpdates.current?.set(book.id, null);
    setDownloadedBookIds((existing) => {
      const next = new Set(existing);
      next.delete(book.id);
      return next;
    });
  }

  // Runs after a book is marked finished, when that preference is on. The
  // completion has already ended this book's playback session, so there is
  // no position to checkpoint here. Device imports are the listener's only
  // copy and are never removed this way.
  async function removeFinishedDownload(book: Book) {
    if (book.source === "device") return;
    if (activeDownloadIdsRef.current.has(book.id) || !(await isBookDownloaded(book))) return;
    try {
      await stopCarPlaybackForRemoval(book.id);
    } catch {
      return;
    }
    await deleteDownloadedCopy(book);
    setDownloadStatus({ bookId: book.id, message: `Removed the finished download of ${book.title}` });
  }

  return {
    online,
    readiness,
    downloadStatus,
    cancelOfflineDownload,
    deleteDeviceBook,
    downloadForOffline,
    importFromDevice,
    retryMissingFiles: (book: Book) => downloadForOffline(book, true),
    removeFinishedDownload,
    removeOfflineDownload
  };
}
