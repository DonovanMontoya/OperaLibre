/**
 * App-level `If-None-Match` / `304 Not Modified` cache for JSON API responses.
 *
 * API fetches keep `cache: "no-store"` so WebKit never serves an unvalidated
 * stale GET while a background write is settling; pairing `cache: "no-store"`
 * with an explicit `If-None-Match` header lets the server validate and answer
 * with a zero-byte `304 Not Modified` whenever the representation is unchanged.
 */

export type EtagEntry<T = unknown> = {
  etag: string;
  value: T;
};

const DEFAULT_MAX_ENTRIES = 32;

export class EtagCache {
  private readonly entries = new Map<string, EtagEntry>();
  private readonly maxEntries: number;

  constructor(maxEntries = DEFAULT_MAX_ENTRIES) {
    this.maxEntries = Math.max(1, maxEntries);
  }

  private key(scope: string, path: string): string {
    return `${scope}\n${path}`;
  }

  get<T>(scope: string, path: string): EtagEntry<T> | undefined {
    const k = this.key(scope, path);
    const entry = this.entries.get(k);
    if (!entry) return undefined;
    // Refresh recency for LRU eviction.
    this.entries.delete(k);
    this.entries.set(k, entry);
    return entry as EtagEntry<T>;
  }

  set<T>(scope: string, path: string, etag: string, value: T): void {
    const trimmed = etag.trim();
    if (!trimmed) return;
    const k = this.key(scope, path);
    this.entries.delete(k);
    this.entries.set(k, { etag: trimmed, value });
    while (this.entries.size > this.maxEntries) {
      const oldest = this.entries.keys().next().value;
      if (oldest === undefined) break;
      this.entries.delete(oldest);
    }
  }

  /** Populate from a persisted snapshot only when memory has no fresher entry. */
  seed<T>(scope: string, path: string, etag: string, value: T): void {
    const trimmed = etag.trim();
    if (!trimmed) return;
    const k = this.key(scope, path);
    if (this.entries.has(k)) return;
    this.set(scope, path, trimmed, value);
  }

  delete(scope: string, path: string): void {
    this.entries.delete(this.key(scope, path));
  }

  clear(): void {
    this.entries.clear();
  }
}

// A parsed sync map can run to several megabytes, so only the last couple of
// books opened keep theirs; the small listing entries get the larger budget.
const SYNC_MAP_PATH = /^\/api\/books\/[^/]+\/sync(\?words=0)?$/;
export const SYNC_MAP_MAX_ENTRIES = 2;

// One small answer per book or job: a reader browsing many books, or a run of
// jobs, would otherwise push the listing and the Libation catalogue out of the
// shared cache, and the next look at those would download them whole.
const PER_ITEM_PATH = /^\/api\/(books\/[^/]+\/(clips|rating|chapter-notes)|jobs\/[^/?]+)$/;
export const PER_ITEM_MAX_ENTRIES = 64;

/** Routes each path to a cache sized for its bodies. */
export class ConditionalCaches {
  private readonly general = new EtagCache();
  private readonly syncMaps = new EtagCache(SYNC_MAP_MAX_ENTRIES);
  private readonly perItem = new EtagCache(PER_ITEM_MAX_ENTRIES);

  for(path: string): EtagCache {
    if (SYNC_MAP_PATH.test(path)) return this.syncMaps;
    return PER_ITEM_PATH.test(path) ? this.perItem : this.general;
  }

  clear(): void {
    this.general.clear();
    this.syncMaps.clear();
    this.perItem.clear();
  }
}
