import type { AuthUser, Book, Progress } from "./types";
import { getDeviceBooks, setDeviceBookCompletion } from "./localLibrary";
import { syncedProgress, writeProgressCheckpoint } from "./reliability";
import { getServerStorageKey, setBookCompletion } from "./api";
import { errorMessage } from "./formatting";
import { cacheLibrary, cacheProgress, warnCacheFailure } from "./offline";
import { Capacitor } from "@capacitor/core";
import { haptic } from "./native";
import type { DeviceNotice } from "./ConfirmDialogs";
import type { QueuedProgressSave } from "./playbackTypes";
import type { ProgressRetry } from "./progressRetry";
import { useState, type Dispatch, type RefObject, type SetStateAction } from "react";
import { acknowledgeProgressSeekIntent, progressSeekStorage, readProgressSeekIntent } from "./progressSeekIntent";

export function useBookCompletion({
  audioRef,
  clearPlaybackSession,
  completionPendingBookId,
  currentUser,
  nativePlaybackPlayingRef,
  onBookFinished,
  pausePlayback,
  playbackBookId,
  playbackBookIdRef,
  playbackReportRef,
  playbackTouchedRef,
  progressMutationVersion,
  progressRetry,
  progressScope,
  progressSaveAbortController,
  progressSaveDrainPromiseRef,
  queuedProgressSaves,
  setBooks,
  setCompletionError,
  setCompletionPendingBookId,
  setIsPlaying,
  setUnplayedConfirmationBookId
}: {
  audioRef: RefObject<HTMLAudioElement | null>;
  clearPlaybackSession: () => void;
  completionPendingBookId: string | null;
  currentUser: AuthUser;
  nativePlaybackPlayingRef: RefObject<boolean>;
  onBookFinished: (book: Book, fromPlayback: boolean) => void;
  pausePlayback: (audio: HTMLAudioElement | null | undefined) => void;
  playbackBookId: string | null;
  playbackBookIdRef: RefObject<string | null>;
  playbackReportRef: RefObject<{ stop: () => Promise<unknown>; } | null>;
  playbackTouchedRef: RefObject<boolean>;
  progressMutationVersion: RefObject<number>;
  progressRetry?: ProgressRetry;
  progressScope: () => string;
  progressSaveAbortController: RefObject<AbortController | null>;
  progressSaveDrainPromiseRef: RefObject<Promise<void> | null>;
  queuedProgressSaves: RefObject<Map<string, QueuedProgressSave>>;
  setBooks: Dispatch<SetStateAction<Book[]>>;
  setCompletionError: Dispatch<SetStateAction<DeviceNotice | null>>;
  setCompletionPendingBookId: Dispatch<SetStateAction<string | null>>;
  setIsPlaying: Dispatch<SetStateAction<boolean>>;
  setUnplayedConfirmationBookId: Dispatch<SetStateAction<string | null>>;
}) {
  const [completionConfirmation, setCompletionConfirmation] = useState<{ book: Book; finished: boolean } | null>(null);

  function requestBookCompletion(book: Book, finished: boolean) {
    if (completionPendingBookId === book.id) return;
    setCompletionError(null);
    setCompletionConfirmation({ book, finished });
  }

  function cancelBookCompletion() {
    if (completionPendingBookId === completionConfirmation?.book.id) return;
    setCompletionConfirmation(null);
    setCompletionError(null);
  }

  async function confirmBookCompletion() {
    if (!completionConfirmation) return;
    const { book, finished } = completionConfirmation;
    if (await changeBookCompletion(book, finished)) setCompletionConfirmation(null);
  }

  async function changeBookCompletion(
    book: Book,
    finished: boolean,
    finalProgress?: Pick<Progress, "trackId" | "positionSeconds" | "bookPositionSeconds" | "durationSeconds">,
    resetToUnplayed = false
  ) {
    if (completionPendingBookId === book.id) return false;
    setCompletionPendingBookId(book.id);
    setCompletionError(null);
    const seekIntent = readProgressSeekIntent(progressSeekStorage(), getServerStorageKey(), currentUser.id, book.id);
    const scope = progressScope();
    const heldRetry = finished || resetToUnplayed ? progressRetry?.hold(book.id) : undefined;
    let completed = false;
    let unsent: QueuedProgressSave | undefined;
    try {
      const closingActiveBook = playbackBookId === book.id && (finished || resetToUnplayed);
      const reporting = closingActiveBook ? playbackReportRef.current : null;
      if (closingActiveBook || resetToUnplayed) {
        // Freeze playback before any asynchronous reports. Otherwise a slow stop
        // could let a new progress write land after the deliberate completion/reset.
        if (closingActiveBook) {
          playbackTouchedRef.current = false;
          nativePlaybackPlayingRef.current = false;
          pausePlayback(audioRef.current);
          setIsPlaying(false);
        }
        unsent = queuedProgressSaves.current.get(book.id);
        queuedProgressSaves.current.delete(book.id);
        progressSaveAbortController.current?.abort();
        await progressSaveDrainPromiseRef.current;
        queuedProgressSaves.current.delete(book.id);
        // Drain the stop before changing completion. Teardown then has nothing
        // left to report and cannot restore an old media clock after a reset.
        await reporting?.stop();
      }
      if (heldRetry?.inFlight) await heldRetry.inFlight;
      const completedProgress: Progress | null = finalProgress
        ? {
            bookId: book.id,
            ...finalProgress,
            updatedAt: new Date().toISOString(),
            finishedOverride: finished
          }
        : null;
      let summary: NonNullable<Book["progress"]>;
      if (book.source === "device") {
        const result = setDeviceBookCompletion(book, finished, finalProgress);
        completed = true;
        summary = result.summary;
        writeProgressCheckpoint(
          window.localStorage,
          getServerStorageKey(),
          currentUser.id,
          result.progress
        );
        void cacheProgress(currentUser.id, result.progress).catch(warnCacheFailure("cache listening progress"));
      } else {
        summary = await setBookCompletion(book, finished, finalProgress);
        completed = true;
        if (book.deviceBookId) {
          const deviceBook = getDeviceBooks().find(
            (candidate) => candidate.id === book.deviceBookId
          );
          if (deviceBook) {
            const trackIndex = finalProgress
              ? book.tracks.findIndex((track) => track.id === finalProgress.trackId)
              : -1;
            const deviceTrack = trackIndex >= 0 ? deviceBook.tracks[trackIndex] : null;
            setDeviceBookCompletion(
              deviceBook,
              finished,
              finalProgress && deviceTrack
                ? { ...finalProgress, trackId: deviceTrack.id }
                : undefined
            );
          }
        }
      }
      if (completedProgress) {
        if (book.source !== "device") {
          Object.assign(completedProgress, syncedProgress({ ...completedProgress,
            updatedAt: summary.updatedAt, finishedMarkedAt: summary.finishedMarkedAt }));
        }
        progressMutationVersion.current += 1;
        writeProgressCheckpoint(
          window.localStorage,
          getServerStorageKey(),
          currentUser.id,
          completedProgress
        );
        void cacheProgress(currentUser.id, completedProgress).catch(warnCacheFailure("cache listening progress"));
      }
      acknowledgeProgressSeekIntent(progressSeekStorage(), getServerStorageKey(), currentUser.id, book.id, seekIntent?.id);

      setBooks((existing) => {
        const next = existing.map((candidate) =>
          candidate.id === book.id ? { ...candidate, progress: summary } : candidate
        );
        if (Capacitor.isNativePlatform()) {
          void cacheLibrary(
            currentUser.id,
            next.filter((candidate) => candidate.source !== "device")
          ).catch(warnCacheFailure("cache the library"));
        }
        return next;
      });
      if (playbackBookIdRef.current === book.id && (finished || resetToUnplayed)) {
        clearPlaybackSession();
      }
      if (finished) onBookFinished({ ...book, progress: summary }, finalProgress !== undefined);
      return true;
    } catch (completionFailure) {
      // The book keeps the place it had, which the server may not have yet.
      if (!completed && unsent) progressRetry?.keep(unsent, scope, null);
      setCompletionError({
        bookId: book.id,
        message: errorMessage(completionFailure, resetToUnplayed
          ? `Could not mark ${book.title} unplayed.`
          : `Could not mark ${book.title} ${finished ? "finished" : "unfinished"}.`)
      });
      return false;
    } finally {
      heldRetry?.settle(completed);
      setCompletionPendingBookId(null);
    }
  }

  function markBookUnplayed(book: Book) {
    const firstTrack = book.tracks[0];
    if (!firstTrack || completionPendingBookId === book.id) return;
    haptic("light");
    setCompletionError(null);
    setUnplayedConfirmationBookId(book.id);
  }

  async function confirmBookUnplayed(book: Book) {
    const firstTrack = book.tracks[0];
    if (!firstTrack || completionPendingBookId === book.id) return;
    haptic("light");
    const changed = await changeBookCompletion(
      book,
      false,
      {
        trackId: firstTrack.id,
        positionSeconds: 0,
        bookPositionSeconds: 0,
        durationSeconds: firstTrack.durationSeconds
      },
      true
    );
    if (changed) setUnplayedConfirmationBookId(null);
  }

  return {
    cancelBookCompletion,
    completionConfirmation,
    confirmBookCompletion,
    requestBookCompletion,
    changeBookCompletion,
    confirmBookUnplayed,
    markBookUnplayed
  };
}
