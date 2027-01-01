import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { deleteHighlight, isNetworkError, listHighlights, saveHighlight } from "./api";
import { ApiError, bookUnavailable, isMissingRoute, saveWasRejected } from "./apiError";
import { compareCfi } from "./epub/cfi.ts";
import { errorMessage } from "./formatting";
import {
  applyChange,
  changedNow,
  currentHighlights,
  deliverHighlights,
  type Highlight,
  type HighlightChange,
  type HighlightDelivery,
  highlightStore,
  queueChange
} from "./highlights";

/** A server that comes back without the device going offline is found this soon. */
const RETRY_MS = 30_000;
const STORAGE_FULL = "This device is out of storage, so the change may be lost when you close the book.";

function failedDelivery(failure: unknown): HighlightDelivery {
  if (saveWasRejected(failure)) return { kind: "refused", message: errorMessage(failure, "The highlight could not be saved.") };
  // A server too old to keep highlights would answer the same for every one.
  return { kind: bookUnavailable(failure) && !isMissingRoute(failure) ? "held" : "waiting" };
}

/**
 * The highlights of one ebook, or of all a book's files. They are kept on the
 * device first, so marking a passage never waits for the network; with
 * `synced` they also go to the server and come back from it.
 */
export function useHighlights({
  scope,
  bookId,
  companionId,
  synced,
  paused = false
}: {
  scope: string;
  bookId: string;
  /** Null for the book's own ebook; left out for every file of the book. */
  companionId?: string | null;
  synced: boolean;
  /** The reader is open over this list and keeps the same highlights; read them again once it closes. */
  paused?: boolean;
}) {
  const store = useMemo(() => highlightStore(window.localStorage, scope, bookId), [scope, bookId]);
  const [view, setView] = useState(() => ({ saved: store.saved.read(), queue: store.queue.read() }));
  const [error, setError] = useState<string | null>(null);
  /** The server is too old to keep highlights, so there is nothing to wait for. */
  const [unsupported, setUnsupported] = useState(false);
  /** Whether the list is what the server holds, as far as is known. */
  const [answer, setAnswer] = useState<"waiting" | "current" | "unreachable">(synced ? "waiting" : "current");
  const refresh = useCallback(() => setView({ saved: store.saved.read(), queue: store.queue.read() }), [store]);
  const flushRef = useRef(() => {});

  useEffect(() => {
    refresh();
    if (!synced || paused) return;
    const controller = new AbortController();
    const { signal } = controller;
    let running = false;
    let again = false;
    let deliveries = 0;

    const send = async ({ highlight, deleted }: HighlightChange): Promise<HighlightDelivery> => {
      try {
        if (deleted) {
          await deleteHighlight(highlight, signal);
          return { kind: "saved", highlight: null };
        }
        return { kind: "saved", highlight: await saveHighlight(highlight, signal) };
      } catch (failure) {
        if (signal.aborted) return { kind: "waiting" };
        // Another device removed it after this change was made.
        if (failure instanceof ApiError && failure.status === 410) return { kind: "saved", highlight: null };
        if (isMissingRoute(failure)) setUnsupported(true);
        return failedDelivery(failure);
      }
    };
    const settled = ({ highlight }: HighlightChange, delivery: HighlightDelivery) => {
      deliveries += 1;
      if (delivery.kind === "refused") setError(delivery.message);
      if (delivery.kind === "saved") {
        const { saved } = highlight.bookId === bookId ? store : highlightStore(window.localStorage, scope, highlight.bookId);
        saved.write(applyChange(saved.read(), delivery.highlight ?? highlight, !delivery.highlight));
      }
      refresh();
    };
    const flush = async () => {
      if (running) {
        again = true;
        return;
      }
      running = true;
      try {
        do {
          again = false;
          await deliverHighlights(store.queue, send, settled);
        } while (again && !signal.aborted);
      } finally {
        running = false;
      }
    };
    const load = async () => {
      try {
        // A list asked for before a delivery landed would drop what it saved.
        for (let attempt = 0; attempt < 3; attempt += 1) {
          await flush();
          const before = deliveries;
          const list = await listHighlights(bookId, signal);
          if (signal.aborted) return;
          setUnsupported(!list);
          setAnswer("current");
          if (!list) return;
          if (deliveries !== before) continue;
          store.saved.write(list);
          refresh();
          return;
        }
      } catch (failure) {
        // Offline, or the book is not listed yet: what the device has stands.
        if (signal.aborted) return;
        setAnswer("unreachable");
        if (!isNetworkError(failure) && !isMissingRoute(failure)) console.warn("Highlights could not be loaded", failure);
      }
    };
    flushRef.current = () => void flush();
    const online = () => void load();
    online();
    window.addEventListener("online", online);
    return () => {
      controller.abort();
      flushRef.current = () => {};
      window.removeEventListener("online", online);
    };
  }, [bookId, paused, refresh, scope, store, synced]);

  const unsent = synced && !unsupported && view.queue.length > 0;
  useEffect(() => {
    if (!unsent) return;
    const timer = window.setInterval(() => flushRef.current(), RETRY_MS);
    return () => window.clearInterval(timer);
  }, [unsent]);

  const change = useCallback((edited: Highlight, deleted: boolean) => {
    const highlight = changedNow(edited);
    const kept = synced
      ? store.queue.write(queueChange(store.queue.read(), highlight, deleted))
      : store.saved.write(applyChange(store.saved.read(), highlight, deleted));
    setError(kept ? null : STORAGE_FULL);
    refresh();
    flushRef.current();
    return highlight;
  }, [refresh, store, synced]);

  const highlights = useMemo(
    () => currentHighlights(view.saved, synced ? view.queue : [], bookId)
      .filter((highlight) => companionId === undefined || (highlight.companionId ?? null) === companionId)
      .sort((left, right) => (left.companionId ?? "").localeCompare(right.companionId ?? "") || compareCfi(left.cfi, right.cfi)),
    [bookId, companionId, synced, view]
  );
  const waiting = useMemo(() => new Set(unsent ? view.queue.map((entry) => entry.highlight.id) : []), [unsent, view.queue]);

  return {
    highlights,
    /** Ids saved on this device that the server does not have yet. */
    waiting,
    answer,
    error,
    dismissError: useCallback(() => setError(null), []),
    save: useCallback((highlight: Highlight) => change(highlight, false), [change]),
    /** Returns what was removed, which saving brings back. */
    remove: useCallback((highlight: Highlight) => change(highlight, true), [change])
  };
}
