import { type Dispatch, type SetStateAction, useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import {
  ApiError,
  generateSyncMap,
  getAlignmentStatus,
  getJob,
  getServerStorageKey,
  getCachedSyncMapEtag,
  getStoredMediaToken,
  getSyncChapter,
  getSyncMap,
  getSyncMapToRead,
  listJobs,
  readalongUrl,
  seedSyncMapEtagCache,
  usesSameOriginMediaCookie
} from "./api";
import { createAlignmentStatusUpdater, readAlignmentPreference, writeAlignmentPreference } from "./alignmentPreference";
import { visibleInterval } from "./visibleInterval";
import { offlineSyncMapIsCurrent, syncMapCacheReducer } from "./syncMapCache";
import { giftLocalSyncCacheKey } from "./giftLocalSync.ts";
import type { AuthUser, Book, BookInfo, CompanionFile, JobStatus } from "./types";
import { groupCompanions, hasExtras, readAlongMode, readerStorageKey, syncMapPrecision } from "./readalong";
import { getOfflineCompanionUrl, getOfflineSyncMap, getOfflineSyncMapEtag, isBookDownloaded, releaseOfflineMediaUrl, saveOfflineSyncMap } from "./offline";
import type { LoadChapterWords } from "./syncWords";
import { hasPreciseSync } from "./syncGeneration";
import { errorMessage } from "./formatting";
import { createScreenAwakeController } from "./screenAwake";
import type { ServerCapabilities } from "./serverCapabilities";
import type { NativeTab } from "./nativeTabs";

export const GALLERY_COMPANION_ID = "__gallery__";

/** Each time a passage is picked is a new one of these, the same passage again included. */
export type ReaderPlace = { cfi: string };

export function useReadalong({
  capabilities,
  currentUser,
  demoMode,
  followSyncEnabled,
  isOperaLibre,
  isViewingPlayingBook,
  loadBooks,
  localMode,
  native,
  readalongEnabled,
  selectedBook,
  selectedBookId,
  setNativePlayerView,
  setNativeTab,
  setSelectedBookId,
  setSyncConfirmationBook
}: {
  capabilities: ServerCapabilities;
  currentUser: AuthUser;
  demoMode: boolean;
  followSyncEnabled: boolean;
  isOperaLibre: boolean;
  isViewingPlayingBook: boolean;
  loadBooks: () => Promise<void>;
  localMode: boolean;
  native: boolean;
  readalongEnabled: boolean;
  selectedBook: Book;
  selectedBookId: string | null;
  setNativePlayerView: Dispatch<SetStateAction<"details" | "now" | "chapters">>;
  setNativeTab: Dispatch<SetStateAction<NativeTab>>;
  setSelectedBookId: Dispatch<SetStateAction<string | null>>;
  setSyncConfirmationBook: Dispatch<SetStateAction<Book | null>>;
}) {
  const [readalongOpen, setReadalongOpen] = useState(false);
  // The native reader stays up while UIKit brings the tab bar back.
  const [readerClosing, setReaderClosing] = useState(false);
  const [activeCompanionId, setActiveCompanionId] = useState<string | null>(null);
  // A passage picked on the book page, for the reader to open at.
  const [readerPlace, setReaderPlace] = useState<ReaderPlace | null>(null);
  const readalongPanelRef = useRef<HTMLElement | null>(null);
  const alignmentScope = getServerStorageKey();
  const cachedAlignmentStatus = useMemo(() => demoMode ? { enabled: true, cliPath: null } : readAlignmentPreference(alignmentScope), [alignmentScope, demoMode]);
  const [alignmentState, setAlignmentState] = useState(() => ({ scope: alignmentScope, status: cachedAlignmentStatus }));
  const alignmentStatus = alignmentState.scope === alignmentScope ? alignmentState.status : cachedAlignmentStatus;
  const alignmentStatusUpdater = useMemo(() => createAlignmentStatusUpdater((status) => {
    writeAlignmentPreference(alignmentScope, status);
    setAlignmentState({ scope: alignmentScope, status });
  }), [alignmentScope]);
  const updateAlignmentStatus = alignmentStatusUpdater.update;
  const [{ maps: syncMaps, revision: syncMapRevision }, dispatchSyncMap] = useReducer(syncMapCacheReducer, { maps: {}, revision: 0 });
  const mapBookId = selectedBook?.id, mapSource = selectedBook?.source, mapProof = selectedBook?.localSyncMap;
  const mapTracks = selectedBook?.tracks, mapReadingFile = selectedBook?.readingFile, mapCompanions = selectedBook?.companions;
  const selectedMapKey = useMemo(() => mapBookId ? giftLocalSyncCacheKey({ id: mapBookId, source: mapSource, localSyncMap: mapProof, tracks: mapTracks ?? [], readingFile: mapReadingFile ?? null, companions: mapCompanions }) : null, [mapBookId, mapSource, mapProof, mapTracks, mapReadingFile, mapCompanions]);
  const localGiftSync = selectedBook?.source === "device" && !!selectedBook.localSyncMap;
  const sentenceFollowAvailableForBook = useCallback((book: BookInfo) => book.source === "device"
    ? readalongOpen && book.id === mapBookId && !!book.localSyncMap && syncMapPrecision(syncMaps[giftLocalSyncCacheKey(book)]) === "sentence"
    : capabilities.sentenceAlignment && alignmentStatus?.enabled === true,
  [syncMaps, readalongOpen, mapBookId, capabilities.sentenceAlignment, alignmentStatus?.enabled]);
  const sentenceFollowAvailable = selectedBook?.source === "device"
    ? readalongOpen && localGiftSync && syncMapPrecision(syncMaps[selectedMapKey!]) === "sentence"
    : capabilities.sentenceAlignment && alignmentStatus?.enabled === true;
  const localSyncMapChecked = localGiftSync && selectedMapKey !== null && Object.prototype.hasOwnProperty.call(syncMaps, selectedMapKey);
  const narrationFollowActive = readalongEnabled && followSyncEnabled && sentenceFollowAvailable;
  const shouldLoadSyncMap = readalongEnabled && followSyncEnabled && (localGiftSync || sentenceFollowAvailable);
  const [syncJob, setSyncJob] = useState<JobStatus | null>(null);
  const [syncStartError, setSyncStartError] = useState<{ bookId: string; message: string } | null>(null);
  const syncJobError = syncStartError && syncStartError.bookId === selectedBookId ? syncStartError.message : null;
  const [syncNotice, setSyncNotice] = useState<string | null>(null);
  const selectedCompanionGroups = useMemo(
    () => (selectedBook ? groupCompanions(selectedBook) : { text: [], supplements: [], images: [] }),
    [selectedBook]
  );
  const selectedCompanionList = useMemo(
    () => [...selectedCompanionGroups.text, ...selectedCompanionGroups.supplements],
    [selectedCompanionGroups]
  );
  const galleryAvailable = selectedCompanionGroups.images.length > 0;
  const activeCompanion =
    activeCompanionId === GALLERY_COMPANION_ID
      ? null
      : selectedCompanionList.find((companion) => companion.id === activeCompanionId)
        ?? selectedCompanionList.find((companion) => companion.id === selectedBook?.readingFile?.id)
        ?? selectedCompanionList[0]
        ?? null;
  const showGallery = activeCompanionId === GALLERY_COMPANION_ID || (!activeCompanion && galleryAvailable);
  // Cross-origin and native companion URLs carry the media token. Until the
  // token is known the URL would change a moment later and the reader would
  // open the EPUB twice, so the reader waits for it. Same-origin browser
  // sessions authenticate via the HttpOnly cookie and need no token in the URL.
  const companionUrlReady = demoMode || native || !isOperaLibre || usesSameOriginMediaCookie() || !!getStoredMediaToken();
  const companionFilesKey = JSON.stringify([...selectedCompanionList, ...selectedCompanionGroups.images].map((file) => [file.id, file.extension]));
  const companionScope = `${getServerStorageKey()}:${currentUser.id}:${selectedBook?.id ?? ""}:${companionFilesKey}`;
  const [localCompanions, setLocalCompanions] = useState<{ scope: string; urls: Record<string, string | null> } | null>(null);
  const activeCompanionUrl = selectedBook?.source === "device" || activeCompanion?.localFilePath
    ? (localCompanions?.scope === companionScope && activeCompanion ? localCompanions.urls[activeCompanion.id] : null)
    : (activeCompanion && companionUrlReady ? readalongUrl(activeCompanion.url) : null);
  useEffect(() => {
    if (!native || !readalongOpen || !selectedBook) return;
    let cancelled = false;
    const resolved: string[] = [];
    void Promise.all([...selectedCompanionList, ...selectedCompanionGroups.images].map(async (file) => {
      const url = await getOfflineCompanionUrl(selectedBook, file).catch(() => null);
      if (url) resolved.push(url);
      return [file.id, url] as const;
    })).then((entries) => {
      if (cancelled) resolved.forEach(releaseOfflineMediaUrl);
      else setLocalCompanions({ scope: companionScope, urls: Object.fromEntries(entries) });
    });
    return () => {
      cancelled = true;
      resolved.forEach(releaseOfflineMediaUrl);
    };
    // Stable file identities avoid filesystem work on playback progress updates.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- stable file identities keep filesystem work off playback progress updates
  }, [native, readalongOpen, companionScope, companionFilesKey]);
  const companionPreviewUrl = (file: CompanionFile) => {
    if (native && localCompanions?.scope !== companionScope) return undefined;
    if (selectedBook?.source === "device" || file.localFilePath) return localCompanions?.urls[file.id] ?? undefined;
    return (localCompanions?.scope === companionScope ? localCompanions.urls[file.id] : null) ?? readalongUrl(file.url);
  };
  const activeCompanionIsBook = !!activeCompanion && activeCompanion.id === selectedBook?.readingFile?.id;
  const selectedSyncMap = selectedMapKey ? syncMaps[selectedMapKey] ?? null : null;
  // Only a forced alignment drives the marker. A map that is not one — an
  // interpolated map a device cached before those were dropped — is left out
  // entirely, so the reader offers no Follow instead of following timings
  // that do not match the narration.
  const selectedSyncFragments =
    isViewingPlayingBook && selectedSyncMap && syncMapPrecision(selectedSyncMap) === "sentence"
      ? selectedSyncMap.fragments
      : null;
  const wordsBookId = selectedSyncFragments && selectedSyncMap?.wordsOmitted ? mapBookId : undefined;
  const loadSyncWords = useMemo<LoadChapterWords | undefined>(
    () => wordsBookId ? (href, signal) => getSyncChapter(wordsBookId, href, signal) : undefined,
    [wordsBookId]
  );
  const selectedSyncRecoveryGaps = selectedSyncFragments ? selectedSyncMap?.recoveryGaps : undefined;
  const selectedReadAlongMode = selectedBook ? readAlongMode(selectedBook, selectedSyncMap, sentenceFollowAvailable) : null;
  const selectedHasExtras = !!selectedBook && hasExtras(selectedBook);
  const readalongAvailable = readalongEnabled && (!!selectedBook?.readingFile || selectedHasExtras);
  const selectedSyncPrecise = selectedBook?.source === "device" ? sentenceFollowAvailable : hasPreciseSync(selectedBook);
  const canGenerateSync =
    currentUser.isAdmin &&
    selectedBook?.source !== "device" &&
    !!alignmentStatus?.enabled &&
    selectedBook?.readingFile?.extension === "epub";
  const readerScope = `${getServerStorageKey()}.${currentUser.id}`;

  const readerOpenedThisSessionRef = useRef<Set<string>>(new Set());

  function writeReaderOpenFlag(bookId: string, open: boolean) {
    try {
      window.localStorage.setItem(readerStorageKey(readerScope, bookId, "open"), open ? "1" : "0");
    } catch {
    }
  }

  /** Opens the reader for a book and brings it on screen, on every layout. */
  function openReadalong(book: Book, companionId: string | null = null, cfi: string | null = null) {
    setSelectedBookId(book.id);
    setReaderPlace(cfi ? { cfi } : null);
    setActiveCompanionId(companionId);
    setReadalongOpen(true);
    readerOpenedThisSessionRef.current.add(book.id);
    writeReaderOpenFlag(book.id, true);
    if (native) {
      // The native ebook reader covers the whole screen, so whatever is
      // underneath is left alone; closing returns the listener to it. Extras
      // (a PDF, pictures) still open inline on the details page.
      if (!companionId && book.readingFile?.extension === "epub") {
        return;
      }
      setNativeTab("shelf");
      setNativePlayerView("details");
    }
    window.setTimeout(() => {
      readalongPanelRef.current?.scrollIntoView({ behavior: "smooth", block: "start" });
    }, 120);
  }

  /** Forget a book's loaded sync map so the next look at the reader refetches it. */
  async function startSyncGeneration(book: Book) {
    setSyncStartError(null);
    setSyncNotice(null);
    try {
      const created = await generateSyncMap(book.id);
      setSyncJob({
        id: created.jobId,
        kind: "sync-generate",
        targetId: book.id,
        status: "queued",
        startedAt: "",
        finishedAt: null,
        exitCode: null,
        output: "",
        error: null
      });
    } catch (error) {
      setSyncStartError({ bookId: book.id, message: errorMessage(error, "Could not start readalong sync generation.") });
    }
  }

  async function requestSyncGeneration(book: Book) {
    if (!hasPreciseSync(book)) {
      await startSyncGeneration(book);
      return;
    }
    setSyncConfirmationBook(book);
  }

  // A book the listener was reading along with reopens its reader when it is
  // selected again; a book with nothing to read closes it.
  const selectedBookIdForReader = selectedBook?.id ?? null;
  const ebookReaderOpen = readalongOpen && activeCompanion?.extension === "epub" && !showGallery;
  useEffect(() => {
    const screenAwake = createScreenAwakeController();
    screenAwake.setReadingActive(ebookReaderOpen);
    return () => screenAwake.dispose();
  }, [ebookReaderOpen]);

  // A reader that comes back by itself returns to the reading place.
  useEffect(() => {
    if (!readalongOpen) setReaderPlace(null);
  }, [readalongOpen]);

  useEffect(() => {
    if (!selectedBookIdForReader || !readalongAvailable) {
      setReadalongOpen(false);
      return;
    }
    setActiveCompanionId(null);
    setReaderPlace(null);
    setSyncNotice(null);
    let remembered = false;
    try {
      remembered =
        window.localStorage.getItem(readerStorageKey(readerScope, selectedBookIdForReader, "open")) === "1";
    } catch {
      remembered = false;
    }
    // On the web the reader pane reopens where it was left. The native reader
    // is a full-screen layer, so it only comes back for a book opened during
    // this run, never over the shelf at launch.
    setReadalongOpen(remembered && (!native || readerOpenedThisSessionRef.current.has(selectedBookIdForReader)));
  }, [native, readalongAvailable, readerScope, selectedBookIdForReader]);

  useEffect(() => {
    if (!isOperaLibre || localMode || demoMode) return;
    let lastRefreshAt = 0;
    const refresh = (minGapMs = 0) => {
      if (document.visibilityState === "hidden") return;
      const now = Date.now();
      if (minGapMs > 0 && now - lastRefreshAt < minGapMs) return;
      lastRefreshAt = now;
      void alignmentStatusUpdater.refresh(getAlignmentStatus);
    };
    const onForeground = () => refresh(5_000);
    refresh();
    const stop = visibleInterval(refresh, 120_000, onForeground);
    window.addEventListener("focus", onForeground);
    return () => {
      alignmentStatusUpdater.invalidate();
      stop();
      window.removeEventListener("focus", onForeground);
    };
  }, [currentUser.id, isOperaLibre, localMode, demoMode, alignmentStatusUpdater]);

  const syncMapBook = shouldLoadSyncMap && readalongOpen && selectedBook?.syncFile ? selectedBook : null;
  const syncMapBookId = syncMapBook ? giftLocalSyncCacheKey(syncMapBook) : null;
  useEffect(() => {
    if (!syncMapBookId) {
      return;
    }
    const controller = new AbortController();
    const { signal } = controller;
    let storedEtag: string | null = null;
    void (async () => {
      const stored = syncMapBook ? await getOfflineSyncMap(syncMapBook, signal) : null;
      if (signal.aborted) return null;
      // Standalone gift maps are immutable selected receipts. Never send their
      // device IDs or local metadata to a currently selected server.
      if (syncMapBook?.source === "device") return stored;
      if (stored) {
        dispatchSyncMap({ type: "loaded", bookId: syncMapBookId, map: stored });
        // The conditional cache lives in memory only. Seeding it with the
        // downloaded copy lets the server answer 304 instead of resending a
        // map that can run to several megabytes.
        storedEtag = getOfflineSyncMapEtag(syncMapBook!);
        seedSyncMapEtagCache(syncMapBook!.id, stored, storedEtag);
      }
      // Show the downloaded map immediately while checking in the background
      // for an alignment that finished after this book came down.
      // A downloaded book needs the whole map for its offline copy. Any other
      // reader can start without word timings, most of the download.
      const whole = !!stored || await isBookDownloaded(syncMapBook!).catch(() => true);
      if (signal.aborted) return null;
      return whole ? getSyncMap(syncMapBook!.id, signal) : getSyncMapToRead(syncMapBook!.id, signal);
    })()
      .then((map) => {
        if (signal.aborted) return;
        // Write the newer map back over the downloaded copy, which is
        // otherwise only ever written once, when the book was downloaded.
        if (map && syncMapBook && syncMapBook.source !== "device") {
          const etag = getCachedSyncMapEtag(syncMapBook.id);
          if (!offlineSyncMapIsCurrent(storedEtag, etag)) void saveOfflineSyncMap(syncMapBook, map, signal, etag);
        }
        if (!signal.aborted) {
          dispatchSyncMap({ type: "loaded", bookId: syncMapBookId, map });
        }
      })
      .catch(async () => {
        if (signal.aborted) return;
        // No server in reach: a downloaded book carries its own sync map.
        const stored = syncMapBook ? await getOfflineSyncMap(syncMapBook, signal) : null;
        if (!signal.aborted) {
          dispatchSyncMap({ type: "loaded", bookId: syncMapBookId, map: stored });
        }
      });
    return () => {
      controller.abort();
      // A local map must be rechecked after closing/switching books; a cached
      // verification must not mask later corruption of its private file.
      if (syncMapBook?.source === "device") dispatchSyncMap({ type: "forget", bookId: syncMapBookId });
    };
    // Updating the visible map must not cancel its own background refresh.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- updating the visible map must not cancel its own background refresh
  }, [syncMapBookId, syncMapRevision]);

  // Keyed on the job id and whether it is still pending, not the job object:
  // every poll replaces the object, which would otherwise rebuild the timer
  // on each tick.
  const syncJobId = syncJob?.id ?? null;
  const syncJobPaused = syncJob?.status === "paused";
  const syncJobPending = !!syncJob && ["queued", "running", "paused"].includes(syncJob.status);
  useEffect(() => {
    if (!syncJobId || !syncJobPending) {
      return;
    }
    let cancelled = false;
    // A slow response must not overlap the next tick, or two polls can both
    // see the completion and reload the library twice.
    let requestInFlight = false;
    const stop = visibleInterval(() => {
      if (requestInFlight) return;
      requestInFlight = true;
      void getJob(syncJobId)
        .then((job) => {
          if (cancelled) return;
          setSyncJob(job);
          if (job.status === "completed") {
            dispatchSyncMap({ type: "reset" });
            setSyncNotice("Sync improved: the narration is now aligned sentence by sentence.");
            void loadBooks();
          }
        })
        .catch((error) => {
          if (!cancelled && error instanceof ApiError && error.status === 404) {
            setSyncJob(null);
            setSyncNotice("This sync was removed from the queue.");
          }
        })
        .finally(() => {
          requestInFlight = false;
        });
    }, syncJobPaused ? 15000 : 2000);
    return () => {
      cancelled = true;
      stop();
    };
  }, [loadBooks, syncJobId, syncJobPending, syncJobPaused]);

  // A sync run outlives the page that started it: it is a server job, and a
  // long book takes far longer than a reload or a walk to another book. Adopt
  // whatever is already running for this book so the progress comes back
  // instead of the reader looking idle. The book's page shows an unsynced
  // book's job too, so there it is looked up before the reader is opened.
  const syncJobBookId = syncJob?.targetId ?? null;
  const syncJobShown = canGenerateSync
    && (readalongOpen ? narrationFollowActive || !selectedSyncPrecise : readalongEnabled && !selectedSyncPrecise);
  useEffect(() => {
    if (
      !syncJobShown
      || !selectedBookId
      || syncJobBookId === selectedBookId
    ) {
      return;
    }
    let cancelled = false;
    void listJobs("sync-generate")
      .then((jobs) => {
        const running = jobs.find(
          (job) =>
            job.kind === "sync-generate"
            && job.targetId === selectedBookId
            && ["queued", "running", "paused"].includes(job.status)
        );
        if (running && !cancelled) {
          setSyncJob(running);
        }
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [syncJobShown, selectedBookId, syncJobBookId]);

  return {
    activeCompanion,
    activeCompanionIsBook,
    activeCompanionUrl,
    canGenerateSync,
    companionPreviewUrl,
    galleryAvailable,
    narrationFollowActive,
    loadSyncWords,
    localSyncMapChecked,
    openReadalong,
    readalongAvailable,
    readalongOpen,
    readalongPanelRef,
    readerClosing,
    readerPlace,
    readerScope,
    requestSyncGeneration,
    selectedCompanionGroups,
    selectedCompanionList,
    selectedHasExtras,
    selectedReadAlongMode,
    selectedSyncFragments,
    selectedSyncRecoveryGaps,
    selectedSyncPrecise,
    sentenceFollowAvailable,
    sentenceFollowAvailableForBook,
    setActiveCompanionId,
    setReadalongOpen,
    setReaderClosing,
    showGallery,
    startSyncGeneration,
    syncJob,
    syncJobError,
    syncNotice,
    updateAlignmentStatus,
    writeReaderOpenFlag
  };
}
