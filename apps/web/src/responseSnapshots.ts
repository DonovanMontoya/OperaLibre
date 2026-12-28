/**
 * Answers kept across launches so the first request of a launch can be
 * conditional. The conditional cache (etagCache.ts) lives in memory, so
 * without these a cold launch downloads the finish feed, the whole Audible
 * catalogue and the open book's sync map again even when none has changed.
 * Each record holds the server's ETag together with the body it describes,
 * scoped to one server and one account, and is dropped when the app signs out
 * of that server.
 */

/** The answers worth keeping: fetched on every launch, rarely changed, and large. */
const PERSISTED_RESPONSE_PATHS: ReadonlySet<string> = new Set([
  "/api/activity/finishes",
  "/api/libation/books"
]);

/** The map the reader opens with. Kept for the last few books, not for every one. */
const SYNC_MAP_PATH = /\/api\/books\/[^/]+\/sync\?words=0$/;
/** A map's place is picked by its path, so storage holds at most this many per account. */
export const SYNC_MAP_PLACES = 8;

function syncMapPlace(path: string): number {
  let hash = 0;
  for (let index = 0; index < path.length; index += 1) hash = (hash * 31 + path.charCodeAt(index)) >>> 0;
  return hash % SYNC_MAP_PLACES;
}

/** A larger answer is fetched whole next launch rather than filling storage. */
const MAX_PERSISTED_RESPONSE_CHARS = 4 * 1024 * 1024;

/** How long the first request of a launch waits for storage before asking plainly. */
const SNAPSHOT_READ_TIMEOUT_MS = 1_000;

export type ResponseSnapshot = { etag: string; value: unknown };

export type SnapshotBackend = {
  read(key: string): Promise<unknown>;
  write(key: string, record: unknown): Promise<void>;
  remove(key: string): Promise<void>;
  removePrefix(prefix: string): Promise<void>;
};

export type ResponseSnapshotStore = {
  /** The record for a path, frozen when the request starts; null keeps nothing. */
  keyFor(path: string): string | null;
  load(key: string): Promise<ResponseSnapshot | null>;
  save(key: string, snapshot: ResponseSnapshot): Promise<void>;
  remove(key: string): Promise<void>;
  /** Drops every answer kept for the current server, whichever account it was for. */
  forget(): Promise<void>;
};

/**
 * `serverScope` and `userId` are read when a request starts, so an answer
 * that lands after a server or account change is never filed under the new one.
 */
export function createResponseSnapshots(
  backend: SnapshotBackend,
  serverScope: () => string,
  userId: () => string | null
): ResponseSnapshotStore {
  const prefix = () => `${serverScope()}:response:`;
  // Books that share a place replace each other, so a map's record says whose it is.
  const syncMapPath = (key: string) => SYNC_MAP_PATH.exec(key)?.[0] ?? null;
  const recordKey = (key: string) => {
    const path = syncMapPath(key);
    return path ? `${key.slice(0, -path.length)}sync-map-${syncMapPlace(path)}` : key;
  };
  return {
    keyFor(path) {
      if (!PERSISTED_RESPONSE_PATHS.has(path) && !SYNC_MAP_PATH.test(path)) return null;
      const user = userId();
      return user ? `${prefix()}${user}:${path}` : null;
    },
    async load(key) {
      const stored = await backend.read(recordKey(key));
      if (!stored || typeof stored !== "object") return null;
      const { etag, value, path } = stored as Partial<ResponseSnapshot & { path: string }>;
      const mapPath = syncMapPath(key);
      if (mapPath && path !== mapPath) return null;
      return typeof etag === "string" && etag.trim() && value !== undefined ? { etag: etag.trim(), value } : null;
    },
    save: (key, snapshot) => {
      const path = syncMapPath(key);
      return backend.write(recordKey(key), path ? { ...snapshot, path } : snapshot);
    },
    remove: (key) => backend.remove(recordKey(key)),
    forget: () => backend.removePrefix(prefix())
  };
}

/**
 * The kept answer for a request: null when storage has none, undefined when
 * storage could not say in time.
 */
export async function loadSnapshot(
  store: ResponseSnapshotStore,
  key: string,
  timeoutMs = SNAPSHOT_READ_TIMEOUT_MS
): Promise<ResponseSnapshot | null | undefined> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      store.load(key).catch(() => undefined),
      new Promise<undefined>((resolve) => { timer = setTimeout(() => resolve(undefined), timeoutMs); })
    ]);
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Keeps a full answer for the next launch. An answer without an ETag cannot
 * be revalidated, and an oversized one is not worth the storage, so either
 * removes the kept copy instead. `keptEtag` is what storage holds as far as
 * this run knows: that copy's ETag, null for nothing, undefined if unknown.
 * Storage is touched only when that changes, so a server that sends no ETag
 * costs no writes. Resolves to what storage then holds, in the same terms.
 */
export async function keepSnapshot(
  store: ResponseSnapshotStore,
  key: string,
  etag: string | null,
  value: unknown,
  keptEtag: string | null | undefined,
  maxChars = MAX_PERSISTED_RESPONSE_CHARS
): Promise<string | null | undefined> {
  const trimmed = etag?.trim() || null;
  if (trimmed && trimmed === keptEtag) return keptEtag;
  let fits = false;
  if (trimmed) {
    try {
      fits = JSON.stringify(value).length <= maxChars;
    } catch {
      fits = false;
    }
  }
  try {
    if (trimmed && fits) {
      await store.save(key, { etag: trimmed, value });
      return trimmed;
    }
    if (keptEtag !== null) await store.remove(key);
    return null;
  } catch {
    // Storage is only a head start for the next launch; this answer is in hand.
    return undefined;
  }
}
