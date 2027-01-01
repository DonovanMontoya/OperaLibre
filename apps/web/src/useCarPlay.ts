import { type RefObject, useEffect, useMemo, useRef, useState } from "react";
import {
  acknowledgeCarSessions,
  addCarPlayListener,
  beginCarLibrarySession,
  getCarPlayState,
  releaseCarPlaybackOwnership,
  setCarPlaybackOwner,
  supportsCarPlay,
  stopCarPlayback,
  syncCarLibrary,
  syncReadingStreakLedger
} from "./carPlay";
import { BOOK_GAIN_DEFAULT } from "./bookVolume";
import { getProfileStats, getServerStorageKey, snapshotMediaUrl } from "./api";
import { displayCoverPath, thumbCoverPath } from "./bookCover";
import { buildCarLibrarySnapshot, type CarPlaybackSession, carSessionIsWorthSaving } from "./carLibrary.ts";
import { cacheProgress, getCachedProgress, getOfflineCoverUrl, offlineQueueLookup, offlineThumbnailLookup, warnCacheFailure } from "./offline";
import type { PluginListenerHandle } from "@capacitor/core";
import type { AuthUser, Book, ProfileStats, Progress } from "./types";
import type { CachedProfileStats } from "./profileCache";
import { freshestProgress, pendingProgress, progressTimestamp, readProgressCheckpoint, recordingIncludesBranch } from "./reliability";
import type { QueuedProgressSave } from "./playbackTypes";
import { progressSeekOptions, progressSeekStorage, recordProgressSeekIntent } from "./progressSeekIntent";

type QueuedCarSession = {
  session: CarPlaybackSession;
  journaled: boolean;
  cached: Promise<boolean>;
  answered: () => boolean;
};

// Either the widget or the open Ledger can start the request on a reader
// change. Keep a single request and snapshot for that server and reader.
function createWidgetLedger(scope: string) {
  let pending: Promise<ProfileStats> | null = null;
  let snapshot: CachedProfileStats | null = null;
  let lastRefreshAt: number | null = null;

  function load() {
    if (pending) return pending;
    const requestedAt = Date.now();
    lastRefreshAt = requestedAt;
    const request = getProfileStats();
    pending = request;
    void request.then((stats) => {
      if (pending !== request) return;
      pending = null;
      snapshot = { stats, cachedAt: new Date(requestedAt).toISOString() };
      return syncReadingStreakLedger(scope, stats, requestedAt);
    }).catch(() => {
      // A failed sync should retry on the next wake or network return.
      if (pending === request) pending = null;
      if (lastRefreshAt === requestedAt) lastRefreshAt = null;
    });
    return request;
  }

  return {
    scope,
    get snapshot() { return snapshot; },
    load,
    onWake() {
      if (!document.hidden && (lastRefreshAt === null || Date.now() - lastRefreshAt >= 60_000)) void load();
    },
    detach() {
      pending = null;
      snapshot = null;
      lastRefreshAt = null;
    }
  };
}

export type WidgetLedger = ReturnType<typeof createWidgetLedger>;

/** The device time a stored copy was recorded, comparable with native session times. */
function localRecordedAt(progress: Progress | null | undefined): number {
  const recordedAt = progress?.localUpdatedAt ?? (progress?.syncStatus === "synced" ? undefined : progress?.updatedAt);
  return recordedAt ? progressTimestamp(recordedAt) : 0;
}

/**
 * Whether this phone holds a durable copy recorded after the native session.
 * Only device times are compared: a server revision uses the server's clock,
 * and skew would let it pass for a later copy and discard the only native one.
 */
function carSessionIsSuperseded(session: CarPlaybackSession, local: Array<Progress | null | undefined>): boolean {
  return Math.max(0, ...local.map(localRecordedAt)) > session.updatedAt;
}

export function useCarPlay({
  acknowledgedServerPositionRef,
  bookGains,
  bookIdsKey,
  books,
  booksRef,
  currentUser,
  downloadedBookIds,
  syncLedger,
  flushProgressSaveQueue,
  intentionalSeekGenerationRef,
  previousCheckpoint,
  progressMutationVersion,
  queuedProgressSaves,
  speed,
  updateBookProgress,
  writeCheckpoint
}: {
  acknowledgedServerPositionRef: RefObject<Map<string, number>>;
  bookGains: Record<string, number>;
  bookIdsKey: string;
  books: Book[];
  booksRef: RefObject<Book[]>;
  currentUser: AuthUser;
  downloadedBookIds: Set<string>;
  syncLedger: boolean;
  flushProgressSaveQueue: () => Promise<void>;
  intentionalSeekGenerationRef: RefObject<Map<string, number>>;
  previousCheckpoint: (bookId: string) => Progress | null;
  progressMutationVersion: RefObject<number>;
  queuedProgressSaves: RefObject<Map<string, QueuedProgressSave>>;
  speed: number;
  updateBookProgress: (bookId: string, saved: Progress) => void;
  writeCheckpoint: (progress: Progress) => boolean;
}) {
  const [carPlaybackBookId, setCarPlaybackBookId] = useState<string | null>(null);
  const carTakeoverAtRef = useRef(0);
  // Book id to the newest native session applied without a durable copy yet,
  // and the recording the phone can continue while offline.
  const unsavedCarSessionsRef = useRef(new Map<string, { updatedAt: number; recording: Progress["recording"] }>());
  // Book id to the newest native session the server rejected in this run.
  const rejectedCarSessionsRef = useRef(new Map<string, number>());

  const carLibrarySignature = useMemo(() => {
    if (!supportsCarPlay()) return "";
    return books
      .map((book) => [
        book.id,
        book.coverArtUrl ?? "",
        book.coverArtContentType ?? "",
        book.localCoverPath ?? "",
        book.hasCoverOverride ?? "",
        Math.floor((book.progress?.bookPositionSeconds ?? 0) / 60),
        book.progress?.status ?? "",
        downloadedBookIds.has(book.id) ? "1" : "0",
        book.tracks.length,
        bookGains[book.id] ?? BOOK_GAIN_DEFAULT
      ].join("~"))
      .join("|");
  }, [books, bookGains, downloadedBookIds]);
  const carPlaybackBook = carPlaybackBookId
    ? books.find((book) => book.id === carPlaybackBookId) ?? null
    : null;

  const scope = `${getServerStorageKey()}:${currentUser.id}`;
  const widgetLedger = useMemo(() => syncLedger && supportsCarPlay()
    ? createWidgetLedger(scope)
    : null, [scope, syncLedger]);
  useEffect(() => {
    beginCarLibrarySession(scope);
  }, [scope]);

  useEffect(() => {
    if (!widgetLedger) return;
    const { onWake } = widgetLedger;
    onWake();
    document.addEventListener("visibilitychange", onWake);
    window.addEventListener("online", onWake);
    return () => {
      widgetLedger.detach();
      document.removeEventListener("visibilitychange", onWake);
      window.removeEventListener("online", onWake);
    };
  }, [widgetLedger]);

  // Save the latest position when the timer fires, without restarting the
  // delay for every progress update within the same minute.
  const libraryRef = useRef({ books, downloadedBookIds, bookGains });
  libraryRef.current = { books, downloadedBookIds, bookGains };
  useEffect(() => {
    if (!supportsCarPlay() || carLibrarySignature === "") return;
    let active = true;
    const timer = window.setTimeout(() => {
      const { books, downloadedBookIds, bookGains } = libraryRef.current;
      const thumbnail = offlineThumbnailLookup(books);
      const mediaUrl = snapshotMediaUrl();
      const hasLocalCopy = (book: Book) => book.source === "device" || !!book.deviceBookId || downloadedBookIds.has(book.id);
      const queues = new Map<Book, ReturnType<typeof offlineQueueLookup>>();
      void buildCarLibrarySnapshot({
        scopePrefix: scope,
        playbackRate: speed,
        books,
        downloadedBookIds,
        bookGains,
        coverUrl: async (book) => {
          const local = await thumbnail(book).catch(() => null);
          return local ?? (book.coverArtUrl ? mediaUrl(thumbCoverPath(book.coverArtUrl)) : null);
        },
        // The lock screen and the car's Now Playing need more than the list
        // thumbnail. Only downloaded books are looked up on disk, so a large
        // library does not probe every book's folder twice.
        nowPlayingCoverUrl: async (book) => {
          // A device import has one picture. Now Playing already falls
          // back to the list image when no separate artwork is supplied.
          if (!book.coverArtUrl) return null;
          const local = hasLocalCopy(book) ? await getOfflineCoverUrl(book).catch(() => null) : null;
          return local ?? mediaUrl(displayCoverPath(book.coverArtUrl));
        },
        resolveTrackUrl: async (book, track) => {
          if (hasLocalCopy(book)) {
            let queue = queues.get(book);
            if (!queue) {
              queue = offlineQueueLookup(book, book.tracks);
              queues.set(book, queue);
            }
            const local = await queue.then(lookup => lookup(track)).catch(() => null);
            if (local) return local;
          }
          return track.streamUrl ? mediaUrl(track.streamUrl) : null;
        }
      })
        .then((snapshot) => {
          if (active) return syncCarLibrary(snapshot);
        })
        .catch(() => undefined);
    }, 1_500);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [carLibrarySignature, scope, speed]);

  const carEventHandlersRef = useRef({
    playbackStarted: (_bookId: string) => {},
    sync: () => {}
  });

  useEffect(() => {
    if (!supportsCarPlay()) return;
    let active = true;
    const handles: Array<PluginListenerHandle | null> = [];
    const sync = () => {
      if (active) carEventHandlersRef.current.sync();
    };
    void addCarPlayListener("carPlaybackStarted", (event) => {
      if (!active) return;
      carEventHandlersRef.current.playbackStarted(event.bookId);
    }).then((handle) => {
      if (!active) void handle?.remove();
      else handles.push(handle);
    });
    void addCarPlayListener("carPlaybackEnded", () => {
      if (!active) return;
      setCarPlaybackOwner(null);
      setCarPlaybackBookId(null);
      sync();
    }).then((handle) => {
      if (!active) void handle?.remove();
      else handles.push(handle);
    });
    void addCarPlayListener("carDisconnected", sync).then((handle) => {
      if (!active) void handle?.remove();
      else handles.push(handle);
    });
    document.addEventListener("visibilitychange", sync);
    sync();
    return () => {
      active = false;
      document.removeEventListener("visibilitychange", sync);
      for (const handle of handles) void handle?.remove();
    };
  }, [bookIdsKey, currentUser.id]);

  async function adoptCarPlaybackState() {
    if (!supportsCarPlay()) return;
    const state = await getCarPlayState().catch(() => null);
    if (!state) return;
    const takeoverIsSettling = Date.now() - carTakeoverAtRef.current < 5_000;
    if (!state.carOwnedBookId || !takeoverIsSettling) {
      setCarPlaybackOwner(state.carOwnedBookId);
      setCarPlaybackBookId(state.carOwnedBookId);
    }
    if (state.sessions.length > 0) await saveCarPlaybackSessions(state.sessions);
  }

  async function readCachedCarProgress(sessions: CarPlaybackSession[]) {
    return new Map(await Promise.all(sessions.map(async ({ bookId }) =>
      [bookId, await getCachedProgress(currentUser.id, bookId).catch(() => null)] as const)));
  }

  function queueCarPlaybackSessions(sessions: CarPlaybackSession[], cachedProgress: Map<string, Progress | null>) {
    const queued: QueuedCarSession[] = [];
    for (const session of sessions) {
      const book = booksRef.current.find((candidate) => candidate.id === session.bookId);
      if (!book) continue;
      const checkpoint = readProgressCheckpoint(window.localStorage, getServerStorageKey(), currentUser.id, book.id);
      // Native retains a session until it is saved, so it can come back after
      // the phone has recorded and saved a later position.
      if (carSessionIsSuperseded(session, [checkpoint, cachedProgress.get(book.id)])) {
        queued.push({ session, journaled: true, cached: Promise.resolve(true), answered: () => true });
        continue;
      }
      // The server kept another copy; resending on its new revision would
      // overwrite it, so the session stays native until something newer.
      const rejectedAt = rejectedCarSessionsRef.current.get(book.id);
      if (rejectedAt !== undefined && session.updatedAt <= rejectedAt) continue;
      // An applied session shows on the shelf before any copy of it is
      // durable, so it would otherwise look unchanged on the next sync.
      const unsavedSession = unsavedCarSessionsRef.current.get(book.id);
      const unsaved = unsavedSession !== undefined && session.updatedAt >= unsavedSession.updatedAt;
      if (!unsaved && !carSessionIsWorthSaving(session, book)) {
        queued.push({ session, journaled: true, cached: Promise.resolve(true), answered: () => true });
        continue;
      }
      // A retained session can outlive the copy it continued from, and the
      // shelf can show a later revision after a restart. The session is sent
      // on the revision native recorded it against, or else on a local copy's
      // base, never on the shelf's; with neither it stays on this phone. An
      // empty base only says the shelf listed no progress, so a local copy's
      // own base wins over it; a legacy copy has none and must not demote the
      // save to timestamp ordering.
      const cached = cachedProgress.get(book.id) ?? null;
      const stored = checkpoint ?? cached;
      // The journal falls behind once storage refuses writes. A save built on
      // it repeats a sequence the server has seen and is refused, so follow the
      // newest copy known. One recorded after this session is not its parent,
      // and following it would let an older car position replace it. The
      // session's own last attempt is, though each retry is stamped later.
      const latest = previousCheckpoint(book.id);
      const prior = unsavedSession?.recording;
      const ownAttempt = unsaved && prior?.editId !== undefined && latest?.recording?.editId === prior.editId;
      const journal = latest && (ownAttempt || localRecordedAt(latest) <= session.updatedAt) ? latest : checkpoint;
      const local = journal && cached?.syncStatus ? freshestProgress(journal, cached) : journal ?? cached;
      const localBase = local?.syncStatus
        ? local.baseUpdatedAt ?? (local.syncStatus === "synced" ? local.updatedAt : undefined)
        : undefined;
      const nativeBase = typeof session.baseUpdatedAt === "string"
        && (session.baseUpdatedAt !== "" || localBase === undefined) ? session.baseUpdatedAt : undefined;
      const remote = book.source !== "device" && (local !== null || nativeBase !== undefined);
      const newIntentionalSeek = session.intentionalRegression
        && (!stored?.localUpdatedAt || session.updatedAt > progressTimestamp(stored.localUpdatedAt));
      // The phone may have listened or sought again with both stores full.
      // Retry its edit only if it continues this exact native session.
      const continuedSeek = unsavedSession?.updatedAt === session.updatedAt && latest?.unansweredSeek
        && latest.recording && prior && latest.recording.sequence > prior.sequence
        && recordingIncludesBranch(latest.recording, prior)
        ? latest : null;
      const progress = continuedSeek ?? pendingProgress({
        bookId: book.id,
        trackId: session.trackId,
        positionSeconds: Math.max(0, session.positionSeconds),
        bookPositionSeconds: Math.max(0, session.bookPositionSeconds),
        durationSeconds: session.durationSeconds ?? book.durationSeconds ?? null,
        updatedAt: new Date(session.updatedAt).toISOString(),
        finishedOverride: book.progress?.finishedOverride ?? null
      }, local, nativeBase, newIntentionalSeek, session.bookPositionSeconds);
      if (!continuedSeek && nativeBase !== undefined) progress.baseUpdatedAt = nativeBase;
      const seekIntent = newIntentionalSeek && remote
        ? recordProgressSeekIntent(progressSeekStorage(), getServerStorageKey(), currentUser.id, book.id,
          progress.unansweredSeek?.targetBookPosition ?? undefined, progressTimestamp(progress.updatedAt))
        : undefined;
      progressMutationVersion.current += 1;
      const journaled = writeCheckpoint(progress);
      if (journaled) unsavedCarSessionsRef.current.delete(book.id);
      else if (!continuedSeek) unsavedCarSessionsRef.current.set(book.id, {
        updatedAt: Math.max(unsavedSession?.updatedAt ?? 0, session.updatedAt), recording: progress.recording
      });
      const cacheWrite = cacheProgress(currentUser.id, progress).then(() => true, (error: unknown) => {
        warnCacheFailure("cache listening progress")(error);
        return false;
      });
      updateBookProgress(book.id, progress);
      let answered = false;
      queued.push({ session, journaled, cached: cacheWrite, answered: () => answered });
      if (!remote) continue;
      const previousResponse = queuedProgressSaves.current.get(book.id)?.onServerResponse;
      queuedProgressSaves.current.set(book.id, {
        bookId: book.id,
        progress,
        isPaused: true,
        seekIntentId: seekIntent?.id,
        carSeek: newIntentionalSeek,
        // Only a new car seek supersedes a phone gesture still waiting to save.
        intentionalSeekGeneration: newIntentionalSeek && !continuedSeek
          ? intentionalSeekGenerationRef.current.get(book.id) ?? 0
          : 0,
        // A session that only listened on can still follow the phone's unanswered restart.
        intentionalRegression: progressSeekOptions(null, progress,
          acknowledgedServerPositionRef.current.get(book.id)).intentionalRegression,
        onServerResponse: (saved) => {
          previousResponse?.(saved);
          if (saved.accepted !== false) answered = true;
          else rejectedCarSessionsRef.current.set(book.id,
            Math.max(rejectedCarSessionsRef.current.get(book.id) ?? 0, session.updatedAt));
        }
      });
    }
    return queued;
  }

  /**
   * Native keeps each checkpoint until it is acknowledged, so a changed
   * position is acknowledged only once localStorage, IndexedDB, or the server
   * holds it. Anything else stays native for the next sync or launch.
   */
  async function flushCarPlaybackSessions(queued: QueuedCarSession[]) {
    if (queuedProgressSaves.current.size > 0) await flushProgressSaveQueue();
    const released = queued.filter((entry) => entry.journaled || entry.answered());
    await acknowledgeSavedCarSessions(released);
    // Only a session nothing else holds waits for IndexedDB, which can stall.
    await Promise.all(queued.filter((entry) => !released.includes(entry)).map(async (entry) => {
      if (await entry.cached) await acknowledgeSavedCarSessions([entry]);
    }));
  }

  async function acknowledgeSavedCarSessions(saved: QueuedCarSession[]) {
    for (const { session } of saved) {
      const unsavedAt = unsavedCarSessionsRef.current.get(session.bookId)?.updatedAt;
      if (unsavedAt !== undefined && unsavedAt <= session.updatedAt) unsavedCarSessionsRef.current.delete(session.bookId);
    }
    await acknowledgeCarSessions(saved.map((entry) => entry.session)).catch(() => undefined);
  }

  async function saveCarPlaybackSessions(sessions: CarPlaybackSession[]) {
    await flushCarPlaybackSessions(queueCarPlaybackSessions(sessions, await readCachedCarProgress(sessions)));
  }

  async function stopCarPlaybackForRemoval(bookId: string) {
    if (!supportsCarPlay()) return;
    const state = await stopCarPlayback(bookId);
    setCarPlaybackOwner(state.carOwnedBookId);
    setCarPlaybackBookId(state.carOwnedBookId);
    const cachedProgress = await readCachedCarProgress(state.sessions);
    void flushCarPlaybackSessions(queueCarPlaybackSessions(state.sessions, cachedProgress)).catch(() => undefined);
  }

  function takeOverFromCar() {
    carTakeoverAtRef.current = Date.now();
    releaseCarPlaybackOwnership();
    setCarPlaybackBookId(null);
  }

  return {
    widgetLedger,
    adoptCarPlaybackState,
    carEventHandlersRef,
    carPlaybackBook,
    carPlaybackBookId,
    setCarPlaybackBookId,
    takeOverFromCar,
    stopCarPlaybackForRemoval
  };
}
