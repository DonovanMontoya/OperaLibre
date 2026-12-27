export const SHELF_COVER_MAX_BYTES = 128 * 1024 * 1024;
// The byte budget is the working limit: it holds several thousand shelf thumbnails.
// This one only bounds the listing if the files are unusually small.
export const SHELF_COVER_MAX_FILES = 10_000;
// A shelf too large for the budget must not push out covers it has just shown
// to make room for the next ones, or none would be left on the way back.
const KEEP_USED_MS = 60 * 60 * 1000;

/** `mtime` is when the cover was last used, or written if that is not known. */
export type CachedShelfCover = { path: string; size: number; mtime: number };

/**
 * Evict the least recently used copies across servers before reserving room
 * for a new cover. Throws when only covers in current use could make room.
 */
export function shelfCoverEvictions(files: CachedShelfCover[], incomingBytes: number, now = Date.now()): string[] {
  if (!Number.isSafeInteger(incomingBytes) || incomingBytes < 1 || incomingBytes > SHELF_COVER_MAX_BYTES) {
    throw new Error("Invalid cover size");
  }
  let bytes = incomingBytes;
  for (const file of files) {
    if (!Number.isSafeInteger(file.size) || file.size < 0) throw new Error("Unknown cached cover size");
    bytes += file.size;
  }
  let count = files.length + 1;
  const fits = () => bytes <= SHELF_COVER_MAX_BYTES && count <= SHELF_COVER_MAX_FILES;
  if (fits()) return [];
  const evictions: string[] = [];
  // A time in the future is a changed clock, not a recent use.
  const idle = files.filter(({ mtime }) => mtime > now || now - mtime >= KEEP_USED_MS);
  for (const file of idle.sort((a, b) => a.mtime - b.mtime)) {
    if (fits()) break;
    evictions.push(file.path);
    bytes -= file.size;
    count--;
  }
  if (!fits()) throw new Error("The saved covers are all in use");
  return evictions;
}

/** Keep every distinct request, but fetch and mutate the cache one at a time. */
export function createShelfCoverQueue() {
  let tail = Promise.resolve();
  const pending = new Map<string, Promise<void>>();
  return (key: string, write: () => Promise<void>): Promise<void> => {
    const existing = pending.get(key);
    if (existing) return existing;
    const job = tail.then(write).finally(() => pending.delete(key));
    pending.set(key, job);
    tail = job.catch(() => undefined);
    return job;
  };
}
