import { type Dispatch, type RefObject, type SetStateAction, useCallback, useEffect, useRef } from "react";
import {
  backfillDeviceLibraryMetadata,
  getDeviceBooks,
  getDeviceProgress,
  libraryAfterDeviceImport,
  mergeDeviceAndServerBooks,
  migrateDeviceLibraryFileExtensions
} from "./localLibrary";
import type { AuthUser, Book, LibationBook, Progress } from "./types";
import {
  freshestProgress,
  identifyProgressRecording,
  journalProgressAttempt,
  progressNeedsSync,
  progressAfterSave,
  progressTimestamp,
  pendingProgress,
  readProgressCheckpoint,
  resolveActivePlaybackBookId,
  resolveBookId,
  resolveProgressLocation,
  rebasePendingProgress
} from "./reliability";
import { readStoredBookId, withoutCachedBookGains } from "./appStorage";
import { libraryOfflineConfirmed, libraryReconnectDelayMs, startupDestinationAfterLoad } from "./startup";
import {
  getBooks,
  getCachedBooksEtag,
  getLibationBooks,
  getServerStorageKey,
  isNetworkError,
  isServerBusyError,
  isServerNotReadyError,
  saveProgress,
  seedBooksEtagCache
} from "./api";
import { cacheLibrary, getCachedLibrary, getCachedLibrarySnapshot, getCachedProgress, hasCachedLibraryEtag } from "./offline";
import type { LibraryProgressReplay } from "./playbackTypes";
import type { NativeTab } from "./nativeTabs";
import { onNativeGiftImported, recoverNativeGiftImport } from "./giftDeviceImport";
import { acknowledgeProgressSeekIntent, progressSeekStorage, progressSeekOptions, readProgressSeekIntent } from "./progressSeekIntent";

/**
 * Loads the library from the server, the offline cache or the device, and
 * restores the book to show and play once it arrives.
 */
export function useLibrary({
  audioRef,
  currentUser,
  enrichWithLibation,
  initialLibraryHydrated,
  isOperaLibre,
  libraryProgressReplaysRef,
  libraryRequestGenerationRef,
  libraryRetryTimerRef,
  loadBooksRef,
  localMode,
  native,
  nativeAudioRef,
  nativePlaybackPlayingRef,
  onServerReachable,
  reconcileServerBookGains,
  resumeReconciliationBookIdRef,
  setBooks,
  setError,
  setIsLoading,
  setIsOffline,
  setLibationBooks,
  setLibationBooksLoaded,
  setNativeTab,
  setPlaybackBookId,
  setSelectedBookId,
  setStartupViewReady,
  startupNavigationResolved,
  startupNavigationOverridden,
  startupViewReadyRef,
  storeCanonicalServerProgress
}: {
  audioRef: RefObject<HTMLAudioElement | null>;
  currentUser: AuthUser;
  /** Fills missing descriptions from the Libation list already in memory. */
  enrichWithLibation?: (books: Book[]) => Book[];
  initialLibraryHydrated: RefObject<boolean>;
  isOperaLibre: boolean;
  libraryProgressReplaysRef: RefObject<Map<string, Promise<LibraryProgressReplay>>>;
  libraryRequestGenerationRef: RefObject<number>;
  libraryRetryTimerRef: RefObject<number | null>;
  loadBooksRef: RefObject<() => Promise<void>>;
  localMode: boolean;
  native: boolean;
  nativeAudioRef: RefObject<boolean>;
  nativePlaybackPlayingRef: RefObject<boolean>;
  onServerReachable: () => void;
  reconcileServerBookGains: (payload: readonly Book[]) => void;
  resumeReconciliationBookIdRef: RefObject<string | null>;
  setBooks: Dispatch<SetStateAction<Book[]>>;
  setError: Dispatch<SetStateAction<string | null>>;
  setIsLoading: Dispatch<SetStateAction<boolean>>;
  setIsOffline: Dispatch<SetStateAction<boolean>>;
  setLibationBooks: Dispatch<SetStateAction<LibationBook[]>>;
  setLibationBooksLoaded: Dispatch<SetStateAction<boolean>>;
  setNativeTab: Dispatch<SetStateAction<NativeTab>>;
  setPlaybackBookId: Dispatch<SetStateAction<string | null>>;
  setSelectedBookId: Dispatch<SetStateAction<string | null>>;
  setStartupViewReady: Dispatch<SetStateAction<boolean>>;
  startupNavigationResolved: RefObject<boolean>;
  startupNavigationOverridden: RefObject<boolean>;
  startupViewReadyRef: RefObject<boolean>;
  storeCanonicalServerProgress: (book: Book, saved: Progress, attempted?: Progress | null, journal?: Progress | null) => void;
}) {
  // Consecutive listings that could not reach the server, and when the first
  // of them was sent.
  const unreachableFailuresRef = useRef(0);
  const unreachableSinceRef = useRef(0);
  const libationEnrichScopeRef = useRef<string | null>(null);
  // A gift can arrive while a server listing or cached shelf is still on
  // its way. Both must merge against the latest local copy.
  const deviceBooksRef = useRef<Book[]>([]);
  useEffect(() => {
    if (!native) return;
    return onNativeGiftImported(() => {
      const deviceBooks = getDeviceBooks();
      deviceBooksRef.current = deviceBooks;
      setBooks(current => libraryAfterDeviceImport(current, deviceBooks));
    });
  }, [native, setBooks]);

  const loadBooks = useCallback(async () => {
    const requestGeneration = ++libraryRequestGenerationRef.current;
    const isCurrentRequest = () => requestGeneration === libraryRequestGenerationRef.current;
    if (libraryRetryTimerRef.current !== null) {
      window.clearTimeout(libraryRetryTimerRef.current);
      libraryRetryTimerRef.current = null;
    }
    // A reconnect attempt leaves the shelf and any offline notice as they are
    // until it has an answer, so background retries do not flicker.
    const reconnecting = unreachableFailuresRef.current > 0;
    const attemptStartedAt = Date.now();
    let keepLoading = false;
    if (!reconnecting) {
      setIsLoading(true);
      setError(null);
    }
    const deferLiveForColdEtag = !localMode
      && isOperaLibre
      && !initialLibraryHydrated.current
      && !!hasCachedLibraryEtag?.(currentUser.id)
      && !!getCachedLibrarySnapshot;
    const startLiveLibraryRequest = () => getBooks().then(
      (serverBooks) => ({ ok: true as const, serverBooks }),
      (requestError: unknown) => ({ ok: false as const, requestError })
    );
    let liveLibraryRequest = localMode || deferLiveForColdEtag ? null : startLiveLibraryRequest();
    if (native) {
      await recoverNativeGiftImport().catch(() => undefined);
      await migrateDeviceLibraryFileExtensions();
      // The title and ASIN can change which server book an import matches.
      // A device-only shelf has no such dependency.
      if (!localMode) await backfillDeviceLibraryMetadata();
    }
    if (!isCurrentRequest()) return;
    const deviceBooks = native ? getDeviceBooks() : [];
    deviceBooksRef.current = deviceBooks;
    const applyLoadedBooks = (loadedBooks: Book[], definitive = false, savedShelf = false) => {
      if (!isCurrentRequest()) return;
      // The Libation list is fetched once per session, so its descriptions
      // are re-applied to every load instead of only when that list changes.
      const nextBooks = enrichWithLibation?.(loadedBooks) ?? loadedBooks;
      setBooks(nextBooks);
      setSelectedBookId((existing) =>
        resolveBookId(nextBooks, existing ?? readStoredBookId(currentUser.id, "selectedBookId"))
      );
      // A background refresh that lists the playing book as finished must not
      // pull the session out from under the listener; only its absence can.
      const isPlayingNow = nativeAudioRef.current
        ? nativePlaybackPlayingRef.current
        : !!audioRef.current && !audioRef.current.paused;
      setPlaybackBookId((existing) => {
        const preferred = existing ?? readStoredBookId(currentUser.id, "playbackBookId");
        // The shelf saved on this device can still call the open book finished
        // after it was begun again. Finishing a book here closes it, so only
        // the server can say that it was finished somewhere else.
        const next = resolveActivePlaybackBookId(nextBooks, preferred, isPlayingNow || savedShelf);
        const preferredIsPresent = !!preferred && nextBooks.some((book) => book.id === preferred);
        // A device-only first paint may not contain the stored server book.
        // Wait for the cached/live shelf before deciding that session vanished.
        if (!next && preferred && !preferredIsPresent && !definitive) return existing;
        const destination = native
          ? startupDestinationAfterLoad(
              startupNavigationResolved.current,
              startupViewReadyRef.current,
              next,
              preferred,
              preferredIsPresent,
              definitive
            )
          : null;
        if (destination) {
          startupNavigationResolved.current = true;
          // A tap or external navigation owns the route, even while playback
          // is still restoring. Library refreshes may finish the launch only.
          if (!startupNavigationOverridden.current) {
            setNativeTab(destination.tab);
            // The stored selection may be a book last browsed on the shelf.
            if (next) setSelectedBookId(next);
          }
          if (destination.reveal) {
            startupViewReadyRef.current = true;
            setStartupViewReady(true);
          }
        }
        return next;
      });
    };
    if (localMode) {
      applyLoadedBooks(deviceBooks, true);
      if (isCurrentRequest()) {
        setIsOffline(false);
        setIsLoading(false);
      }
      if (native && await backfillDeviceLibraryMetadata() && isCurrentRequest()) {
        // The listener may have selected, played or removed a book during
        // the scan. Only refresh metadata for books still on this shelf.
        const tagged = new Map(getDeviceBooks().map(book => [book.id, book]));
        setBooks(current => current.map(book => {
          const updated = tagged.get(book.id);
          return updated ? { ...updated, progress: book.progress } : book;
        }));
      }
      return;
    }

    let hydratedServerBooks: Book[] = [];
    let hydratedEtag: string | null = null;
    if (!initialLibraryHydrated.current) {
      initialLibraryHydrated.current = true;

      // Device imports are synchronous, so they can paint on the first native
      // frame. The IndexedDB shelf follows immediately on every platform while
      // the live request runs.
      if (deviceBooks.length) {
        applyLoadedBooks(deviceBooks);
        setIsLoading(false);
      }
      const cachedSnapshot = getCachedLibrarySnapshot
        ? await getCachedLibrarySnapshot(currentUser.id).catch(() => ({ books: [] as Book[], etag: null }))
        : { books: await getCachedLibrary(currentUser.id).catch(() => []), etag: null };
      if (!isCurrentRequest()) return;
      if (cachedSnapshot.etag && cachedSnapshot.books.length) {
        hydratedEtag = cachedSnapshot.etag;
        seedBooksEtagCache?.(cachedSnapshot.books, cachedSnapshot.etag);
      }
      if (!liveLibraryRequest) {
        liveLibraryRequest = startLiveLibraryRequest();
      }
      hydratedServerBooks = withoutCachedBookGains(cachedSnapshot.books);
      const hydratedBooks = mergeDeviceAndServerBooks(hydratedServerBooks, deviceBooksRef.current);
      if (hydratedBooks.length) {
        applyLoadedBooks(hydratedBooks, false, true);
        setIsOffline(false);
        setIsLoading(false);
      }
    }
    if (!liveLibraryRequest) {
      liveLibraryRequest = startLiveLibraryRequest();
    }

    try {
      const liveLibrary = await liveLibraryRequest;
      if (!isCurrentRequest()) return;
      if (!liveLibrary.ok) throw liveLibrary.requestError;
      const serverBooks = enrichWithLibation?.(liveLibrary.serverBooks) ?? liveLibrary.serverBooks;
      const deviceBooks = deviceBooksRef.current;
      const nextBooks = mergeDeviceAndServerBooks(serverBooks, deviceBooks);
      // Reconcile every durable local copy, not only imported device media.
      // This brings progress recorded while offline back to the server even if
      // the user opens a different book after reconnecting.
      // Restore owns its book's newer native/cache checkpoint. An earlier
      // replay is tracked so restore can use its acknowledged revision.
      const scope = getServerStorageKey();
      const progressReads = serverBooks.length >= 32 ? { scope, userId: currentUser.id } : undefined;
      const deviceReads = {};
      const deviceById = new Map(deviceBooks.map((book) => [book.id, book]));
      // A paired copy may display the device position. Compare it with the
      // original server summary when deciding whether to upload it.
      const serverById = deviceBooks.length ? new Map(serverBooks.map((book) => [book.id, book])) : null;
      void Promise.all(nextBooks.map((book) => {
        if (book.source !== "server" || resumeReconciliationBookIdRef.current === book.id) return;
        const previousReplay = libraryProgressReplaysRef.current.get(book.id);
        const replay = (previousReplay ?? Promise.resolve(null)).catch(() => null)
          .then(async (previousResult): Promise<LibraryProgressReplay> => {
          if (!isCurrentRequest() || resumeReconciliationBookIdRef.current === book.id) return previousResult;
          const deviceProgress = book.deviceBookId
            ? getDeviceProgress(book.deviceBookId, previousReplay ? undefined : deviceReads)
            : null;
          const deviceBook = book.deviceBookId
            ? deviceById.get(book.deviceBookId)
            : null;
          const deviceTrackIndex = deviceBook?.tracks.findIndex(
            (track) => track.id === deviceProgress?.trackId
          ) ?? -1;
          const mappedDevice = deviceProgress && deviceTrackIndex >= 0 && book.tracks[deviceTrackIndex]
            ? {
                ...deviceProgress,
                bookId: book.id,
                trackId: book.tracks[deviceTrackIndex].id
              }
            : null;
          let checkpoint = readProgressCheckpoint(
            window.localStorage,
            scope,
            currentUser.id,
            book.id
          );
          // A previous replay may have written a new record since the
          // inventory was taken. Read that book directly after it settles.
          const cached = await getCachedProgress(currentUser.id, book.id, previousReplay ? undefined : progressReads).catch(() => null);
          if (!isCurrentRequest() || resumeReconciliationBookIdRef.current === book.id) return previousResult;
          if (!mappedDevice && !checkpoint && !cached) return previousResult;
          let local = freshestProgress(mappedDevice, checkpoint, cached);
          if (!local) return previousResult;
          if (previousResult) {
            if (previousResult.saved.accepted === true
              && progressAfterSave(local, previousResult.attempted, previousResult.saved) === previousResult.saved) {
              storeCanonicalServerProgress(book, previousResult.saved, previousResult.attempted, checkpoint);
              return previousResult;
            }
            if (!local.syncStatus && previousResult.saved.accepted === true
              && progressTimestamp(local.updatedAt) >= progressTimestamp(
                previousResult.attempted.localUpdatedAt ?? previousResult.attempted.updatedAt)) {
              // A later legacy mutation can follow this device's explicit
              // acknowledgement, without inventing a base from the shelf.
              local = pendingProgress(local, local);
            }
            for (const { attempted, saved } of previousResult.acknowledgements) {
              local = rebasePendingProgress(local, attempted, saved);
            }
          }
          const serverBook = serverById?.get(book.id) ?? book;
          const seekIntent = readProgressSeekIntent(progressSeekStorage(), scope, currentUser.id, book.id);
          if (!progressNeedsSync(local, serverBook.progress)) {
            if (serverBook.progress && progressSeekOptions(seekIntent, local, serverBook.progress.bookPositionSeconds).intentionalSeek) {
              acknowledgeProgressSeekIntent(progressSeekStorage(), scope, currentUser.id, book.id, seekIntent?.id);
            }
            return previousResult;
          }
          const location = resolveProgressLocation(book.tracks, local);
          if (!location) return previousResult;
          if (!isCurrentRequest() || resumeReconciliationBookIdRef.current === book.id) return previousResult;
          const attempted: Progress = identifyProgressRecording({
            ...local,
            trackId: location.trackId,
            positionSeconds: location.positionSeconds
          });
          const seekOptions = progressSeekOptions(seekIntent, attempted, serverBook.progress?.bookPositionSeconds);
          if (journalProgressAttempt(window.localStorage, scope, currentUser.id, attempted, checkpoint)) {
            checkpoint = attempted;
          }
          const saved = await saveProgress(
            book.id,
            attempted,
            { isPaused: true, ...seekOptions }
          ).catch(() => null);
          if (!saved) return previousResult;
          // A superseding shelf fetch may not have registered a successor yet.
          // Persist the receipt while this replay still owns the book's slot.
          if (isCurrentRequest() || libraryProgressReplaysRef.current.get(book.id) === replay) {
            if (seekOptions.intentionalSeek) {
              acknowledgeProgressSeekIntent(progressSeekStorage(), scope, currentUser.id, book.id, seekIntent?.id);
            }
            storeCanonicalServerProgress(book, saved, attempted, checkpoint);
          }
          // Keep the outcome even when a superseding load or a different
          // journal copy prevents its acknowledgement from being persisted.
          return { attempted, saved,
            acknowledgements: [...previousResult?.acknowledgements ?? [], { attempted, saved }] };
        });
        libraryProgressReplaysRef.current.set(book.id, replay);
        return replay.finally(() => {
          if (libraryProgressReplaysRef.current.get(book.id) === replay) {
            libraryProgressReplaysRef.current.delete(book.id);
          }
        });
      })).catch(() => undefined);
      if (!isCurrentRequest()) return;
      applyLoadedBooks(nextBooks, true);
      reconcileServerBookGains(serverBooks);
      setIsOffline(false);
      if (reconnecting) setError(null);
      unreachableFailuresRef.current = 0;
      onServerReachable();
      const liveEtag = getCachedBooksEtag?.() ?? null;
      if (isCurrentRequest() && (!liveEtag || liveEtag !== hydratedEtag)) {
        void cacheLibrary(currentUser.id, serverBooks, liveEtag);
      }
      const enrichScope = `${scope}:${currentUser.id}`;
      const missingDescriptions = serverBooks.some((book) => !book.description?.trim());
      if (
        isOperaLibre
        && missingDescriptions
        && libationEnrichScopeRef.current !== enrichScope
      ) {
        // Audio tags commonly omit the publisher blurb. Libation already has
        // the correct Audible description and returns its matched local book
        // id, so enrich once per session when any book lacks a description.
        // The scope is marked only once a current fetch lands, so a failed or
        // superseded one is tried again on the next load.
        void getLibationBooks()
          .then((catalog) => {
            if (!isCurrentRequest()) return;
            libationEnrichScopeRef.current = enrichScope;
            setLibationBooks(catalog);
            setLibationBooksLoaded(true);
          })
          .catch(() => undefined);
      }
    } catch (loadError) {
      const cachedServer = hydratedServerBooks.length
        ? hydratedServerBooks
        : withoutCachedBookGains(await getCachedLibrary(currentUser.id));
      if (!isCurrentRequest()) return;
      const cached = mergeDeviceAndServerBooks(cachedServer, deviceBooksRef.current);
      applyLoadedBooks(cached, true, true);
      const retryIn = (delayMs: number) => {
        libraryRetryTimerRef.current = window.setTimeout(() => {
          // With no network at all the request could only wait out its
          // timeout, and a browser tab in the background has no one to show
          // the shelf to. Keep a timer pending instead: the app's wake and
          // `online` handlers retry at once only while one is. The phone apps
          // stay hidden for a whole locked-screen or CarPlay session, which
          // is when reaching the server again matters most: it is what ends
          // offline mode and replays the progress saved meanwhile, so another
          // device sees where this one got to.
          const hiddenTab = !native && typeof document !== "undefined" && document.hidden;
          if (hiddenTab || navigator.onLine === false) {
            retryIn(delayMs);
            return;
          }
          libraryRetryTimerRef.current = null;
          void loadBooksRef.current();
        }, delayMs);
      };
      if (isServerNotReadyError(loadError)) {
        unreachableFailuresRef.current = 0;
        // The server answered: it is up, its startup scan just has not
        // published a catalogue yet. Keep the cached shelf without muting
        // anything, and ask again when it said to.
        setIsOffline(false);
        setError("The server is still loading its library. The shelf refreshes once it is ready.");
        retryIn(Math.min(30_000, Math.max(2_000, (loadError.retryAfterSeconds ?? 5) * 1000)));
        return;
      }
      if (isServerBusyError(loadError)) {
        // Reachable and answering, so neither offline nor an error to show.
        unreachableFailuresRef.current = 0;
        setIsOffline(false);
        setError(null);
        keepLoading = !cached.length;
        retryIn(Math.min(30_000, Math.max(1_000, (loadError.retryAfterSeconds ?? 2) * 1000)));
        return;
      }
      if (isNetworkError(loadError)) {
        const failures = ++unreachableFailuresRef.current;
        if (failures === 1) unreachableSinceRef.current = attemptStartedAt;
        retryIn(libraryReconnectDelayMs(failures));
        if (!libraryOfflineConfirmed(failures, navigator.onLine, Date.now() - unreachableSinceRef.current)) {
          // Not proven offline yet: keep the shelf live, and keep a first
          // launch with nothing cached on its loading state.
          keepLoading = !cached.length;
          return;
        }
      } else {
        unreachableFailuresRef.current = 0;
      }
      setIsOffline(true);
      if (cached.length) {
        setError("Offline mode — showing downloaded books and cached library.");
      } else {
        setError("The audiobook server is not reachable.");
      }
    } finally {
      if (isCurrentRequest() && !keepLoading) setIsLoading(false);
    }
    // storeCanonicalServerProgress and reconcileServerBookGains read only
    // currentUser.id (listed), refs and state setters, so the render that
    // created this callback cannot hand them anything stale.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- the helpers it leaves out read only currentUser.id (listed), refs and state setters
  }, [currentUser.id, enrichWithLibation, isOperaLibre, localMode, native, onServerReachable]);

  return {
    loadBooks
  };
}
