import type { SyncMap } from "./types";

type SyncMapCache = { maps: Record<string, SyncMap | null>; revision: number };
type Action =
  | { type: "loaded"; bookId: string; map: SyncMap | null }
  | { type: "invalidate"; bookId: string }
  | { type: "forget"; bookId: string }
  | { type: "reset" };

/** Invalidation and the reader's reload signal must change together. */
export function syncMapCacheReducer(state: SyncMapCache, action: Action): SyncMapCache {
  switch (action.type) {
    case "loaded":
      return { ...state, maps: { ...state.maps, [action.bookId]: action.map } };
    case "invalidate": {
      const { [action.bookId]: _removed, ...maps } = state.maps;
      return { maps, revision: state.revision + 1 };
    }
    case "forget": {
      const { [action.bookId]: _removed, ...maps } = state.maps;
      return { ...state, maps };
    }
    case "reset":
      return { maps: {}, revision: state.revision + 1 };
  }
}

/**
 * Whether the map stored with a downloaded book is the one the server just
 * confirmed, so writing it back would only rewrite the same bytes. Without an
 * ETag on both sides there is nothing to compare, and the copy is rewritten.
 */
export function offlineSyncMapIsCurrent(storedEtag: string | null, liveEtag: string | null): boolean {
  return !!storedEtag && storedEtag === liveEtag;
}
