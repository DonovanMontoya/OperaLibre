import { ApiError } from "./apiError.ts";
import { libraryReconnectDelayMs } from "./startup.ts";
import type { QueuedProgressSave } from "./playbackTypes";

/** A save the server never answered, and the server and account it was for. */
export type WaitingProgressSave = { entry: QueuedProgressSave; scope: string };
export type ProgressRetry = ReturnType<typeof createProgressRetry>;

/**
 * While a restarted server scans its library it calls every book unknown, so
 * a 404 is asked again. A book that was really removed gets this many tries.
 */
const NOT_FOUND_LIMIT = 40;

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
 * is the usual way to stop. The jitter keeps clients that lost the same server
 * from all asking at once.
 */
export function createProgressRetry(
  windowRef: Pick<Window, "addEventListener" | "removeEventListener" | "setTimeout" | "clearTimeout"> = window,
  documentRef: Pick<Document, "visibilityState" | "addEventListener" | "removeEventListener"> = document,
  random: () => number = Math.random
) {
  const waiting = new Map<string, WaitingProgressSave>();
  const notFound = new Map<string, number>();
  let resend: ((save: WaitingProgressSave) => Promise<void>) | null = null;
  let timer: number | null = null;
  let failures = 0;
  let running = false;

  const disarm = () => {
    if (timer !== null) windowRef.clearTimeout(timer);
    timer = null;
  };
  const arm = () => {
    if (!resend || running || timer !== null || waiting.size === 0) return;
    timer = windowRef.setTimeout(() => void attempt(), libraryReconnectDelayMs(failures) * (0.5 + random() / 2));
  };
  async function attempt() {
    disarm();
    if (!resend || running) return;
    running = true;
    try {
      for (const [bookId, save] of [...waiting]) {
        if (waiting.get(bookId) !== save) continue;
        await resend?.(save);
        const left = waiting.get(bookId);
        // It failed again, so the other books would only wait out a timeout.
        if (left && left !== save) break;
      }
    } finally {
      running = false;
      arm();
    }
  }
  const wake = () => {
    failures = 0;
    if (waiting.size > 0) void attempt();
  };
  const visibilityChanged = () => { if (documentRef.visibilityState === "visible") wake(); };

  return {
    /** Keep a save that got no answer, unless the server refused it for good. */
    keep(entry: QueuedProgressSave, scope: string, error: unknown) {
      if (!resend) return;
      const status = error instanceof ApiError ? error.status : 0;
      const misses = status === 404 ? (notFound.get(entry.bookId) ?? 0) + 1 : 0;
      notFound.set(entry.bookId, misses);
      waiting.delete(entry.bookId);
      if (isFinalAnswer(status) || misses > NOT_FOUND_LIMIT) return;
      // Last in line, so a book the server keeps failing on cannot block the rest.
      waiting.set(entry.bookId, { entry, scope });
      failures += 1;
      arm();
    },
    /** The server answered a save, so whatever still waits can go out soon. */
    answered(bookId: string) {
      notFound.delete(bookId);
      failures = 0;
      disarm();
      arm();
    },
    /** Whether this book has a place the server has not answered yet. */
    isWaiting: (bookId: string) => waiting.has(bookId),
    /** Take a save out to send or drop it. False once something else has. */
    release(save: WaitingProgressSave) {
      return waiting.get(save.entry.bookId) === save && waiting.delete(save.entry.bookId);
    },
    /** Finishing or resetting a book replaces its place; the result puts it back if that fails. */
    hold(bookId: string) {
      const save = waiting.get(bookId);
      waiting.delete(bookId);
      return () => {
        if (!save || !resend || waiting.has(bookId)) return;
        waiting.set(bookId, save);
        arm();
      };
    },
    /** Runs while the player is mounted; a sign-out forgets everything still waiting. */
    start(send: (save: WaitingProgressSave) => Promise<void>) {
      resend = send;
      windowRef.addEventListener("online", wake);
      documentRef.addEventListener("visibilitychange", visibilityChanged);
      return () => {
        resend = null;
        disarm();
        waiting.clear();
        notFound.clear();
        failures = 0;
        windowRef.removeEventListener("online", wake);
        documentRef.removeEventListener("visibilitychange", visibilityChanged);
      };
    }
  };
}
