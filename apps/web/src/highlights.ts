import { newClipId } from "./clips.ts";

/** A passage of an ebook a reader marked, with an optional note. */
export type Highlight = {
  id: string;
  bookId: string;
  /** The extra file it is in; null for the book's own ebook. */
  companionId: string | null;
  cfi: string;
  text: string;
  chapter: string | null;
  note: string | null;
  createdAt: string;
  updatedAt: string;
};

/** A change waiting to reach the server; `change` tells it from a later one. */
export type HighlightChange = { change: string; highlight: Highlight; deleted?: boolean };

/** The server's bounds, mirrored so it never refuses what the reader offers. */
const HIGHLIGHT_TEXT_MAX = 10_000;
const HIGHLIGHT_CHAPTER_MAX = 300;
export const HIGHLIGHT_NOTE_MAX = 5_000;

export function newHighlight(
  place: Pick<Highlight, "bookId" | "companionId" | "cfi" | "text" | "chapter">
): Highlight {
  const now = new Date().toISOString();
  return {
    ...place,
    id: newClipId(),
    text: Array.from(place.text).slice(0, HIGHLIGHT_TEXT_MAX).join(""),
    chapter: place.chapter?.slice(0, HIGHLIGHT_CHAPTER_MAX) ?? null,
    note: null,
    createdAt: now,
    updatedAt: now
  };
}

/**
 * The highlight as changed now. Never earlier than the version being changed,
 * so a slow clock cannot lose an edit to something the reader has already seen.
 */
export function changedNow(highlight: Highlight, now = Date.now()): Highlight {
  const previous = Date.parse(highlight.updatedAt);
  const at = Number.isNaN(previous) ? now : Math.max(now, previous + 1);
  return { ...highlight, updatedAt: new Date(at).toISOString() };
}

function highlightsKey(scope: string, bookId: string): string {
  return `operalibre.reader.${scope}.${bookId}.highlights`;
}

/** One queue for every book, so opening any ebook sends what another left waiting. */
function highlightQueueKey(scope: string): string {
  return `operalibre.reader.${scope}.pendingHighlights`;
}

function isHighlight(value: unknown): value is Highlight {
  if (!value || typeof value !== "object") return false;
  const { id, bookId, cfi, text } = value as Record<string, unknown>;
  return [id, bookId, cfi, text].every((field) => typeof field === "string");
}

function isChange(value: unknown): value is HighlightChange {
  if (!value || typeof value !== "object") return false;
  const { change, highlight } = value as Record<string, unknown>;
  return typeof change === "string" && isHighlight(highlight);
}

type HighlightStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

/**
 * A list kept in browser storage. Every change starts from what is stored, so
 * a second tab's changes survive; when storage refuses a write, the list
 * lives in memory until the reader closes.
 */
function storedList<T>(storage: HighlightStorage, key: string, accepts: (value: unknown) => value is T) {
  let memory: T[] | null = null;
  const read = (): T[] => {
    if (memory) return memory;
    try {
      const stored: unknown = JSON.parse(storage.getItem(key) ?? "[]");
      return Array.isArray(stored) ? stored.filter(accepts) : [];
    } catch {
      return [];
    }
  };
  return {
    read,
    /** False when the change could only be kept in memory. */
    write(next: T[]): boolean {
      try {
        if (next.length === 0) storage.removeItem(key);
        else storage.setItem(key, JSON.stringify(next));
        memory = null;
        return true;
      } catch {
        memory = next;
        return false;
      }
    }
  };
}

export function highlightStore(storage: HighlightStorage, scope: string, bookId: string) {
  return {
    /** What the server last held, or everything when there is no server. */
    saved: storedList(storage, highlightsKey(scope, bookId), isHighlight),
    queue: storedList(storage, highlightQueueKey(scope), isChange)
  };
}

/** Put a change in the queue, over any earlier one to the same highlight. */
export function queueChange(queue: readonly HighlightChange[], highlight: Highlight, deleted: boolean): HighlightChange[] {
  return [
    ...queue.filter((entry) => entry.highlight.id !== highlight.id),
    { change: newClipId(), highlight, ...(deleted ? { deleted } : {}) }
  ];
}

/** A list with one highlight changed or taken out. */
export function applyChange(list: readonly Highlight[], highlight: Highlight, deleted = false): Highlight[] {
  const others = list.filter((entry) => entry.id !== highlight.id);
  return deleted ? others : [...others, highlight];
}

/** One book's highlights as the reader left them: the saved ones under the waiting changes. */
export function currentHighlights(
  saved: readonly Highlight[],
  queue: readonly HighlightChange[],
  bookId: string
): Highlight[] {
  let list = saved.filter((highlight) => highlight.bookId === bookId);
  for (const { highlight, deleted } of queue) {
    if (highlight.bookId !== bookId) continue;
    list = applyChange(list, highlight, deleted);
  }
  return list;
}

/**
 * What became of one change: delivered; stopped by a server that is out of
 * reach; held because the server cannot take this one yet; or refused.
 */
export type HighlightDelivery =
  | { kind: "saved"; highlight: Highlight | null }
  | { kind: "waiting" | "held" }
  | { kind: "refused"; message: string };

/**
 * Send the queue oldest first, one at a time, and settle each change. A
 * change made while its highlight was on the way stays queued and goes next.
 */
export async function deliverHighlights(
  queue: { read(): HighlightChange[]; write(next: HighlightChange[]): unknown },
  send: (change: HighlightChange) => Promise<HighlightDelivery>,
  settled: (change: HighlightChange, delivery: HighlightDelivery) => void
): Promise<void> {
  const tried = new Set<string>();
  for (;;) {
    const next = queue.read().find((entry) => !tried.has(entry.change));
    if (!next) return;
    tried.add(next.change);
    const delivery = await send(next);
    if (delivery.kind === "waiting") return;
    if (delivery.kind === "held") continue;
    queue.write(queue.read().filter((entry) => entry.change !== next.change));
    settled(next, delivery);
  }
}
