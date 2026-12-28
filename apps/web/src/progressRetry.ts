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
  const held = new Set<string>();
  let inFlight: { save: WaitingProgressSave; done: Promise<void> } | null = null;
  let resend: ((save: WaitingProgressSave, ordered: boolean) => Promise<void>) | null = null;
  let serverOrders: () => Promise<boolean> = async () => false;
  // When the server's Retry-After has passed.
  let notBefore = 0;
  let timer: number | null = null;
  let failures = 0;
  let running = false;

  const disarm = () => {
    if (timer !== null) windowRef.clearTimeout(timer);
    timer = null;
  };
  const arm = () => {
    if (!resend || running || timer !== null || ![...waiting.keys()].some(bookId => !held.has(bookId))) return;
    timer = windowRef.setTimeout(() => void attempt(),
      Math.max(libraryReconnectDelayMs(failures) * (0.5 + random() / 2), notBefore - Date.now()));
  };
  const failed = (error: unknown) => {
    failures += 1;
    const seconds = error instanceof ApiError ? error.retryAfterSeconds ?? 0 : 0;
    notBefore = Math.max(notBefore, Date.now() + seconds * 1_000);
  };
  async function attempt() {
    disarm();
    if (!resend || running) return;
    running = true;
    try {
      // Asked each time: the server that comes back may be an older one.
      const ordered = await serverOrders();
      for (const [bookId, save] of [...waiting]) {
        if (!resend || held.has(bookId) || waiting.get(bookId) !== save) continue;
        const done = resend(save, ordered);
        inFlight = { save, done };
        await done;
        inFlight = null;
        const left = waiting.get(bookId);
        // It failed again, so the other books would only wait out a timeout.
        if (left && left !== save) break;
      }
    } catch (error) {
      failed(error);
    } finally {
      inFlight = null;
      running = false;
      arm();
    }
  }
  // Within a second, not at once: every open tab hears the same event.
  const wake = () => {
    failures = 0;
    disarm();
    arm();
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
      failed(error);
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
      const { bookId } = save.entry;
      return !held.has(bookId) && waiting.get(bookId) === save && waiting.delete(bookId);
    },
    /** Gives a finish or reset the last write, even if a retry has already started. */
    hold(bookId: string) {
      held.add(bookId);
      return {
        inFlight: inFlight?.save.entry.bookId === bookId && waiting.get(bookId) !== inFlight.save
          ? inFlight.done
          : undefined,
        settle(completed: boolean) {
          if (!held.delete(bookId)) return;
          if (completed) {
            waiting.delete(bookId);
            notFound.delete(bookId);
          }
          arm();
        }
      };
    },
    /** Runs while the player is mounted; a sign-out forgets everything still waiting. */
    start(send: (save: WaitingProgressSave, ordered: boolean) => Promise<void>, ordersProgress: () => Promise<boolean>) {
      resend = send;
      serverOrders = ordersProgress;
      windowRef.addEventListener("online", wake);
      documentRef.addEventListener("visibilitychange", visibilityChanged);
      return () => {
        resend = null;
        disarm();
        waiting.clear();
        notFound.clear();
        held.clear();
        failures = 0;
        notBefore = 0;
        windowRef.removeEventListener("online", wake);
        documentRef.removeEventListener("visibilitychange", visibilityChanged);
      };
    }
  };
}
