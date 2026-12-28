import { type Dispatch, type RefObject, type SetStateAction, useRef } from "react";
import type { AuthUser, Book, Progress, Track } from "./types";
import { trackOffsetSeconds } from "./formatting";
import {
  adoptableServerProgress,
  freshestProgress,
  identifyProgressRecording,
  fromOtherProgressWriter,
  pendingProgress,
  rebasePendingProgress,
  syncedProgress,
  progressAfterSave,
  progressTimestamp,
  readProgressCheckpoint,
  resolveProgressLocation,
  saveWasOverruled,
  serverRevisionFromSummary,
  shouldFlagIntentionalRegression,
  summarizeBookProgress,
  writeProgressCheckpoint
} from "./reliability";
import { getFreshProgress, getServerStorageKey, saveProgress } from "./api";
import { cacheProgress, getCachedProgress, warnCacheFailure } from "./offline";
import { getDeviceBooks, saveDeviceProgress } from "./localLibrary";
import type { PendingSeek, QueuedProgressSave } from "./playbackTypes";
import type { ProgressRetry, WaitingProgressSave } from "./progressRetry";
import type { NativeForegroundSyncGate } from "./nativeAudioState";
import type { NativePlayerSheet } from "./PlayerSheets";
import type { NativeTab } from "./nativeTabs";
import { acknowledgeProgressSeekIntent, progressSeekStorage, progressSeekOptions, readProgressSeekIntent } from "./progressSeekIntent";


/** Whether a copy is the server's acknowledgement of exactly this spot. */
function acknowledgedAt(progress: Progress | null, bookId: string, trackId: string, positionSeconds: number): boolean {
  return progress?.bookId === bookId && progress.syncStatus === "synced" && progress.accepted !== false
    && progress.trackId === trackId && progress.positionSeconds === positionSeconds;
}

/** The IndexedDB copy, or null if the read stalls: every waiting save would wait behind it. */
async function cachedProgressInTime(userId: string, bookId: string): Promise<Progress | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((resolve) => { timer = setTimeout(() => resolve(null), 2_000); });
  try {
    return await Promise.race([getCachedProgress(userId, bookId).catch(() => null), late]);
  } finally {
    clearTimeout(timer);
  }
}

export function useProgressSync({
  playbackBaselineRef,
  playbackSettingsRef,
  clipPreviewBookIdRef,
  acknowledgedSeekGenerationRef,
  acknowledgedServerPositionRef,
  activeTrackIndex,
  audioRef,
  books,
  currentTrack,
  currentUser,
  foregroundAdoptInFlightRef,
  intentionalSeekGenerationRef,
  intentionalSeekTargetRef,
  seenFinishedMarkRef,
  native,
  nativeAudio,
  nativeForegroundSyncGateRef,
  nativePlaybackPlayingRef,
  overruledSaveRef,
  pausePlayback,
  pendingSeekRef,
  playWhenTrackLoads,
  playbackActionVersionRef,
  playbackBook,
  playbackSessionVersion,
  playbackTouchedRef,
  position,
  progressMutationVersion,
  progressRetry,
  progressSaveAbortController,
  playerOnScreen = () => document.visibilityState === "visible",
  progressSaveDrainPromiseRef,
  queuedProgressSaves,
  restoredProgressBookId,
  resumeAutoplayBookIdRef,
  resumeAutoplayPendingRef,
  resumeReconciliationBookIdRef,
  setBooks,
  setCurrentTrackId,
  setDuration,
  setIsPlaying,
  setNativePlayerSheet,
  setNativePlayerView,
  setNativeTab,
  setPendingSeek,
  setPlaybackBookId,
  setPosition,
  showMediaClock,
  wantsAutoplayRef
}: {
  playbackBaselineRef: RefObject<Progress | null>;
  /** The playback rate, read when a save is queued. */
  playbackSettingsRef?: RefObject<{ rate: number }>;
  clipPreviewBookIdRef: RefObject<string | null>;
  acknowledgedSeekGenerationRef: RefObject<Map<string, number>>;
  acknowledgedServerPositionRef: RefObject<Map<string, number>>;
  activeTrackIndex: number;
  audioRef: RefObject<HTMLAudioElement | null>;
  books: Book[];
  currentTrack: Track | null;
  currentUser: AuthUser;
  foregroundAdoptInFlightRef: RefObject<boolean>;
  intentionalSeekGenerationRef: RefObject<Map<string, number>>;
  intentionalSeekTargetRef: RefObject<Map<string, number>>;
  seenFinishedMarkRef: RefObject<Map<string, number>>;
  native: boolean;
  nativeAudio: boolean;
  nativeForegroundSyncGateRef: RefObject<NativeForegroundSyncGate>;
  nativePlaybackPlayingRef: RefObject<boolean>;
  overruledSaveRef: RefObject<Map<string, Progress>>;
  pausePlayback: (audio: HTMLAudioElement | null | undefined) => void;
  pendingSeekRef: RefObject<PendingSeek | null>;
  playWhenTrackLoads: RefObject<boolean>;
  playbackActionVersionRef: RefObject<number>;
  playbackBook: Book | null;
  playbackSessionVersion: RefObject<number>;
  playbackTouchedRef: RefObject<boolean>;
  position: number;
  progressMutationVersion: RefObject<number>;
  /** Absent for Jellyfin, which would take a late save over another device's newer place. */
  progressRetry?: ProgressRetry;
  progressSaveAbortController: RefObject<AbortController | null>;
  playerOnScreen?: () => boolean;
  progressSaveDrainPromiseRef: RefObject<Promise<void> | null>;
  queuedProgressSaves: RefObject<Map<string, QueuedProgressSave>>;
  restoredProgressBookId: RefObject<string | null>;
  resumeAutoplayBookIdRef: RefObject<string | null>;
  resumeAutoplayPendingRef: RefObject<boolean>;
  resumeReconciliationBookIdRef: RefObject<string | null>;
  setBooks: Dispatch<SetStateAction<Book[]>>;
  setCurrentTrackId: Dispatch<SetStateAction<string | null>>;
  setDuration: Dispatch<SetStateAction<number>>;
  setIsPlaying: Dispatch<SetStateAction<boolean>>;
  setNativePlayerSheet: Dispatch<SetStateAction<NativePlayerSheet>>;
  setNativePlayerView: Dispatch<SetStateAction<"details" | "chapters" | "now">>;
  setNativeTab: Dispatch<SetStateAction<NativeTab>>;
  setPendingSeek: (value: PendingSeek | null) => void;
  setPlaybackBookId: Dispatch<SetStateAction<string | null>>;
  setPosition: Dispatch<SetStateAction<number>>;
  showMediaClock: () => boolean;
  wantsAutoplayRef: RefObject<boolean>;
}) {
  const journaledSeekRef = useRef(new Map<string, { generation: number; editId: string }>());
  // What the last save this hook sent for each book told the server besides
  // the position, once the server acknowledged it.
  const acknowledgedPlaybackRef = useRef(new Map<string, { isPaused: boolean; speed: number | undefined }>());
  // The checkpoint localStorage last refused, with what storage held when it
  // was made, so the chain of saves does not break. Restore can follow an
  // unanswered seek here, but CarPlay still needs a durable copy to release it.
  const unwrittenCheckpointsRef = useRef(new Map<string, { progress: Progress; stored: string }>());
  const readJournalRef = useRef(new Map<string, string>());
  const foregroundProgressActionsRef = useRef({
    nativeAudio, persistProgress, adoptNewerServerProgress, resendProgress, refreshClock: showMediaClock
  });
  foregroundProgressActionsRef.current = {
    nativeAudio, persistProgress, adoptNewerServerProgress, resendProgress, refreshClock: showMediaClock
  };

  /** The checkpoint the next save follows. */
  function previousCheckpoint(bookId: string): Progress | null {
    const stored = readProgressCheckpoint(window.localStorage, getServerStorageKey(), currentUser.id, bookId);
    const key = unwrittenCheckpointKey(bookId);
    readJournalRef.current.set(key, JSON.stringify(stored));
    const unwritten = unwrittenCheckpointsRef.current.get(key);
    if (!unwritten) return stored;
    // A copy that reached storage since, from here or elsewhere, is newer.
    if (JSON.stringify(stored) === unwritten.stored) return unwritten.progress;
    unwrittenCheckpointsRef.current.delete(key);
    return stored;
  }

  /**
   * What the journal holds, for reconciling. A refused checkpoint counts once
   * the server has answered it; one still pending must not outrank a copy
   * CarPlay or another device recorded after it.
   */
  function readCheckpoint(bookId: string): Progress | null {
    const previous = previousCheckpoint(bookId);
    return previous?.syncStatus === "synced" ? previous
      : readProgressCheckpoint(window.localStorage, getServerStorageKey(), currentUser.id, bookId);
  }

  /** Whether storage took the checkpoint; the next save follows it either way. */
  function writeCheckpoint(progress: Progress): boolean {
    const key = unwrittenCheckpointKey(progress.bookId);
    if (writeProgressCheckpoint(window.localStorage, getServerStorageKey(), currentUser.id, progress)) {
      unwrittenCheckpointsRef.current.delete(key);
      return true;
    }
    // Another tab can write between the read this checkpoint was built on and
    // the refusal, so the read is the baseline.
    unwrittenCheckpointsRef.current.set(key, { progress, stored: readJournalRef.current.get(key) ?? "null" });
    return false;
  }

  /**
   * The local copy a reply to `entry` is reconciled against. A refused
   * checkpoint made after the entry is this hook's later edit. Otherwise the
   * entry is the reply's own checkpoint, or a copy CarPlay recorded no earlier,
   * and the journal on disk is older than both.
   */
  function checkpointForReply(entry: QueuedProgressSave): Progress | null {
    const previous = previousCheckpoint(entry.bookId);
    if (!previous || unwrittenCheckpointsRef.current.get(unwrittenCheckpointKey(entry.bookId))?.progress !== previous) {
      return previous;
    }
    return progressTimestamp(previous.localUpdatedAt ?? previous.updatedAt)
      > progressTimestamp(entry.progress.localUpdatedAt ?? entry.progress.updatedAt) ? previous : entry.progress;
  }

  // The hook outlives a sign-out or a change of server.
  function unwrittenCheckpointKey(bookId: string) {
    return JSON.stringify([getServerStorageKey(), currentUser.id, bookId]);
  }

  // Live playback checkpoints stay local every 2s for crash durability, while
  // periodic network PUTs run every 15s (explicit pauses, seeks, track/book
  // switches, and pagehide/visibility transitions always flush immediately).
  const NETWORK_PROGRESS_SYNC_INTERVAL_MS = 15_000;
  const lastNetworkSaveAtRef = useRef(0);

  function persistProgress(options?: { keepalive?: boolean; periodic?: boolean }): Promise<void> {
    if (playbackBook && clipPreviewBookIdRef.current === playbackBook.id) return Promise.resolve();
    if (
      !playbackBook ||
      restoredProgressBookId.current !== playbackBook.id ||
      !currentTrack ||
      !audioRef.current
    ) {
      return Promise.resolve();
    }
    const reconciling = resumeReconciliationBookIdRef.current === playbackBook.id;
    if (!playbackTouchedRef.current) {
      return Promise.resolve();
    }

    const pending = pendingSeekRef.current;
    if (pending && pending.trackId !== currentTrack.id) {
      return Promise.resolve();
    }
    const trackPosition = pending
      ? Math.max(0, pending.positionSeconds)
      : Number.isFinite(audioRef.current.currentTime)
        ? Math.max(0, audioRef.current.currentTime)
        : Math.max(0, position);
    const newIntentionalSeek = (intentionalSeekGenerationRef.current.get(playbackBook.id) ?? 0)
      > Math.max(acknowledgedSeekGenerationRef.current.get(playbackBook.id) ?? 0,
        journaledSeekRef.current.get(playbackBook.id)?.generation ?? 0);
    const journal = previousCheckpoint(playbackBook.id);
    const seekIntent = readProgressSeekIntent(progressSeekStorage(), getServerStorageKey(), currentUser.id, playbackBook.id);
    const baseline = playbackBaselineRef.current;
    const foreignJournal = fromOtherProgressWriter(journal)
      && (!baseline?.recording?.editId || baseline.recording.editId !== journal?.recording?.editId);
    // Leave a different window's offline seek available for its replay.
    if (foreignJournal && !newIntentionalSeek && journal?.syncStatus === "pending"
      && progressSeekOptions(seekIntent, journal).intentionalSeek) return Promise.resolve();
    // CarPlay can save a later edit in this window while the phone player is idle.
    const newerLocalEdit = journal?.localWriterId && !foreignJournal
      && progressTimestamp(journal.localUpdatedAt ?? journal.updatedAt) > progressTimestamp(baseline?.localUpdatedAt ?? baseline?.updatedAt ?? "0");
    // Hiding the app saves with keepalive. A paused player still where the
    // server last acknowledged it, at the same speed, has nothing to send,
    // and a fresh write would only restamp the server's copy on every app
    // switch. Anything not yet acknowledged (a queued or in-flight save, a
    // seek, an edit from CarPlay or another tab, a refused checkpoint) still
    // goes out, since a hide may be the last chance to save.
    if (options?.keepalive && !reconciling && !pending && !newIntentionalSeek && !seekIntent
      && !foreignJournal && !newerLocalEdit
      && (nativeAudio ? !nativePlaybackPlayingRef.current : audioRef.current.paused)
      && !queuedProgressSaves.current.has(playbackBook.id) && !progressSaveDrainPromiseRef.current
      && !unwrittenCheckpointsRef.current.has(unwrittenCheckpointKey(playbackBook.id))
      && acknowledgedPlaybackRef.current.get(playbackBook.id)?.isPaused === true
      && acknowledgedPlaybackRef.current.get(playbackBook.id)?.speed === playbackSettingsRef?.current.rate
      && acknowledgedAt(baseline, playbackBook.id, currentTrack.id, trackPosition)
      && acknowledgedAt(journal, playbackBook.id, currentTrack.id, trackPosition)) {
      return Promise.resolve();
    }
    const previous = baseline?.bookId === playbackBook.id && !newerLocalEdit ? baseline : foreignJournal ? null : journal;
    const localProgress = pendingProgress({
      bookId: playbackBook.id,
      trackId: currentTrack.id,
      positionSeconds: trackPosition,
      bookPositionSeconds: trackOffsetSeconds(playbackBook, activeTrackIndex) + trackPosition,
      durationSeconds: pending
        ? currentTrack.durationSeconds
        : Number.isFinite(audioRef.current.duration) ? audioRef.current.duration : currentTrack.durationSeconds,
      updatedAt: new Date().toISOString(),
      finishedOverride: playbackBook.progress?.finishedOverride ?? null,
      finishedMarkedAt: playbackBook.progress?.finishedMarkedAt
    }, previous, foreignJournal && !previous && !newIntentionalSeek ? ""
      : serverRevisionFromSummary(playbackBook.progress), newIntentionalSeek,
      intentionalSeekTargetRef.current.get(playbackBook.id), seenFinishedMarkRef.current.get(playbackBook.id));
    playbackBaselineRef.current = localProgress;
    if (!reconciling) progressMutationVersion.current += 1;
    if (newIntentionalSeek) {
      journaledSeekRef.current.set(playbackBook.id, {
        generation: intentionalSeekGenerationRef.current.get(playbackBook.id)!,
        editId: localProgress.unansweredSeek!.editId
      });
      overruledSaveRef.current.delete(playbackBook.id);
    }
    writeCheckpoint(localProgress);
    void cacheProgress(currentUser.id, localProgress).catch(warnCacheFailure("cache listening progress"));
    if (playbackBook.deviceBookId) {
      const deviceBook = getDeviceBooks().find((book) => book.id === playbackBook.deviceBookId);
      const deviceTrack = deviceBook?.tracks[activeTrackIndex];
      if (deviceTrack) saveDeviceProgress(playbackBook.deviceBookId, { ...localProgress, bookId: playbackBook.deviceBookId, trackId: deviceTrack.id });
    }
    updateBookProgress(playbackBook.id, localProgress);
    if (playbackBook.source === "device" || reconciling) {
      return Promise.resolve();
    }

    const existingQueued = queuedProgressSaves.current.get(playbackBook.id);
    const now = Date.now();
    if (
      options?.periodic
      && !newIntentionalSeek
      && !existingQueued
      && now - lastNetworkSaveAtRef.current < NETWORK_PROGRESS_SYNC_INTERVAL_MS
    ) {
      return Promise.resolve();
    }
    lastNetworkSaveAtRef.current = now;
    const persistedIntent = progressSeekOptions(foreignJournal && !newIntentionalSeek ? null : seekIntent, localProgress, acknowledgedServerPositionRef.current.get(playbackBook.id));
    const intentionalSeekGeneration = Math.max(
      existingQueued?.intentionalSeekGeneration ?? 0,
      intentionalSeekGenerationRef.current.get(playbackBook.id) ?? 0
    );
    const intentionalRegression =
      (existingQueued?.intentionalRegression ?? false) ||
      persistedIntent.intentionalRegression ||
      shouldFlagIntentionalRegression(
        intentionalSeekTargetRef.current.get(playbackBook.id),
        acknowledgedServerPositionRef.current.get(playbackBook.id)
      );
    queuedProgressSaves.current.set(playbackBook.id, {
      bookId: playbackBook.id,
      progress: localProgress,
      isPaused: nativeAudio ? !nativePlaybackPlayingRef.current : audioRef.current.paused,
      intentionalSeekGeneration,
      carSeek: existingQueued?.carSeek,
      seekIntentId: persistedIntent.intentionalSeek ? seekIntent?.id : undefined,
      intentionalRegression,
      keepalive: (existingQueued?.keepalive ?? false) || options?.keepalive === true,
      speed: playbackSettingsRef?.current.rate,
      onServerResponse: existingQueued?.onServerResponse
    });
    return flushProgressSaveQueue();
  }

  function flushProgressSaveQueue(): Promise<void> {
    const existingDrain = progressSaveDrainPromiseRef.current;
    if (existingDrain) {
      return existingDrain;
    }
    const drain = (async () => {
      while (queuedProgressSaves.current.size > 0) {
        const entry = queuedProgressSaves.current.values().next().value as QueuedProgressSave;
        queuedProgressSaves.current.delete(entry.bookId);
        const abortController = new AbortController();
        progressSaveAbortController.current = abortController;
        const scope = progressScope();
        let answered = false;
        const seekIntent = entry.seekIntentId
          ? readProgressSeekIntent(progressSeekStorage(), getServerStorageKey(), currentUser.id, entry.bookId) : null;
        const persistedSeekPending = !!seekIntent && seekIntent.id === entry.seekIntentId;
        const intentionalSeek = persistedSeekPending || entry.carSeek === true || !!entry.progress.unansweredSeek
          || entry.intentionalSeekGeneration > (acknowledgedSeekGenerationRef.current.get(entry.bookId) ?? 0);
        try {
          const saved = await saveProgress(
            entry.bookId,
            {
              trackId: entry.progress.trackId,
              positionSeconds: entry.progress.positionSeconds,
              bookPositionSeconds: entry.progress.bookPositionSeconds,
              durationSeconds: entry.progress.durationSeconds,
              updatedAt: entry.progress.updatedAt,
              baseUpdatedAt: entry.progress.baseUpdatedAt,
              recording: entry.progress.recording
            },
            {
              isPaused: entry.isPaused,
              intentionalRegression: entry.intentionalRegression && intentionalSeek,
              intentionalSeek,
              seenFinishedMark: progressSeekOptions(persistedSeekPending ? seekIntent : null, entry.progress).seenFinishedMark,
              signal: abortController.signal,
              keepalive: entry.keepalive === true,
              speed: entry.speed
            }
          );
          answered = true;
          progressRetry?.answered(entry.bookId);
          updatePlaybackBaseline(entry.progress, saved);
          acknowledgedPlaybackRef.current.set(entry.bookId, { isPaused: entry.isPaused, speed: entry.speed });
          entry.onServerResponse?.(saved);
          acknowledgeProgressSeekIntent(progressSeekStorage(), getServerStorageKey(), currentUser.id, entry.bookId, entry.seekIntentId);
          acknowledgedServerPositionRef.current.set(entry.bookId, saved.bookPositionSeconds);
          acknowledgeSeekGeneration(entry.bookId, entry.intentionalSeekGeneration);
          const local = checkpointForReply(entry);
          const reconciled = progressAfterSave(local, entry.progress, saved);
          if (reconciled !== saved) {
            const rebased = rebasePendingProgress(reconciled, entry.progress, saved);
            if (rebased !== reconciled) {
              const book = books.find((candidate) => candidate.id === entry.bookId);
              if (book) storeProgressCopies(book, rebased);
              const queued = queuedProgressSaves.current.get(entry.bookId);
              if (queued) queued.progress = rebasePendingProgress(queued.progress, entry.progress, saved);
            }
          }
          if (reconciled === saved) {
            const book = books.find((candidate) => candidate.id === entry.bookId);
            // Another tab may have journaled a seek since the first reconciliation.
            if (book) storeCanonicalServerProgress(book, saved, entry.progress, undefined, checkpointForReply(entry));
            if (saveWasOverruled(entry.progress, saved)) {
              overruledSaveRef.current.set(entry.bookId, entry.progress);
              void foregroundProgressActionsRef.current.adoptNewerServerProgress();
            }
          }
        } catch (error) {
          if (!answered) progressRetry?.keep(entry, scope, error);
        } finally {
          if (progressSaveAbortController.current === abortController) {
            progressSaveAbortController.current = null;
          }
        }
      }
    })().finally(() => {
      if (progressSaveDrainPromiseRef.current === drain) {
        progressSaveDrainPromiseRef.current = null;
        if (queuedProgressSaves.current.size > 0) {
          void flushProgressSaveQueue();
        }
      }
    });
    progressSaveDrainPromiseRef.current = drain;
    return drain;
  }

  /** The server and account a save belongs to. */
  function progressScope() {
    return JSON.stringify([getServerStorageKey(), currentUser.id]);
  }

  /**
   * Keep a save that restoring or the shelf's replay sent and got no answer
   * to. A journal from before revisions were kept is ordered by the one it was
   * just compared with, since its clock alone cannot tell a later save apart.
   */
  function retryProgress(unanswered: Progress, scope: string, error: unknown, serverRevision: string | undefined,
    seek?: ReturnType<typeof progressSeekOptions> | null, seekIntentId?: string) {
    const progress: Progress = unanswered.syncStatus ? unanswered : { ...identifyProgressRecording(unanswered),
      syncStatus: "pending", baseUpdatedAt: serverRevision ?? "", acknowledgedUpdatedAt: serverRevision };
    progressRetry?.keep({ bookId: progress.bookId, progress, isPaused: true, intentionalSeekGeneration: 0,
      seekIntentId: seek?.intentionalSeek ? seekIntentId : undefined,
      intentionalRegression: seek?.intentionalRegression ?? false }, scope, error);
  }

  /**
   * Send a save the server never answered again, unchanged: its recording and
   * the server revision it followed are what let the server refuse it once
   * another device has moved on. The local copies may have changed since, so
   * the newest one goes, and none if the server already answered it. A server
   * that cannot refuse it gets it with the listener's next save instead.
   */
  async function resendProgress(save: WaitingProgressSave, ordered: boolean) {
    const { entry, scope } = save;
    const { bookId } = entry;
    if (scope !== progressScope()) {
      progressRetry?.release(save);
      return;
    }
    await progressSaveDrainPromiseRef.current;
    const cached = await cachedProgressInTime(currentUser.id, bookId);
    // A restore sends this book itself, and a queued save is newer.
    if (scope !== progressScope() || progressSaveDrainPromiseRef.current || queuedProgressSaves.current.has(bookId)
      || resumeReconciliationBookIdRef.current === bookId || !progressRetry?.release(save)) return;
    const newest = freshestProgress(previousCheckpoint(bookId), cached, entry.progress);
    if (!ordered || newest?.syncStatus !== "pending") {
      // A later save may have been refused while this retry blocked adoption.
      if (overruledSaveRef.current.has(bookId)) void foregroundProgressActionsRef.current.adoptNewerServerProgress();
      return;
    }
    if (newest.recording?.editId === entry.progress.recording?.editId) {
      queuedProgressSaves.current.set(bookId, { ...entry, progress: newest, keepalive: false });
    } else {
      // A later edit, perhaps from another tab, carries its own seek.
      const seekIntent = readProgressSeekIntent(progressSeekStorage(), getServerStorageKey(), currentUser.id, bookId);
      const seek = progressSeekOptions(seekIntent, newest, acknowledgedServerPositionRef.current.get(bookId));
      queuedProgressSaves.current.set(bookId, { bookId, progress: newest, isPaused: entry.isPaused, speed: entry.speed,
        intentionalSeekGeneration: 0, seekIntentId: seek.intentionalSeek ? seekIntent?.id : undefined,
        intentionalRegression: seek.intentionalRegression });
    }
    await flushProgressSaveQueue();
  }

  function updateBookProgress(bookId: string, saved: Progress) {
    setBooks((existing) =>
      existing.map((book) => {
        if (book.id !== bookId) {
          return book;
        }
        return {
          ...book,
          progress: summarizeBookProgress(book, saved)
        };
      })
    );
  }

  function acknowledgeSeekGeneration(bookId: string, generation: number) {
    const acknowledged = acknowledgedSeekGenerationRef.current;
    if (generation > (acknowledged.get(bookId) ?? 0)) acknowledged.set(bookId, generation);
  }

  function updatePlaybackBaseline(attempted: Progress, saved: Progress) {
    const baseline = playbackBaselineRef.current;
    const pending = baseline?.bookId === attempted.bookId && baseline.syncStatus === "pending";
    const answered = pending && progressAfterSave(baseline, attempted, saved) === saved;
    // A retry can answer a seek after the player closes. Restore can also
    // answer a CarPlay seek that replaced it. Leave newer gestures pending.
    const seek = journaledSeekRef.current.get(attempted.bookId);
    if (seek && attempted.unansweredSeek && (answered || seek.editId === attempted.unansweredSeek.editId)) {
      acknowledgeSeekGeneration(attempted.bookId, seek.generation);
    }
    if (!pending) return;
    if (answered) {
      // A refusal acknowledges the other position without moving this player,
      // and settles its seek, which must not mark the saves that follow.
      playbackBaselineRef.current = saved.accepted === false
        ? { ...baseline, acknowledgedUpdatedAt: saved.updatedAt, unansweredSeek: undefined }
        : syncedProgress(saved, attempted.localUpdatedAt, attempted);
    } else {
      playbackBaselineRef.current = rebasePendingProgress(baseline, attempted, saved);
    }
  }

  // Queue receipts include the latest local copy, accounting for refused writes.
  function storeCanonicalServerProgress(book: Book, saved: Progress, attempted?: Progress | null, journal?: Progress | null,
    local = readCheckpoint(book.id)) {
    if (!saved.trackId && saved.baseUpdatedAt !== undefined && saved.syncStatus !== "synced") return; // Locally summarized edit, without a full checkpoint.
    if (attempted) updatePlaybackBaseline(attempted, saved);
    if (attempted !== undefined) {
      const current = progressAfterSave(local, journal === undefined ? attempted : journal, saved);
      if (current !== saved) {
        const rebased = attempted ? rebasePendingProgress(current, attempted, saved) : current;
        if (rebased !== current) {
          storeProgressCopies(book, rebased);
          const queued = queuedProgressSaves.current.get(book.id);
          if (queued && attempted) queued.progress = rebasePendingProgress(queued.progress, attempted, saved);
        }
        return;
      }
    }
    acknowledgedServerPositionRef.current.set(book.id, saved.bookPositionSeconds);
    const acknowledgedCheckpoint = saved.accepted === true ? attempted ?? local : null;
    const recordedAt = acknowledgedCheckpoint?.localUpdatedAt
      ?? acknowledgedCheckpoint?.updatedAt ?? local?.localUpdatedAt;
    const canonical = syncedProgress(saved, recordedAt, acknowledgedCheckpoint);
    if (saved.accepted === false && local) {
      canonical.baseUpdatedAt = local.baseUpdatedAt;
      overruledSaveRef.current.set(book.id, local);
    }
    storeProgressCopies(book, canonical);
  }

  function storeProgressCopies(book: Book, saved: Progress) {
    writeCheckpoint(saved);
    void cacheProgress(currentUser.id, saved).catch(warnCacheFailure("cache listening progress"));
    if (book.deviceBookId) {
      const deviceBook = getDeviceBooks().find((candidate) => candidate.id === book.deviceBookId);
      const serverTrackIndex = book.tracks.findIndex((track) => track.id === saved.trackId);
      const deviceTrack = serverTrackIndex >= 0 ? deviceBook?.tracks[serverTrackIndex] : null;
      if (deviceBook && deviceTrack) {
        saveDeviceProgress(deviceBook.id, {
          ...saved,
          bookId: deviceBook.id,
          trackId: deviceTrack.id
        });
      }
    }
    updateBookProgress(book.id, saved);
  }

  async function adoptNewerServerProgress() {
    const book = playbackBook;
    const audio = audioRef.current;
    if (
      !book ||
      book.source === "device" ||
      !currentTrack ||
      !audio ||
      restoredProgressBookId.current !== book.id ||
      resumeReconciliationBookIdRef.current === book.id ||
      foregroundAdoptInFlightRef.current ||
      !playerOnScreen() ||
      (nativeAudio && nativeForegroundSyncGateRef.current.shouldDeferServerAdoption())
    ) {
      return;
    }
    const isPaused = nativeAudio ? !nativePlaybackPlayingRef.current : audio.paused;
    if (!isPaused) {
      return;
    }
    if (queuedProgressSaves.current.size > 0 || progressSaveDrainPromiseRef.current) {
      const pendingGeneration = nativeForegroundSyncGateRef.current.generation;
      void flushProgressSaveQueue().then(() => {
        if (nativeForegroundSyncGateRef.current.generation === pendingGeneration) {
          void foregroundProgressActionsRef.current.adoptNewerServerProgress();
        }
      });
      return;
    }
    // This device's own place goes first, even one full storage left only in
    // memory. If the server refuses it, that reply adopts the server's place.
    if (progressRetry?.isWaiting(book.id)) return;
    const foregroundGeneration = nativeForegroundSyncGateRef.current.generation;
    let savedMeanwhile = false;
    const actionVersion = playbackActionVersionRef.current;
    const mutationVersion = progressMutationVersion.current;
    const sessionVersion = playbackSessionVersion.current;
    foregroundAdoptInFlightRef.current = true;
    try {
      const server = await getFreshProgress(book).catch(() => null);
      const cached = await getCachedProgress(currentUser.id, book.id).catch(() => null);
      if (
        !server ||
        !playerOnScreen() ||
        nativeForegroundSyncGateRef.current.generation !== foregroundGeneration ||
        (nativeAudio && nativeForegroundSyncGateRef.current.shouldDeferServerAdoption()) ||
        restoredProgressBookId.current !== book.id ||
        playbackActionVersionRef.current !== actionVersion ||
        progressMutationVersion.current !== mutationVersion ||
        playbackSessionVersion.current !== sessionVersion
      ) {
        return;
      }
      // The answer read above predates a save sent since.
      savedMeanwhile = queuedProgressSaves.current.size > 0 || !!progressSaveDrainPromiseRef.current;
      if (savedMeanwhile || progressRetry?.isWaiting(book.id)) return;
      const checkpoint = readCheckpoint(book.id);
      const overruled = overruledSaveRef.current.get(book.id);
      const adopted = overruled
        ? server
        : adoptableServerProgress(freshestProgress(checkpoint, cached), server);
      if (!adopted) return;
      const location = resolveProgressLocation(book.tracks, adopted);
      if (!location) return;
      playbackBaselineRef.current = syncedProgress(adopted);
      storeCanonicalServerProgress(book, adopted);
      setCurrentTrackId(location.trackId);
      setPendingSeek(location);
      overruledSaveRef.current.delete(book.id);
      setPosition(location.positionSeconds);
      setDuration(
        book.tracks.find((track) => track.id === location.trackId)?.durationSeconds ?? 0
      );
    } finally {
      foregroundAdoptInFlightRef.current = false;
      if (savedMeanwhile || nativeForegroundSyncGateRef.current.generation !== foregroundGeneration) {
        void foregroundProgressActionsRef.current.adoptNewerServerProgress();
      }
    }
  }

  function clearPlaybackSession() {
    playbackBaselineRef.current = null;
    playbackSessionVersion.current += 1;
    playbackTouchedRef.current = false;
    nativePlaybackPlayingRef.current = false;
    playWhenTrackLoads.current = false;
    wantsAutoplayRef.current = false;
    resumeAutoplayBookIdRef.current = null;
    resumeAutoplayPendingRef.current = false;
    resumeReconciliationBookIdRef.current = null;
    pausePlayback(audioRef.current);
    setPlaybackBookId(null);
    setCurrentTrackId(null);
    setPendingSeek(null);
    setPosition(0);
    setDuration(0);
    setIsPlaying(false);
    setNativePlayerSheet(null);
    setNativePlayerView("now");
    if (native) setNativeTab("shelf");
  }

  return {
    clearPlaybackSession,
    flushProgressSaveQueue,
    foregroundProgressActionsRef,
    persistProgress,
    previousCheckpoint,
    progressScope,
    retryProgress,
    storeCanonicalServerProgress,
    updateBookProgress,
    writeCheckpoint
  };
}
