import { Capacitor } from "@capacitor/core";
import { Directory, type FileInfo, Filesystem } from "@capacitor/filesystem";
import { fromBase64, toBase64 } from "./base64.ts";
import { demoMediaUrl, isDemoMediaPath, isDemoMode } from "./demo.ts";
import { getServerStorageKey, getServerUrl } from "./api";
import {
  cancelBackgroundBookDownload,
  getActiveBackgroundDownloadJobIds,
  getBackgroundBookDownloadStatus,
  runBackgroundBookDownload,
  type BackgroundDownloadFile,
  type BackgroundDownloadStatus
} from "./backgroundDownloads";
import { fileExtension, storedMediaExtension } from "./mediaFiles";
import { safePathSegment } from "./storagePath";
import { MAX_COVER_BYTES, coverMediaKind, coverRevision } from "./bookCover.ts";
import { revalidatedCompanion } from "./companionCache";
import { downloadWebBook } from "./offlineDownload";
import { inspectOfflineReadiness, offlineCompanions } from "./offlineReadiness.ts";
import { readBoundedGiftResponse } from "./giftLocalAssets.ts";
import { createShelfCoverQueue, shelfCoverEvictions, type CachedShelfCover } from "./shelfCoverBudget.ts";
import { loadGiftLocalSyncMap } from "./giftLocalSync.ts";
import { createResponseSnapshots } from "./responseSnapshots.ts";
import type { AuthUser, Book, BookInfo, CompanionFile, Progress, SyncMap, Track } from "./types";

const DB_NAME = "operalibre-offline";
const DB_VERSION = 1;
const USER_KEY = "operalibre.offlineUser";
const LIBRARY_ETAG_KEY = "operalibre.libraryEtag";

// Native downloads live on disk (survives WebView storage eviction, no
// in-memory blobs); IndexedDB keeps only small JSON (library, progress) plus
// the media blobs used by the web fallback.
const MEDIA_ROOT = "offline-media";
const MEDIA_DIRECTORY = Directory.Data;

type StoredMedia = { key: string; blob: Blob };
type LibrarySnapshot = { cachedAt: number; books: Book[]; etag?: string | null };

let databasePromise: Promise<IDBDatabase> | null = null;

function openDatabase(): Promise<IDBDatabase> {
  if (databasePromise) return databasePromise;
  databasePromise = new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, DB_VERSION);
    request.onupgradeneeded = () => {
      const db = request.result;
      if (!db.objectStoreNames.contains("media")) db.createObjectStore("media", { keyPath: "key" });
      if (!db.objectStoreNames.contains("data")) db.createObjectStore("data");
    };
    request.onsuccess = () => {
      const db = request.result;
      db.onversionchange = () => {
        db.close();
        databasePromise = null;
      };
      resolve(db);
    };
    request.onerror = () => {
      databasePromise = null;
      reject(request.error);
    };
  });
  return databasePromise;
}

function readRecord<T>(store: IDBObjectStore, key: string): Promise<T | null> {
  return new Promise((resolve, reject) => {
    const request = store.get(key);
    request.onsuccess = () => resolve((request.result as T | undefined) ?? null);
    request.onerror = () => reject(request.error);
  });
}

async function read<T>(storeName: string, key: string): Promise<T | null> {
  const db = await openDatabase();
  return readRecord(db.transaction(storeName, "readonly").objectStore(storeName), key);
}

async function write(storeName: string, value: unknown, key?: string): Promise<void> {
  const db = await openDatabase();
  return new Promise((resolve, reject) => {
    const transaction = db.transaction(storeName, "readwrite");
    const store = transaction.objectStore(storeName);
    key === undefined ? store.put(value) : store.put(value, key);
    transaction.oncomplete = () => resolve();
    transaction.onerror = () => reject(transaction.error);
    // A failed commit, such as a full disk, aborts without an error event.
    transaction.onabort = () => reject(transaction.error ?? new Error("IndexedDB write aborted"));
  });
}

async function removeRecord(storeName: string, key: string): Promise<void> {
  const db = await openDatabase();
  return new Promise((resolve, reject) => {
    const transaction = db.transaction(storeName, "readwrite");
    transaction.objectStore(storeName).delete(key);
    transaction.oncomplete = () => resolve();
    transaction.onerror = () => reject(transaction.error);
  });
}

/** Deletes every record whose string key starts with `prefix`, in one transaction. */
async function removeRecordsWithPrefix(storeName: string, prefix: string): Promise<void> {
  const db = await openDatabase();
  return new Promise((resolve, reject) => {
    const transaction = db.transaction(storeName, "readwrite");
    const store = transaction.objectStore(storeName);
    // Keys are strings, so every key with this prefix sorts between the
    // prefix itself and the prefix followed by the highest code unit.
    const request = store.getAllKeys(IDBKeyRange.bound(prefix, prefix + String.fromCharCode(0xffff)));
    request.onsuccess = () => {
      for (const key of request.result) store.delete(key);
    };
    transaction.oncomplete = () => resolve();
    transaction.onerror = () => reject(transaction.error);
  });
}

async function readMedia(bookId: string, kind: string, scope = getServerStorageKey()) {
  const key = mediaKey(bookId, kind, scope);
  const scoped = await read<StoredMedia>("media", key);
  if (scoped) return scoped;
  const legacy = await read<StoredMedia>("media", `${bookId}:${kind}`);
  if (legacy) {
    await write("media", { ...legacy, key });
    await removeRecord("media", `${bookId}:${kind}`);
  }
  return legacy;
}

const scopedKey = (value: string) => `${getServerStorageKey()}:${value}`;
const libraryKey = (userId: string) => scopedKey(`library:${userId}`);
const progressKey = (userId: string, bookId: string) => scopedKey(`progress:${userId}:${bookId}`);
const mediaKey = (bookId: string, kind: string, scope = getServerStorageKey()) => `${scope}:${bookId}:${kind}`;

const bookDirectory = (bookId: string) =>
  `${MEDIA_ROOT}/${safePathSegment(getServerStorageKey())}/${safePathSegment(bookId)}`;
const nativeLibraryPath = (userId: string) =>
  `${MEDIA_ROOT}/${safePathSegment(getServerStorageKey())}/library-${safePathSegment(userId)}.json`;
const legacyBookDirectory = (bookId: string) => `${MEDIA_ROOT}/${safePathSegment(bookId)}`;

// WKWebView's capacitor:// file server picks the Content-Type from the file
// extension, so stored files must carry an extension the platform can type.
const trackFileName = (track: Track, extension: string) =>
  `track-${safePathSegment(track.id)}.${extension}`;
const trackFilePath = (book: Book, track: Track) =>
  `${bookDirectory(book.id)}/${trackFileName(track, storedMediaExtension(fileExtension(track.fileName, "mp3")))}`;
// Where a download made before the stored-extension rule landed still sits.
const legacyTrackFilePath = (book: Book, track: Track) =>
  `${bookDirectory(book.id)}/${trackFileName(track, fileExtension(track.fileName, "mp3"))}`;
const unscopedTrackFilePath = (book: Book, track: Track, extension: string) =>
  `${legacyBookDirectory(book.id)}/${trackFileName(track, extension)}`;
function coverExtension(book: BookInfo) {
  switch (book.coverArtContentType?.toLowerCase()) {
    case "image/png": return "png";
    case "image/webp": return "webp";
    case "image/gif": return "gif";
    default: return "jpg";
  }
}

const unversionedCoverFilePath = (book: BookInfo) => `${bookDirectory(book.id)}/cover.${coverExtension(book)}`;
const coverFilePath = (book: BookInfo) => {
  const revision = coverRevision(book);
  return revision ? `${bookDirectory(book.id)}/cover-${revision}.${coverExtension(book)}` : unversionedCoverFilePath(book);
};

// The ebook, its picture supplements, and any loose images, kept beside the
// audio so a downloaded book can be read as well as heard.
const companionFilePath = (book: Book, companion: CompanionFile) =>
  `${bookDirectory(book.id)}/companion-${safePathSegment(companion.id)}.${safePathSegment(companion.extension || "bin")}`;
const syncMapFilePath = (book: Book) => `${bookDirectory(book.id)}/sync.json`;
const syncMapEtagKey = (book: Book) => scopedKey(`syncEtag:${book.id}`);
const companionMediaKind = (companion: CompanionFile) => `companion:${companion.id}`;
const SYNC_MAP_KIND = "sync";

const backgroundDownloadJobId = (book: Pick<Book, "id">, retryMissing = false, scope = getServerStorageKey()) =>
  `${safePathSegment(scope)}-${safePathSegment(book.id)}${retryMissing ? "-missing" : ""}`;

export async function getActiveBookBackgroundDownloads(books: readonly Book[]) {
  const scope = getServerStorageKey();
  const jobIds = new Set(await getActiveBackgroundDownloadJobIds());
  if (!jobIds.size || scope !== getServerStorageKey()) return [];
  return books.flatMap((book) => {
    if (jobIds.has(backgroundDownloadJobId(book, false, scope))) return [{ book, retryMissing: false }];
    if (jobIds.has(backgroundDownloadJobId(book, true, scope))) return [{ book, retryMissing: true }];
    return [];
  });
}

export async function cancelBookOfflineDownload(book: Pick<Book, "id">, retryMissing = false) {
  if (Capacitor.isNativePlatform()) {
    await cancelBackgroundBookDownload(backgroundDownloadJobId(book, retryMissing));
  }
}

// One in-flight move per book, shared by concurrent callers. A failed move is
// forgotten so the next caller tries again instead of treating the book as
// already migrated and then finding no files at the new path.
const legacyBookMigrations = new Map<string, Promise<void>>();
function migrateLegacyBookDirectory(book: BookInfo) {
  const migrationKey = `${getServerStorageKey()}:${book.id}`;
  let migration = legacyBookMigrations.get(migrationKey);
  if (!migration) {
    migration = moveLegacyBookDirectory(book).catch((error) => {
      legacyBookMigrations.delete(migrationKey);
      throw error;
    });
    legacyBookMigrations.set(migrationKey, migration);
  }
  return migration;
}

async function moveLegacyBookDirectory(book: BookInfo) {
  const destination = bookDirectory(book.id);
  if (await fileExists(destination)) return;
  const legacy = legacyBookDirectory(book.id);
  if (!(await fileExists(legacy))) return;
  await ensureMediaDirectory(destination.slice(0, destination.lastIndexOf("/")));
  await Filesystem.rename({
    from: legacy,
    to: destination,
    directory: MEDIA_DIRECTORY,
    toDirectory: MEDIA_DIRECTORY
  });
  const oldCover = `${destination}/cover.jpg`;
  // A new server revision may use another format than this legacy download.
  const expectedCover = coverRevision(book) ? oldCover : unversionedCoverFilePath(book);
  if (expectedCover !== oldCover && await fileExists(oldCover) && !(await fileExists(expectedCover))) {
    await Filesystem.rename({
      from: oldCover,
      to: expectedCover,
      directory: MEDIA_DIRECTORY,
      toDirectory: MEDIA_DIRECTORY
    });
  }
}

/** Capacitor's native mkdir rejects existing directories, including recursive calls. */
async function ensureMediaDirectory(path: string) {
  const isDirectory = async () =>
    (await Filesystem.stat({ path, directory: MEDIA_DIRECTORY }).catch(() => null))?.type === "directory";
  if (await isDirectory()) return;
  try {
    await Filesystem.mkdir({ path, directory: MEDIA_DIRECTORY, recursive: true });
  } catch (error) {
    if (!(await isDirectory())) throw error;
  }
}

const isMissingFileError = (error: unknown) =>
  (error as { code?: string } | null)?.code === "OS-PLUG-FILE-0008";

async function nonemptyNativeFile(path: string) {
  try {
    const info = await Filesystem.stat({ path, directory: MEDIA_DIRECTORY });
    return info.type === "file" && info.size > 0;
  } catch {
    return false;
  }
}

async function fileExists(path: string) {
  try {
    await Filesystem.stat({ path, directory: MEDIA_DIRECTORY });
    return true;
  } catch {
    return false;
  }
}

/**
 * The on-disk path of a downloaded track, renaming a download that predates the
 * stored-extension rule so an existing copy is reused instead of silently
 * re-downloading. Callers must have run `migrateLegacyBookDirectory` first.
 */
async function resolveTrackFilePath(book: Book, track: Track) {
  const path = trackFilePath(book, track);
  const legacy = legacyTrackFilePath(book, track);
  if (await fileExists(path)) return path;
  if (legacy !== path && await fileExists(legacy)) {
    try {
      await Filesystem.rename({
        from: legacy,
        to: path,
        directory: MEDIA_DIRECTORY,
        toDirectory: MEDIA_DIRECTORY
      });
      return path;
    } catch {
      // Keep playing the file that is already there if it could not be renamed.
      return legacy;
    }
  }
  // A migration can legitimately find a partially populated scoped folder
  // left by a newer retry. In that case the old whole-book folder cannot be
  // renamed, but its complete tracks are still valid offline sources.
  const storedExtension = storedMediaExtension(fileExtension(track.fileName, "mp3"));
  const originalExtension = fileExtension(track.fileName, "mp3");
  for (const candidate of [
    unscopedTrackFilePath(book, track, storedExtension),
    unscopedTrackFilePath(book, track, originalExtension)
  ]) {
    if (await fileExists(candidate)) return candidate;
  }
  return path;
}

async function nativeFileUrl(path: string) {
  if (!(await fileExists(path))) return null;
  const { uri } = await Filesystem.getUri({ path, directory: MEDIA_DIRECTORY });
  return Capacitor.convertFileSrc(uri);
}

// Downloads from before the filesystem migration sit as large blobs in
// IndexedDB; clear them once so they stop wasting WebView storage.
let legacyMediaCleared = false;
async function clearLegacyMediaBlobs() {
  if (!Capacitor.isNativePlatform() || legacyMediaCleared) return;
  legacyMediaCleared = true;
  try {
    const db = await openDatabase();
    await new Promise<void>((resolve, reject) => {
      const transaction = db.transaction("media", "readwrite");
      transaction.objectStore("media").clear();
      transaction.oncomplete = () => resolve();
      transaction.onerror = () => reject(transaction.error);
    });
  } catch {
    // Best effort only.
  }
}

export function cacheOfflineUser(user: AuthUser) {
  localStorage.setItem(scopedKey(USER_KEY), JSON.stringify(user));
}

export function getOfflineUser(): AuthUser | null {
  try {
    const scoped = localStorage.getItem(scopedKey(USER_KEY));
    const legacy = scoped ?? localStorage.getItem(USER_KEY);
    const user = JSON.parse(legacy ?? "null") as AuthUser | null;
    if (!scoped && user) {
      cacheOfflineUser(user);
      localStorage.removeItem(USER_KEY);
    }
    return user;
  } catch {
    return null;
  }
}

function librarySnapshot(value: unknown): LibrarySnapshot | null {
  if (Array.isArray(value)) return { cachedAt: 0, books: value as Book[] };
  if (
    value && typeof value === "object"
    && Number.isFinite((value as LibrarySnapshot).cachedAt)
    && Array.isArray((value as LibrarySnapshot).books)
  ) {
    return value as LibrarySnapshot;
  }
  return null;
}

export function newestLibrarySnapshot(
  first: LibrarySnapshot | null,
  second: LibrarySnapshot | null
) {
  if (!first) return second;
  if (!second) return first;
  return second.cachedAt > first.cachedAt ? second : first;
}

async function writeNativeLibrary(userId: string, snapshot: LibrarySnapshot) {
  // Freeze the scope before yielding so changing servers cannot redirect an
  // in-flight write into the next server's native catalogue.
  const directory = `${MEDIA_ROOT}/${safePathSegment(getServerStorageKey())}`;
  const path = nativeLibraryPath(userId);
  await ensureMediaDirectory(directory);
  const bytes = new TextEncoder().encode(JSON.stringify(snapshot));
  await Filesystem.writeFile({
    path,
    directory: MEDIA_DIRECTORY,
    data: toBase64(bytes.buffer as ArrayBuffer)
  });
}

async function readNativeLibrary(path: string, known: LibrarySnapshot | null): Promise<LibrarySnapshot | null> {
  const file = { path, directory: MEDIA_DIRECTORY };
  if (known) {
    // cacheLibrary writes cachedAt first. A tie already goes to IndexedDB.
    // Avoid sending the entire duplicate catalogue through the native bridge.
    try {
      const { data } = await Filesystem.readFile({ ...file, offset: 0, length: 48 });
      const stamp = typeof data === "string" && /^\{"cachedAt":(\d+),/.exec(atob(data));
      if (stamp && Number(stamp[1]) <= known.cachedAt) return null;
    } catch {
      // Older plugins and unfamiliar snapshots still get the full read.
    }
  }
  try {
    const { data } = await Filesystem.readFile(file);
    if (typeof data !== "string") return null;
    return librarySnapshot(JSON.parse(new TextDecoder().decode(fromBase64(data))));
  } catch {
    return null;
  }
}

function libraryEtagKey(userId: string) {
  return scopedKey(`${LIBRARY_ETAG_KEY}:${userId}`);
}

export function hasCachedLibraryEtag(userId: string): boolean {
  try {
    return !!localStorage.getItem(libraryEtagKey(userId));
  } catch {
    return false;
  }
}

function recordCachedLibraryEtag(userId: string, etag: string | null | undefined) {
  try {
    if (etag) localStorage.setItem(libraryEtagKey(userId), etag);
    else localStorage.removeItem(libraryEtagKey(userId));
  } catch {
    // Storage can be unavailable in private browsing.
  }
}

export async function cacheLibrary(userId: string, books: Book[], etag?: string | null) {
  const snapshot: LibrarySnapshot = {
    cachedAt: Date.now(),
    books,
    ...(etag ? { etag } : {})
  };
  if (!Capacitor.isNativePlatform()) {
    await write("data", snapshot, libraryKey(userId));
    recordCachedLibraryEtag(userId, etag);
    return;
  }
  // WebView storage and native app data have different eviction/failure
  // modes. Keep the small catalogue in both so durable downloaded audio never
  // becomes unreachable solely because IndexedDB cannot open.
  const results = await Promise.allSettled([
    write("data", snapshot, libraryKey(userId)),
    writeNativeLibrary(userId, snapshot)
  ]);
  if (results.every((result) => result.status === "rejected")) {
    throw (results[0] as PromiseRejectedResult).reason;
  }
  recordCachedLibraryEtag(userId, etag);
}

export async function getCachedLibrarySnapshot(userId: string): Promise<{ books: Book[]; etag: string | null }> {
  let path: string | null = null;
  let indexedSnapshot: LibrarySnapshot | null = null;
  let legacySnapshot: LibrarySnapshot | null = null;
  try {
    if (Capacitor.isNativePlatform()) path = nativeLibraryPath(userId);
    indexedSnapshot = librarySnapshot(await read<unknown>("data", libraryKey(userId)));
    legacySnapshot = librarySnapshot(await read<unknown>("data", `library:${userId}`));
  } catch {
    // The native app-data copy below remains available when WebKit storage is unavailable.
  }
  const known = newestLibrarySnapshot(indexedSnapshot, legacySnapshot);
  const selected = path ? newestLibrarySnapshot(known, await readNativeLibrary(path, known)) : known;
  if (legacySnapshot && selected === legacySnapshot) {
    // The legacy record goes only once the current store holds its books;
    // otherwise the next load still has it to fall back on.
    try {
      await cacheLibrary(userId, legacySnapshot.books);
      await removeRecord("data", `library:${userId}`);
    } catch (error) {
      console.warn("Could not migrate the cached library", error);
    }
  }
  return {
    books: selected?.books ?? [],
    etag: typeof selected?.etag === "string" && selected.etag.trim() ? selected.etag.trim() : null
  };
}

export async function getCachedLibrary(userId: string) {
  return (await getCachedLibrarySnapshot(userId)).books;
}

/**
 * For a write that duplicates a copy kept elsewhere, such as progress that is
 * already in the localStorage checkpoint: a failure costs only this copy, so
 * it is logged rather than surfaced.
 */
export function warnCacheFailure(what: string) {
  return (error: unknown) => console.warn(`Could not ${what}`, error);
}

export async function cacheProgress(userId: string, progress: Progress) {
  await write("data", progress, progressKey(userId, progress.bookId));
}

// A shelf refresh checks every book for unsent positions. Share only the
// inventory for this refresh, never the values or a later replay's reads.
export type LibraryProgressReads = {
  scope: string;
  userId: string;
  keys?: Promise<Set<IDBValidKey> | null>;
  store?: IDBObjectStore;
};

async function progressKeys({ scope, userId }: LibraryProgressReads) {
  const db = await openDatabase();
  const store = db.transaction("data", "readonly").objectStore("data");
  const limit = 20_000;
  const lookup = (prefix: string) => new Promise<IDBValidKey[]>((resolve, reject) => {
    // The exclusive upper bound immediately follows ':' in string key order.
    const range = IDBKeyRange.bound(prefix + ":", prefix + ";", false, true);
    const request = store.getAllKeys(range, limit + 1);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  const [scoped, legacy] = await Promise.all([lookup(`${scope}:progress:${userId}`), lookup(`progress:${userId}`)]);
  return scoped.length > limit || legacy.length > limit ? null : new Set([...scoped, ...legacy]);
}

async function readLibraryProgress(batch: LibraryProgressReads, key: string) {
  const db = await openDatabase();
  // Only group reads already queued in this turn. A later replay must
  // never reuse a transaction that may have committed or preceded a save.
  if (!batch.store) {
    batch.store = db.transaction("data", "readonly").objectStore("data");
    queueMicrotask(() => { batch.store = undefined; });
  }
  // If the shared transaction aborts, give each record its own retry.
  return readRecord<Progress>(batch.store, key).catch(() => read<Progress>("data", key));
}

export async function getCachedProgress(userId: string, bookId: string, batch?: LibraryProgressReads) {
  const group = batch?.userId === userId ? batch : undefined;
  const legacyKey = `progress:${userId}:${bookId}`;
  const key = `${group?.scope ?? getServerStorageKey()}:${legacyKey}`;
  if (group) {
    const keys = await (group.keys ??= progressKeys(group).catch(() => null));
    if (keys && !keys.has(key) && !keys.has(legacyKey)) return null;
  }
  const scoped = await (group ? readLibraryProgress(group, key) : read<Progress>("data", key));
  if (scoped) return scoped;
  const legacy = await read<Progress>("data", legacyKey);
  if (legacy) {
    // Keep the scope from the read even if the active server has changed.
    try {
      await write("data", legacy, key);
      await removeRecord("data", legacyKey);
    } catch (error) {
      console.warn("Could not migrate cached progress", error);
    }
  }
  return legacy;
}

// Avoid reading every track blob just to discover that most books have no
// local files. Keep the normal per-book checks for possible hits, including
// partial downloads that still need to migrate their legacy tracks.
export async function downloadCandidates(books: Book[], scope: string): Promise<Book[]> {
  if (Capacitor.isNativePlatform()) return nativeDownloadCandidates(books, scope);
  if (books.length < 32) return books;
  const limit = 20_000;
  const db = await openDatabase();
  const keys = await new Promise<IDBValidKey[]>((resolve, reject) => {
    const request = db.transaction("media", "readonly").objectStore("media").getAllKeys(undefined, limit + 1);
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  // A truncated inventory cannot rule out any book.
  if (keys.length > limit) return books;
  const present = new Set(keys);
  return books.filter((book) => book.tracks.some((track) =>
    present.has(mediaKey(book.id, `track:${track.id}`, scope)) || present.has(`${book.id}:track:${track.id}`)
  ));
}

// A downloaded book sits in a folder named after it, under its server or, from
// older versions, directly under the media root. A book with neither folder
// has nothing downloaded; any other still needs the normal check. Null when
// the listings are in any doubt, since they may only rule a book out.
async function downloadFolderNames(scope: string): Promise<Set<string> | null> {
  // List the root first. Migration moves folders from there to the server's
  // folder, so a book moved in between still shows up in the second listing.
  const root = await queueFiles(MEDIA_ROOT);
  const scoped = await queueFiles(`${MEDIA_ROOT}/${safePathSegment(scope)}`);
  // Android reports a folder it could not read as empty. The server's folder
  // holds at least the saved library, so an empty listing proves nothing.
  if (!root.size || !scoped.size || scope !== getServerStorageKey()) return null;
  const names = [...root.keys(), ...scoped.keys()];
  // The app only writes names made by safePathSegment.
  if (!names.every((name) => /^[A-Za-z0-9._-]+$/.test(name))) return null;
  const present = new Set(names.map((name) => name.toLowerCase()));
  return present.has(safePathSegment(scope).toLowerCase()) ? present : null;
}

async function nativeDownloadCandidates(books: Book[], scope: string): Promise<Book[]> {
  if (!books.length) return books;
  // A transfer the OS is still running may create its folder after the listings.
  const downloading = new Set((await getActiveBookBackgroundDownloads(books)).map(({ book }) => book.id));
  const present = await downloadFolderNames(scope);
  if (!present) return books;
  // Every per-book check used to start this cleanup; now there may be none.
  void clearLegacyMediaBlobs();
  return books.filter((book) => downloading.has(book.id)
    // Imported and matched device copies name their own files.
    || book.tracks.some((track) => track.localFilePath) || present.has(safePathSegment(book.id).toLowerCase()));
}

export async function isBookDownloaded(book: Book) {
  if (!book.tracks.length) return false;
  if (Capacitor.isNativePlatform()) {
    if (book.tracks.every((track) => track.localFilePath)) {
      return (await Promise.all(book.tracks.map((track) => fileExists(track.localFilePath!)))).every(Boolean);
    }
    void clearLegacyMediaBlobs();
    await migrateLegacyBookDirectory(book).catch(() => undefined);
    const paths = await Promise.all(book.tracks.map((track) => resolveTrackFilePath(book, track)));
    const checks = await Promise.all(paths.map((path) => fileExists(path)));
    return checks.every(Boolean);
  }
  const records = await Promise.all(
    book.tracks.map((track) => readMedia(book.id, `track:${track.id}`))
  );
  return records.every(Boolean);
}

async function offlineFileExists(book: Book, kind: string) {
  if (kind === coverMediaKind(book)) {
    return Capacitor.isNativePlatform()
      ? !!(await nativeCoverPath(book, true))
      : !!(await webCoverRecord(book, true));
  }
  if (!Capacitor.isNativePlatform()) {
    return (await readMedia(book.id, kind))?.blob.size ? true : false;
  }
  let path: string;
  if (kind.startsWith("track:")) {
    const track = book.tracks.find((item) => `track:${item.id}` === kind)!;
    path = track.localFilePath ?? await resolveTrackFilePath(book, track);
  } else if (kind.startsWith("companion:")) {
    const companion = offlineCompanions(book).find((item) => `companion:${item.id}` === kind)!;
    path = companion.localFilePath ?? companionFilePath(book, companion);
  } else {
    path = kind === "sync" ? syncMapFilePath(book) : coverFilePath(book);
  }
  try {
    return (await Filesystem.stat({ path, directory: MEDIA_DIRECTORY })).size > 0;
  } catch {
    return false;
  }
}

/** Pass `audio` when the caller has just checked it, to skip a second pass over every track. */
export async function getBookOfflineReadiness(book: Book, audio?: boolean) {
  return inspectOfflineReadiness(book, audio ?? await isBookDownloaded(book),
    (kind) => offlineFileExists(book, kind), () => getOfflineSyncMap(book), coverMediaKind(book));
}

export async function downloadBookForOffline(
  book: Book,
  resolveUrl: (path: string) => string,
  onProgress: (
    completedTracks: number,
    totalTracks: number,
    currentTrackPercent?: number,
    state?: BackgroundDownloadStatus["state"]
  ) => void,
  signal?: AbortSignal,
  retryMissing = false
) {
  const total = book.tracks.length;
  signal?.throwIfAborted();
  // The download may replace the map on disk, which the recorded ETag no
  // longer describes.
  recordOfflineSyncMapEtag(book, null);
  const readiness = retryMissing ? await getBookOfflineReadiness(book) : null;
  if (retryMissing && !readiness?.audio) throw new Error("Download the audio before retrying missing files.");
  if (Capacitor.isNativePlatform()) {
    void clearLegacyMediaBlobs();
    await migrateLegacyBookDirectory(book);
    let files: BackgroundDownloadFile[] = await Promise.all((retryMissing ? [] : book.tracks).map(async (track) => ({
      url: resolveUrl(track.downloadUrl ?? track.streamUrl),
      path: (await Filesystem.getUri({ path: trackFilePath(book, track), directory: MEDIA_DIRECTORY })).uri,
      label: track.title,
      required: true
    })));
    if (book.coverArtUrl && (!readiness || readiness.missingFiles.includes(coverMediaKind(book)))) {
      files.push({
        url: resolveUrl(book.coverArtUrl),
        path: (await Filesystem.getUri({ path: coverFilePath(book), directory: MEDIA_DIRECTORY })).uri,
        label: "cover art",
        required: false
      });
    }
    // The ebook and pictures belong to the book, so they come down with it:
    // a book taken on a flight can be read as well as heard. They are not
    // required, so a missing companion cannot fail the audio download.
    for (const companion of offlineCompanions(book)) {
      if (readiness && !readiness.missingFiles.includes(companionMediaKind(companion))) continue;
      files.push({
        url: resolveUrl(companion.url),
        path: (await Filesystem.getUri({ path: companionFilePath(book, companion), directory: MEDIA_DIRECTORY })).uri,
        label: companion.fileName,
        required: false
      });
    }
    if (book.syncFile && (!readiness || readiness.missingFiles.includes("sync"))) {
      files.push({
        url: resolveUrl(book.syncFile.url),
        path: (await Filesystem.getUri({ path: syncMapFilePath(book), directory: MEDIA_DIRECTORY })).uri,
        label: "read-along sync",
        required: false
      });
    }
    // Stable IDs let a relaunched app reattach to work the OS is already
    // running instead of scheduling a duplicate copy of the same book.
    const jobId = backgroundDownloadJobId(book, retryMissing);
    const status = retryMissing ? await getBackgroundBookDownloadStatus(jobId).catch(() => null) : null;
    const resumeExisting = status?.state === "queued" || status?.state === "running";
    if (retryMissing) {
      // Re-enqueue the original list to restart Android's worker and reattach
      // iOS tasks. Recomputing it after some files finish would replace the
      // live job's counters and cancellation list.
      const path = `${bookDirectory(book.id)}/retry-missing.json`;
      if (resumeExisting) {
        const result = await Filesystem.readFile({ path, directory: MEDIA_DIRECTORY });
        if (typeof result.data !== "string") throw new Error("Could not reopen the missing-file retry.");
        files = JSON.parse(new TextDecoder().decode(Uint8Array.from(atob(result.data), (value) => value.charCodeAt(0))));
      } else if (files.length) {
        await ensureMediaDirectory(bookDirectory(book.id));
        await Filesystem.writeFile({ path, directory: MEDIA_DIRECTORY,
          data: toBase64(new TextEncoder().encode(JSON.stringify(files)).buffer as ArrayBuffer) });
        // iOS counts existing destinations as completed. Empty optional files
        // and unreadable sync JSON must be replaced rather than precounted.
        for (const file of files) {
          signal?.throwIfAborted();
          await Filesystem.deleteFile({ path: file.path }).catch(() => undefined);
        }
      }
    }
    if (!files.length && !resumeExisting) return;
    signal?.throwIfAborted();
    await runBackgroundBookDownload(jobId, book.title, getServerUrl(), files, (fraction, state) => {
      const trackProgress = fraction * total;
      const completed = Math.min(total, Math.floor(trackProgress));
      onProgress(completed, total, completed < total ? (trackProgress - completed) * 100 : undefined, state);
    }, signal);
    downloadFolders = null;
    return;
  }

  const prefix = mediaKey(book.id, "");
  await downloadWebBook(
    retryMissing ? { ...book, tracks: [] } : book,
    resolveUrl,
    (kind, blob) => write("media", { key: prefix + kind, blob }),
    (kind) => removeRecord("media", prefix + kind),
    onProgress,
    signal,
    (kind) => readiness ? Promise.resolve(!readiness.missingFiles.includes(kind)) : offlineFileExists(book, kind)
  );
}

export async function removeBookDownload(book: Book) {
  recordOfflineSyncMapEtag(book, null);
  if (Capacitor.isNativePlatform()) {
    // A persisted retry may not have reattached to the UI yet. Stop it before
    // removing the directory so it cannot recreate files after removal.
    await Promise.all([
      cancelBookOfflineDownload(book), cancelBookOfflineDownload(book, true)
    ].map((cancellation) => cancellation.catch(() => undefined)));
    await migrateLegacyBookDirectory(book).catch(() => undefined);
    await Promise.all([
      Filesystem.rmdir({ path: bookDirectory(book.id), directory: MEDIA_DIRECTORY, recursive: true }),
      Filesystem.rmdir({ path: legacyBookDirectory(book.id), directory: MEDIA_DIRECTORY, recursive: true })
    ].map((removal) => removal.catch(() => undefined)));
    return;
  }
  // Delete by key prefix rather than from the current track list: a track
  // the server has since renamed or dropped would otherwise leave its blob
  // behind forever.
  await Promise.all([
    removeRecordsWithPrefix("media", mediaKey(book.id, "")),
    removeRecordsWithPrefix("media", `${book.id}:`)
  ]);
}

// Directory entries already carry the same native URI as getUri. Read once
// per queue build so a fresh download or a removal is visible on the next one.
async function queueFiles(path: string) {
  try {
    const { files } = await Filesystem.readdir({ path, directory: MEDIA_DIRECTORY });
    return new Map(files.map((file) => [file.name, file]));
  } catch (error) {
    // Only the plugin's explicit "does not exist" proves absence.
    if (isMissingFileError(error)) return new Map<string, FileInfo>();
    throw error;
  }
}

export async function offlineQueueLookup(book: Book, tracks: readonly Track[]) {
  const lookup = (track: Track) => getOfflineTrackUrl(book, track);
  if (!Capacitor.isNativePlatform() || isDemoMode() || tracks.length < 3) return lookup;

  const scope = getServerStorageKey();
  try {
    // Imported and matched device copies carry explicit paths. Use the
    // directory only for exact hits, preserving the normal per-file fallback.
    const firstPath = tracks[0].localFilePath;
    if (firstPath && tracks.every((track) => track.localFilePath)) {
      const directory = firstPath.slice(0, firstPath.lastIndexOf("/"));
      if (!directory || !firstPath.includes("/")) return lookup;
      const files = await queueFiles(directory);
      return async (track: Track) => {
        const path = track.localFilePath;
        const file = path?.startsWith(directory + "/") && files.get(path.slice(directory.length + 1));
        return file && file.type === "file" && file.uri ? Capacitor.convertFileSrc(file.uri) : lookup(track);
      };
    }

    await migrateLegacyBookDirectory(book);
    if (scope !== getServerStorageKey()) return lookup;
    const [current, legacy] = await Promise.all([
      queueFiles(bookDirectory(book.id)), queueFiles(legacyBookDirectory(book.id))
    ]);
    if (scope !== getServerStorageKey()) return lookup;
    const names = new Set([...current.keys(), ...legacy.keys()].map((name) => name.toLowerCase()));
    return async (track: Track) => {
      if (track.localFilePath) return lookup(track);
      const extension = fileExtension(track.fileName, "mp3");
      const name = trackFileName(track, storedMediaExtension(extension));
      const file = current.get(name);
      if (file?.type === "file" && file.uri) return Capacitor.convertFileSrc(file.uri);
      // Legacy, renamed and case-insensitive hits still go through migration.
      if (names.has(name.toLowerCase()) || names.has(trackFileName(track, extension).toLowerCase())) {
        return lookup(track);
      }
      return null;
    };
  } catch {
    return lookup;
  }
}

/**
 * Native URLs point at files on disk (served by WKWebView with byte-range
 * support, so seeking works); web URLs are blob object URLs the caller must
 * revoke. `releaseOfflineMediaUrl` handles both.
 */
export async function getOfflineTrackUrl(book: Book, track: Track): Promise<string | null> {
  if (isDemoMode() && isDemoMediaPath(track.streamUrl)) return demoMediaUrl(track.streamUrl);
  if (Capacitor.isNativePlatform()) {
    if (track.localFilePath) return nativeFileUrl(track.localFilePath);
    await migrateLegacyBookDirectory(book).catch(() => undefined);
    return nativeFileUrl(await resolveTrackFilePath(book, track));
  }
  const record = await readMedia(book.id, `track:${track.id}`);
  return record ? URL.createObjectURL(record.blob) : null;
}

async function nativeCoverPath(book: BookInfo, allowLegacy: boolean): Promise<string | null> {
  const directory = bookDirectory(book.id);
  const currentPath = coverFilePath(book);
  await migrateLegacyBookDirectory(book);
  if (book.localCoverPath && !coverRevision(book) && await nonemptyNativeFile(book.localCoverPath)) return book.localCoverPath;
  if (await nonemptyNativeFile(currentPath)) return currentPath;
  if (!allowLegacy) return null;
  const files = await Filesystem.readdir({ path: directory, directory: MEDIA_DIRECTORY }).catch(() => null);
  const covers = (files?.files ?? [])
    .filter((file) => /^cover(?:-[A-Za-z0-9_-]{1,128})?\.(jpg|png|webp|gif)$/.test(file.name))
    .sort((a, b) => (b.mtime ?? 0) - (a.mtime ?? 0));
  for (const file of covers) {
    const path = `${directory}/${file.name}`;
    if (await nonemptyNativeFile(path)) return path;
  }
  if (book.localCoverPath && await nonemptyNativeFile(book.localCoverPath)) return book.localCoverPath;
  // A failed directory listing must not hide a readable older download.
  for (const extension of ["jpg", "png", "webp", "gif"]) {
    const path = `${directory}/cover.${extension}`;
    if (await nonemptyNativeFile(path)) return path;
  }
  return null;
}

async function webCoverRecord(book: BookInfo, allowLegacy: boolean) {
  const scope = getServerStorageKey();
  const current = await readMedia(book.id, coverMediaKind(book), scope);
  if (current?.blob.size) return current;
  if (allowLegacy && coverRevision(book)) {
    const legacy = await readMedia(book.id, "cover", scope);
    if (legacy?.blob.size) return legacy;
  }
  return null;
}

// A shelf draws many covers at once, mostly for books that are not downloaded.
// They share one look at the download folders, taken again after a few seconds
// because a transfer can add a folder at any time.
const DOWNLOAD_FOLDERS_FRESH_MS = 5_000;
let downloadFolders: { scope: string; listedAt: number; names: Promise<Set<string> | null> } | null = null;
async function mayHaveDownloadedCover(book: BookInfo) {
  if (book.localCoverPath) return true;
  const scope = getServerStorageKey();
  const now = performance.now();
  if (downloadFolders?.scope !== scope || now - downloadFolders.listedAt > DOWNLOAD_FOLDERS_FRESH_MS) {
    downloadFolders = { scope, listedAt: now, names: downloadFolderNames(scope).catch(() => null) };
  }
  const names = await downloadFolders.names;
  return !names || names.has(safePathSegment(book.id).toLowerCase());
}

export type ShelfCoverVariant = "display" | "thumb";

// Shelf covers for books that are not downloaded. The web view's HTTP cache
// keys a cover by server address and session token and iOS empties it at
// will, so the shelf keeps its own copy, named by the cover's revision.
const COVER_CACHE_ROOT = "cover-cache";
const coverCacheDirectory = () => `${COVER_CACHE_ROOT}/${safePathSegment(getServerStorageKey())}`;
function shelfCoverPath(book: BookInfo, variant: ShelfCoverVariant = "display") {
  const revision = coverRevision(book);
  if (!revision) return null;
  const stem = `${coverCacheDirectory()}/${safePathSegment(book.id)}-${safePathSegment(revision)}`;
  return variant === "thumb" ? `${stem}-thumb.jpg` : `${stem}.${coverExtension(book)}`;
}

const queueShelfCover = createShelfCoverQueue();

// Every saved cover on every server, listed by the first save and kept in step
// by the saves after it, which run one at a time. Null until a listing can be
// relied on, and again after any write or delete that failed.
let shelfCovers: Map<string, CachedShelfCover> | null = null;
// When this launch last showed each cover; before that its file time counts.
const shelfCoverUses = new Map<string, number>();
// Covers the disk has said it does not have. Only a save can add one.
const absentShelfCovers = new Set<string>();
let shelfCoverWrites = 0;

async function listShelfCovers() {
  const covers = new Map<string, CachedShelfCover>();
  const scopes = await Filesystem.readdir({ path: COVER_CACHE_ROOT, directory: MEDIA_DIRECTORY });
  // Android reports a folder it could not read as empty. Use such a listing
  // for this save, but do not keep it.
  let reliable = scopes.files.length > 0;
  for (const scope of scopes.files) {
    const scopePath = `${COVER_CACHE_ROOT}/${scope.name}`;
    if (scope.type !== "directory") {
      reliable &&= scope.type === "file";
      continue;
    }
    const entries = await Filesystem.readdir({ path: scopePath, directory: MEDIA_DIRECTORY });
    reliable &&= entries.files.length > 0;
    for (const file of entries.files) {
      if (file.type !== "file") {
        reliable &&= file.type === "directory";
        continue;
      }
      reliable &&= Number.isSafeInteger(file.size);
      const path = `${scopePath}/${file.name}`;
      covers.set(path, { path, size: file.size, mtime: file.mtime ?? 0 });
    }
  }
  return { covers, reliable };
}

async function shelfCoverUrl(path: string) {
  if (absentShelfCovers.has(path)) return null;
  const writes = shelfCoverWrites;
  let info: FileInfo;
  try {
    info = await Filesystem.stat({ path, directory: MEDIA_DIRECTORY });
  } catch (error) {
    // Only an explicit "does not exist" is remembered, and not when a save
    // finished while the disk was answering.
    if (isMissingFileError(error) && writes === shelfCoverWrites) absentShelfCovers.add(path);
    return null;
  }
  shelfCoverUses.set(path, Date.now());
  const uri = info.uri ?? (await Filesystem.getUri({ path, directory: MEDIA_DIRECTORY })).uri;
  return Capacitor.convertFileSrc(uri);
}

/** Keeps a cover the shelf just showed, so it appears at once next time. */
export async function cacheShelfCover(book: BookInfo, url: string, variant: ShelfCoverVariant = "display") {
  if (!Capacitor.isNativePlatform() || isDemoMode()) return;
  const path = shelfCoverPath(book, variant);
  const revision = coverRevision(book);
  if (!path || !revision) return;
  return queueShelfCover(path, async () => {
    try {
      if (!absentShelfCovers.has(path) && await nonemptyNativeFile(path)) return;
      const signal = AbortSignal.timeout(15_000);
      const response = await fetch(url, { signal });
      const type = response.headers.get("content-type") ?? "";
      if (!response.ok || !type.startsWith("image/")) return;
      const data = await readBoundedGiftResponse(response, MAX_COVER_BYTES, signal);
      if (!data.byteLength) return;
      // Capture the original server's directory even if the user switches servers
      // while fetching. The budget covers every server, including orphaned covers.
      const directory = path.slice(0, path.lastIndexOf("/"));
      await ensureMediaDirectory(directory);
      const { covers, reliable } = shelfCovers ? { covers: shelfCovers, reliable: true } : await listShelfCovers();
      if (reliable) shelfCovers = covers;
      // A replaced cover leaves its earlier revision behind; keep only the newest
      // revision's variants (display and thumb may coexist for the same revision).
      const prefix = `${directory}/${safePathSegment(book.id)}-`;
      const currentRevisionStem = `${prefix}${safePathSegment(revision)}`;
      const isReplaced = (saved: string) => saved.startsWith(prefix) && saved !== path
        && !saved.startsWith(`${currentRevisionStem}.`) && !saved.startsWith(`${currentRevisionStem}-`);
      const evictions = shelfCoverEvictions([...covers.values()].map((cover) => ({
        ...cover,
        // Replaced covers are the first to go.
        mtime: isReplaced(cover.path) ? 0 : Math.max(cover.mtime, shelfCoverUses.get(cover.path) ?? 0)
      })), data.byteLength);
      const remove = async (oldPath: string) => {
        await Filesystem.deleteFile({ path: oldPath, directory: MEDIA_DIRECTORY });
        covers.delete(oldPath);
        shelfCoverUses.delete(oldPath);
      };
      try {
        // If eviction fails, leave the cache alone rather than exceed its budget.
        for (const oldPath of evictions) await remove(oldPath);
        await Filesystem.writeFile({ path, directory: MEDIA_DIRECTORY, data: toBase64(data.buffer as ArrayBuffer) });
        covers.set(path, { path, size: data.byteLength, mtime: Date.now() });
        const saved = reliable ? [...covers.keys()]
          : (await Filesystem.readdir({ path: directory, directory: MEDIA_DIRECTORY }).catch(() => null))
            ?.files.map((file) => `${directory}/${file.name}`) ?? [];
        const removals = await Promise.allSettled(saved.filter(isReplaced).map(remove));
        if (removals.some(({ status }) => status === "rejected")) shelfCovers = null;
      } catch {
        // The disk may not match what was asked for; the next save lists it again.
        shelfCovers = null;
      } finally {
        shelfCoverWrites += 1;
        absentShelfCovers.delete(path);
      }
    } catch {
      // A cover that cannot be kept is fetched again next time.
    }
  });
}

export async function getOfflineCoverUrl(
  book: BookInfo,
  allowLegacy = navigator.onLine === false,
  variant: ShelfCoverVariant = "display"
): Promise<string | null> {
  // Restoring a book that has no embedded art must not resurrect a cached override.
  if (!book.coverArtUrl && book.hasCoverOverride !== undefined && book.source !== "device") return null;
  if (Capacitor.isNativePlatform()) {
    // Most shelf books are not downloaded. Check their saved artwork before
    // migrating/probing audio directories or enumerating older cover files.
    const candidates = variant === "thumb"
      ? [shelfCoverPath(book, "thumb"), shelfCoverPath(book, "display")]
      : [shelfCoverPath(book, "display")];
    for (const shelfPath of candidates) {
      const shelfUrl = shelfPath ? await shelfCoverUrl(shelfPath) : null;
      if (shelfUrl) return shelfUrl;
    }
    const path = await mayHaveDownloadedCover(book) ? await nativeCoverPath(book, allowLegacy) : null;
    if (path) return nativeFileUrl(path);
    // A book only ever seen on the shelf has just the thumbnail. Offline, a
    // soft cover beats a placeholder; online the larger image is fetched instead.
    if (variant === "display" && allowLegacy) {
      const thumbPath = shelfCoverPath(book, "thumb");
      if (thumbPath) return shelfCoverUrl(thumbPath);
    }
    return null;
  }
  const record = await webCoverRecord(book, allowLegacy);
  return record ? URL.createObjectURL(record.blob) : null;
}

/** A local preview URL; callers release web blob URLs when no longer used. */
export async function getOfflineCompanionUrl(book: Book, companion: CompanionFile): Promise<string | null> {
  if (Capacitor.isNativePlatform()) {
    if (companion.localFilePath) return nativeFileUrl(companion.localFilePath);
    await migrateLegacyBookDirectory(book);
    return nativeFileUrl(companionFilePath(book, companion));
  }
  const record = await readMedia(book.id, companionMediaKind(companion));
  return record ? URL.createObjectURL(record.blob) : null;
}

/** Previously opened web companions remain available during a network outage. */
export async function getCachedEpubBytes(
  book: Book, companion: CompanionFile, signal?: AbortSignal
): Promise<ArrayBuffer | null> {
  signal?.throwIfAborted();
  const local = await getOfflineCompanionUrl(book, companion);
  if (!local) {
    signal?.throwIfAborted();
    return null;
  }
  try {
    signal?.throwIfAborted();
    const response = await fetch(local, { signal });
    const data = response.ok ? await response.arrayBuffer() : null;
    signal?.throwIfAborted();
    return data;
  } finally {
    if (local.startsWith("blob:")) URL.revokeObjectURL(local);
  }
}

/** A complete local download remains usable offline; online EPUBs can open by chapter. */
export async function loadEpubSource(
  book: Book, companion: CompanionFile, url: string, signal: AbortSignal
): Promise<ArrayBuffer | string> {
  signal.throwIfAborted();
  const native = Capacitor.isNativePlatform();
  if (native) await migrateLegacyBookDirectory(book);
  const preferLocal = native || await isBookDownloaded(book).catch(() => false);
  const local = preferLocal ? await getOfflineCompanionUrl(book, companion).catch(() => null) : null;
  if (local) {
    try {
      signal.throwIfAborted();
      const response = await fetch(local, { signal });
      if (response.ok) return await response.arrayBuffer();
    } catch {
      signal.throwIfAborted();
    } finally {
      if (local.startsWith("blob:")) URL.revokeObjectURL(local);
    }
  }
  signal.throwIfAborted();
  return url;
}

/** Native reads prefer disk, independent of the asynchronous download badge scan.
 * Web reads still revalidate; native copies persist until the download is removed.
 */
export async function loadCompanionBytes(
  book: Book,
  companion: CompanionFile,
  url: string,
  signal?: AbortSignal
): Promise<ArrayBuffer> {
  if (Capacitor.isNativePlatform()) {
    if (companion.localFilePath) {
      const local = await nativeFileUrl(companion.localFilePath);
      if (!local) throw new Error("The EPUB is missing from this device.");
      const response = await fetch(local, { signal });
      if (!response.ok) throw new Error("The EPUB could not be read from this device.");
      return response.arrayBuffer();
    }
    await migrateLegacyBookDirectory(book);
    const path = companionFilePath(book, companion);
    return revalidatedCompanion(url, async () => {
      const cached = await nativeFileUrl(path);
      if (!cached) return null;
      const response = await fetch(cached, { signal });
      return response.ok ? response.arrayBuffer() : null;
    }, async (data) => {
      await ensureMediaDirectory(bookDirectory(book.id)).catch(() => undefined);
      await Filesystem.writeFile({ path, directory: MEDIA_DIRECTORY, data: toBase64(data) });
    }, signal, true);
  }
  return revalidatedCompanion(url, async () => {
    const record = await readMedia(book.id, companionMediaKind(companion));
    return record ? record.blob.arrayBuffer() : null;
  }, (data) => write("media", {
    key: mediaKey(book.id, companionMediaKind(companion)),
    blob: new Blob([data], { type: companion.contentType })
  }), signal);
}

/** The sync map stored with a downloaded book, for reading with no server. */
export async function getOfflineSyncMap(book: Book, signal?: AbortSignal): Promise<SyncMap | null> {
  try {
    if (signal?.aborted) return null;
    if (book.source === "device") return await loadGiftLocalSyncMap(book, undefined, signal);
    if (Capacitor.isNativePlatform()) {
      const path = syncMapFilePath(book);
      await migrateLegacyBookDirectory(book);
      const url = await nativeFileUrl(path);
      return url ? ((await (await fetch(url, { signal })).json()) as SyncMap) : null;
    }
    const record = await readMedia(book.id, SYNC_MAP_KIND);
    if (signal?.aborted) return null;
    return record ? ((JSON.parse(await record.blob.text())) as SyncMap) : null;
  } catch {
    return null;
  }
}

/**
 * The server's ETag for the map stored with a downloaded book, recorded when
 * the map was last written from a response that carried one. It lets the
 * first reader open of a launch ask the server whether the map changed rather
 * than downloading it whole again.
 */
export function getOfflineSyncMapEtag(book: Book): string | null {
  if (book.source === "device") return null;
  try {
    return localStorage.getItem(syncMapEtagKey(book))?.trim() || null;
  } catch {
    return null;
  }
}

function recordOfflineSyncMapEtag(book: Book, etag: string | null | undefined, key = syncMapEtagKey(book)) {
  try {
    if (etag?.trim()) localStorage.setItem(key, etag.trim());
    else localStorage.removeItem(key);
  } catch {
    // Storage can be unavailable in private browsing; the map is then fetched whole.
  }
}

/**
 * Re-persists a freshly fetched map over the copy a downloaded book carries.
 * That copy is otherwise written once, at download time, so a book downloaded
 * before its narration had been aligned would never gain a usable map offline
 * until it was downloaded again. Best effort: a cache that cannot be refreshed
 * must not fail the reader, which already has the map in hand.
 */
export async function saveOfflineSyncMap(book: Book, map: SyncMap, signal?: AbortSignal, etag?: string | null): Promise<void> {
  if (book.source === "device") return;
  // Freeze the destination before yielding: changing servers must never move
  // an in-flight write into the new server's cache.
  const scope = getServerStorageKey();
  const directory = bookDirectory(book.id);
  const path = syncMapFilePath(book);
  const key = mediaKey(book.id, SYNC_MAP_KIND);
  const etagKey = syncMapEtagKey(book);
  const isCurrent = () => !signal?.aborted && getServerStorageKey() === scope;
  try {
    if (!isCurrent() || !(await isBookDownloaded(book)) || !isCurrent()) return;
    const json = JSON.stringify(map);
    // The recorded ETag must never describe a map other than the one on
    // disk, so it is dropped before the write and recorded only after it.
    recordOfflineSyncMapEtag(book, null, etagKey);
    if (Capacitor.isNativePlatform()) {
      await ensureMediaDirectory(directory);
      if (!isCurrent()) return;
      await Filesystem.writeFile({
        path,
        directory: MEDIA_DIRECTORY,
        data: toBase64(new TextEncoder().encode(json).buffer as ArrayBuffer)
      });
    } else {
      await write("media", {
        key,
        blob: new Blob([json], { type: "application/json" })
      });
    }
    recordOfflineSyncMapEtag(book, etag, etagKey);
  } catch {
    // Left as it was; the next open tries again.
  }
}

export function releaseOfflineMediaUrl(url: string | null) {
  if (url?.startsWith("blob:")) URL.revokeObjectURL(url);
}

/**
 * Forget the offline fallback account. Signing out clears the token, but
 * checkAuth's offline branch would otherwise resurrect the last user from
 * this record the next time the server is unreachable.
 */
/**
 * Answers kept for the next launch's conditional requests, beside the cached
 * library in IndexedDB. The account is the one this server last signed in,
 * which is the account the app is showing.
 */
export const responseSnapshotStore = createResponseSnapshots({
  read: (key) => read<unknown>("data", key),
  write: (key, snapshot) => write("data", snapshot, key),
  remove: (key) => removeRecord("data", key),
  removePrefix: (prefix) => removeRecordsWithPrefix("data", prefix)
}, getServerStorageKey, () => getOfflineUser()?.id ?? null);

export function forgetOfflineUser(): void {
  try {
    localStorage.removeItem(scopedKey(USER_KEY));
    localStorage.removeItem(USER_KEY);
  } catch {
    // Storage can be unavailable in private browsing; nothing to forget then.
  }
}
