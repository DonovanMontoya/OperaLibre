import { ApiError } from "./apiError.ts";
import type { QueuedProgressSave } from "./playbackTypes";

/** A save the server never answered, and the server and account it was for. */
export type WaitingProgressSave = { entry: QueuedProgressSave; scope: string };
export type ProgressRetry = ReturnType<typeof createProgressRetry>;

const LONGEST_WAIT_MS = 30_000;
/** A starting server has not listed the book yet; an older one has no resend route until it is updated. */
const LONGEST_NOT_FOUND_WAIT_MS = 300_000;
/** The most of a Retry-After that is honoured. */
const LONGEST_SERVER_WAIT_MS = 300_000;

/** An answer that asking again would not change. A 401 also signs the app out. */
function isFinalAnswer(status: number) {
  return status >= 400 && status < 500 && ![404, 408, 425, 429].includes(status);
}

/**
 * Sends a listening place again after the server failed to answer it. Without
 * this a pause made offline waits for the listener's next save, and another
 * device resumes from the older place meanwhile.
 *
 * One request is out at a time, in hidden tabs too: pausing and switching away
 * is the usual way to stop. The jitter keeps tabs and clients that lost the
 * same server from all asking at once.
 */
export function createProgressRetry(
  windowRef: Pick<Window, "addEventListener" | "removeEventListener" | "setTimeout" | "clearTimeout"> = window,
  documentRef: Pick<Document, "visibilityState" | "addEventListener" | "removeEventListener"> = document,
  random: () => number = Math.random
) {
  const waiting = new Map<string, WaitingProgressSave>();
  let resend: ((save: WaitingProgressSave) => Promise<boolean>) | null = null;
  let timer: number | null = null;
  let failures = 0;
  let longestWait = LONGEST_WAIT_MS;
  /** The Retry-After the running timer waits out, and the clock when it was asked. */
  let serverWait = 0;
  let askedAt = 0;
  let running = false;

  const disarm = () => {
    if (timer !== null) windowRef.clearTimeout(timer);
    timer = null;
  };
  const arm = () => {
    if (!resend || running || timer !== null || waiting.size === 0) return;
    const wait = Math.min(longestWait, 1_000 * 2 ** Math.max(0, failures - 1));
    timer = windowRef.setTimeout(() => void attempt(), serverWait + wait * (0.5 + random() / 2));
  };
  async function attempt() {
    timer = null;
    serverWait = 0;
    running = true;
    try {
      for (const [bookId, save] of [...waiting]) {
        const send = resend;
        if (!send || waiting.get(bookId) !== save) continue;
        waiting.delete(bookId);
        const later = await send(save);
        // It failed again, so the other books would only wait out a timeout.
        if (waiting.has(bookId)) break;
        if (later && resend === send) waiting.set(bookId, save);
      }
    } finally {
      running = false;
      arm();
    }
  }
  const wake = () => {
    // The timer stops while a phone sleeps, so a wait the clock says is over
    // ends here. The clock never makes one longer.
    if (serverWait > 0 && Date.now() - askedAt < serverWait) return;
    serverWait = 0;
    failures = 0;
    disarm();
    arm();
  };
  const visibilityChanged = () => { if (documentRef.visibilityState === "visible") wake(); };

  return {
    /** Keep a save that got no answer, unless the server refused it for good. */
    keep(entry: QueuedProgressSave, scope: string, error: unknown) {
      const status = error instanceof ApiError ? error.status : 0;
      if (!resend || isFinalAnswer(status)) return;
      const longest = status === 404 ? LONGEST_NOT_FOUND_WAIT_MS : LONGEST_WAIT_MS;
      // Listening on fails every few seconds, which must not speed the retry up.
      const starts = !entry.resend && serverWait === 0 && (longest !== longestWait || (waiting.size === 0 && !running));
      if (entry.resend) failures += 1;
      else if (starts) failures = 1;
      longestWait = longest;
      const asked = error instanceof ApiError ? Math.min(LONGEST_SERVER_WAIT_MS, (error.retryAfterSeconds ?? 0) * 1_000) : 0;
      if (asked > 0) {
        serverWait = asked;
        askedAt = Date.now();
      }
      // Last in line, so a book the server keeps failing on cannot block the rest.
      waiting.delete(entry.bookId);
      waiting.set(entry.bookId, { entry, scope });
      if (starts || asked > 0) disarm();
      arm();
    },
    /** The server answered a save, so it no longer needs the time it asked for. */
    answered() {
      if (serverWait === 0) return;
      serverWait = 0;
      disarm();
      arm();
    },
    /** `send` says whether to ask again later. Stopping, as at sign-out, forgets everything still waiting. */
    start(send: (save: WaitingProgressSave) => Promise<boolean>) {
      resend = send;
      windowRef.addEventListener("online", wake);
      documentRef.addEventListener("visibilitychange", visibilityChanged);
      return () => {
        resend = null;
        disarm();
        waiting.clear();
        serverWait = 0;
        windowRef.removeEventListener("online", wake);
        documentRef.removeEventListener("visibilitychange", visibilityChanged);
      };
    }
  };
}
