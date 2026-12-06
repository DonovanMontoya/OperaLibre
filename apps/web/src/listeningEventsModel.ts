// Small facts about how a book is listened to, reported as they happen: a
// jump forward, a sleep timer set again, why playback stopped. The server
// keeps them for the year in review. Kept free of the API and React so the
// rules can be tested on their own.

export type SkipSource = "button" | "scrub" | "chapter" | "readAlong" | "other";
export type StopReason = "paused" | "sleepTimer" | "bookEnd" | "closed" | "unknown";

export type ListeningEvent =
  | { kind: "sleepTimerExtended"; minutes: number }
  | { kind: "skipForward"; fromSeconds: number; toSeconds: number; source: SkipSource }
  | { kind: "sessionEnded"; reason: StopReason };

export type ListeningEventHost = {
  send: (bookId: string, event: ListeningEvent, keepalive: boolean) => void;
  now: () => number;
  setTimer: (run: () => void, ms: number) => unknown;
  clearTimer: (timer: unknown) => void;
};

/** A jump shorter than this is nudging, not skipping. */
export const MIN_SKIP_SECONDS = 10;
/** Jumps this close together, each starting where the last landed, are one skip. */
export const SKIP_BURST_MS = 3000;
/** A stop that playback recovers from this quickly (a track change) is not a stop. */
export const STOP_SETTLE_MS = 1500;
/** A reason given this long before playback stops still explains it. */
export const STOP_REASON_MS = 3000;
/** Setting the sleep timer this soon after it stopped the book is keeping going. */
export const SLEEP_EXTEND_WINDOW_MS = 5 * 60_000;

type PendingSkip = { bookId: string; fromSeconds: number; toSeconds: number; source: SkipSource; timer: unknown };

export function createListeningEventReporter(host: ListeningEventHost) {
  let bookId: string | null = null;
  let playing = false;
  let positionSeconds = 0;
  let stopReason: { reason: StopReason; at: number } | null = null;
  let pendingStop: { bookId: string; timer: unknown } | null = null;
  let pendingSkip: PendingSkip | null = null;
  let sleepStoppedAt: number | null = null;

  function flushSkip() {
    const skip = pendingSkip;
    pendingSkip = null;
    if (!skip) return;
    host.clearTimer(skip.timer);
    if (skip.toSeconds - skip.fromSeconds < MIN_SKIP_SECONDS) return;
    host.send(skip.bookId, { kind: "skipForward", fromSeconds: skip.fromSeconds, toSeconds: skip.toSeconds, source: skip.source }, false);
  }

  function settlePendingStopNow() {
    if (!pendingStop) return;
    host.clearTimer(pendingStop.timer);
    settleStop(pendingStop.bookId);
  }

  function settleStop(stoppedBookId: string) {
    pendingStop = null;
    const reason = stopReason && host.now() - stopReason.at <= STOP_REASON_MS + STOP_SETTLE_MS ? stopReason.reason : "unknown";
    stopReason = null;
    host.send(stoppedBookId, { kind: "sessionEnded", reason }, false);
  }

  return {
    /**
     * The book now loaded, whether it is playing, and where it is. Only books
     * the server knows are reported; pass null for a device-only book.
     */
    update(next: { bookId: string | null; playing: boolean; positionSeconds: number }) {
      if (next.bookId !== bookId) {
        flushSkip();
        settlePendingStopNow();
        // Switching books while one plays ends that one's sitting.
        if (playing && bookId) host.send(bookId, { kind: "sessionEnded", reason: "unknown" }, false);
        bookId = next.bookId;
        playing = next.playing;
        positionSeconds = next.positionSeconds;
        stopReason = null;
        return;
      }
      if (Number.isFinite(next.positionSeconds)) positionSeconds = next.positionSeconds;
      if (playing && !next.playing && bookId) {
        const stoppedBookId = bookId;
        pendingStop = { bookId: stoppedBookId, timer: host.setTimer(() => settleStop(stoppedBookId), STOP_SETTLE_MS) };
      } else if (!playing && next.playing && pendingStop) {
        host.clearTimer(pendingStop.timer);
        pendingStop = null;
        stopReason = null;
      }
      playing = next.playing;
    },

    /** Says why playback is about to stop, just before stopping it. */
    explainStop(reason: StopReason) {
      stopReason = { reason, at: host.now() };
      if (reason === "sleepTimer") sleepStoppedAt = host.now();
    },

    /** A deliberate jump in the loaded book to `toSeconds`, from where it was. */
    skipTo(targetBookId: string, toSeconds: number, source: SkipSource) {
      if (targetBookId !== bookId || !Number.isFinite(toSeconds)) return;
      const fromSeconds = positionSeconds;
      if (pendingSkip && pendingSkip.bookId === targetBookId && Math.abs(fromSeconds - pendingSkip.toSeconds) <= 2 && toSeconds > pendingSkip.toSeconds) {
        host.clearTimer(pendingSkip.timer);
        pendingSkip.toSeconds = toSeconds;
        pendingSkip.timer = host.setTimer(flushSkip, SKIP_BURST_MS);
      } else {
        flushSkip();
        if (toSeconds <= fromSeconds) return;
        pendingSkip = { bookId: targetBookId, fromSeconds, toSeconds, source, timer: host.setTimer(flushSkip, SKIP_BURST_MS) };
      }
      positionSeconds = toSeconds;
    },

    /**
     * A countdown sleep timer was set. It counts as keeping going when one
     * was already running or had just stopped the book.
     */
    sleepTimerSet(minutes: number, wasRunning: boolean) {
      if (!bookId || !(minutes > 0)) return;
      const justStopped = sleepStoppedAt !== null && host.now() - sleepStoppedAt <= SLEEP_EXTEND_WINDOW_MS;
      sleepStoppedAt = null;
      if (wasRunning || justStopped) host.send(bookId, { kind: "sleepTimerExtended", minutes }, false);
    },

    /** The page is going away. A book still playing stops here. */
    pageClosing() {
      flushSkip();
      settlePendingStopNow();
      if (playing && bookId) host.send(bookId, { kind: "sessionEnded", reason: "closed" }, true);
    }
  };
}

export type ListeningEventReporter = ReturnType<typeof createListeningEventReporter>;
