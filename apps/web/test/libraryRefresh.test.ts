import assert from "node:assert/strict";
import test from "node:test";
import * as reliability from "../src/reliability.ts";
import * as startup from "../src/startup.ts";
import { loadHook } from "./hookHarness.ts";

const book = (id: string) => ({ id, source: "server", tracks: [{ id: `${id}-track` }], progress: null });
const settle = async () => { for (let index = 0; index < 8; index += 1) await new Promise(resolve => setImmediate(resolve)); };

/** The real refresh and library hooks over a server whose answers arrive when the test says. */
function fixture({ isAdmin = false } = {}) {
  const ref = <T>(current: T) => ({ current });
  const noop = () => {};
  Object.assign(globalThis, { window: {
    localStorage: { getItem: () => null, setItem: noop }, setTimeout: () => 1, clearTimeout: noop
  } });
  Object.defineProperty(globalThis, "navigator", { value: { onLine: true }, configurable: true });
  Object.defineProperty(globalThis, "document", { value: { hidden: false }, configurable: true });
  const server = { books: [book("old")] };
  const shown = { books: [book("old")], error: null as string | null, loading: false };
  const saved: unknown[] = [];
  /** A listing holds what the server had when it was asked. */
  const listings: Array<{ arrive: () => Promise<void> }> = [];
  const getBooks = () => {
    const books = server.books;
    return new Promise<unknown[]>(resolve => listings.push({ arrive: async () => { resolve(books); await settle(); } }));
  };
  /** A rescan holds what the server has once the scan is over. */
  const rescans: Array<{ finish: () => Promise<void>; fail: () => Promise<void> }> = [];
  const rescanLibrary = () => new Promise<unknown[]>((resolve, reject) => rescans.push({
    finish: async () => { resolve(server.books); await settle(); },
    fail: async () => { reject(new Error("scan failed")); await settle(); }
  }));
  const api = { getBooks, rescanLibrary, refreshLibroAccount: noop, getLibationBooks: async () => [],
    getServerStorageKey: () => "server", isNetworkError: () => false, isServerBusyError: () => false,
    isServerNotReadyError: () => false, saveProgress: async () => null };
  const localLibrary = { backfillDeviceLibraryMetadata: noop, getDeviceBooks: () => [], getDeviceProgress: () => null,
    mergeDeviceAndServerBooks: (books: unknown) => books, migrateDeviceLibraryFileExtensions: noop };
  const appStorage = { readStoredBookId: () => null, withoutCachedBookGains: (books: unknown) => books };
  const react = { useCallback: (fn: unknown) => fn, useEffect: noop, useRef: ref };
  const setBooks = (books: unknown) => { shown.books = books as typeof shown.books; };
  const setError = (error: unknown) => { shown.error = error as string | null; };
  const setIsLoading = (loading: unknown) => { shown.loading = loading as boolean; };
  const currentUser = { id: "reader", isAdmin };
  const shared = { audioRef: ref(null), currentUser, isOperaLibre: true, localMode: false, native: false,
    nativePlaybackPlayingRef: ref(false), reconcileServerBookGains: noop, setBooks, setError, setIsLoading,
    setIsOffline: noop, setNativeTab: noop, setPlaybackBookId: noop, setSelectedBookId: noop };
  const { loadBooks } = loadHook("useLibrary", {
    react, "./localLibrary": localLibrary, "./reliability": reliability, "./appStorage": appStorage, "./startup": startup, "./api": api,
    "./offline": { cacheLibrary: async (_user: string, books: unknown) => { saved.push(books); },
      getCachedLibrary: async () => [], getCachedProgress: async () => null },
    "./progressSeekIntent": { acknowledgeProgressSeekIntent: noop, progressSeekStorage: () => null,
      progressSeekOptions: () => ({}), readProgressSeekIntent: () => null }
  })({ ...shared, initialLibraryHydrated: ref(true), libraryProgressReplaysRef: ref(new Map()),
    libraryRequestGenerationRef: ref(0), libraryRetryTimerRef: ref(null), loadBooksRef: ref(async () => undefined),
    nativeAudioRef: ref(false), onServerReachable: noop, resumeReconciliationBookIdRef: ref(null), setLibationBooks: noop,
    setLibationBooksLoaded: noop, setStartupViewReady: noop, startupNavigationResolved: ref(true),
    startupNavigationOverridden: ref(false), startupViewReadyRef: ref(true), storeCanonicalServerProgress: noop });
  const { refreshLibrary } = loadHook("useLibraryRefresh", {
    react, "./api": api, "./localLibrary": localLibrary, "./reliability": reliability,
    "./purchaseRefresh": { refreshPurchaseSources: noop }, "./libroDevice": { refreshLibroDevice: noop }
  })({ ...shared, canBrowseLibation: false, flushProgressSaveQueue: async () => {}, libationBooksLoaded: false, librarySource: "local",
    libroAccounts: null, libroOnDevice: false, loadBooks, loadLibationBooks: async () => {}, nativeAudio: false, pausePlayback: noop,
    persistProgress: async () => {}, playbackBookIdRef: ref(null), refreshAudiblePurchases: async () => {},
    setCurrentTrackId: noop, setLibroRefreshKey: noop, setPosition: noop });
  return { server, shown, saved, listings, rescans, loadBooks, refreshLibrary, ids: () => shown.books.map(({ id }) => id) };
}

test("a refresh answered after a later refresh does not bring its older list back", async () => {
  const f = fixture();
  void f.refreshLibrary();
  f.server.books = [book("new")];
  void f.refreshLibrary();
  await settle();
  await f.listings[1].arrive();
  assert.deepEqual(f.ids(), ["new"]);
  await f.listings[0].arrive();
  assert.deepEqual(f.ids(), ["new"], "the deleted book stays gone and the added one stays");
  assert.equal(f.shown.loading, false);
});

test("a load answered after a later refresh does not bring its older list back", async () => {
  const f = fixture();
  void f.loadBooks();
  f.server.books = [book("new")];
  void f.refreshLibrary();
  await settle();
  await f.listings[1].arrive();
  await f.listings[0].arrive();
  assert.deepEqual(f.ids(), ["new"]);
});

test("a refresh answered after a later load does not bring its older list back", async () => {
  const f = fixture();
  void f.refreshLibrary();
  f.server.books = [book("new")];
  void f.loadBooks();
  await settle();
  await f.listings[1].arrive();
  await f.listings[0].arrive();
  assert.deepEqual(f.ids(), ["new"]);
});

test("a rescan shows what it found, though loads started after it and one is answered late", async () => {
  const f = fixture({ isAdmin: true });
  const refreshed = f.refreshLibrary();
  void f.loadBooks();
  await settle();
  f.server.books = [book("old"), book("found")];
  await f.rescans[0].finish();
  for (const listing of f.listings.slice(1)) await listing.arrive();
  assert.deepEqual(f.ids(), ["old", "found"]);
  await f.listings[0].arrive();
  assert.deepEqual(f.ids(), ["old", "found"]);
  assert.equal(f.shown.loading, false);
  assert.equal(await refreshed, true);
});

test("a rescan that fails keeps the shelf and says so", async () => {
  const f = fixture({ isAdmin: true });
  const refreshed = f.refreshLibrary();
  await settle();
  await f.rescans[0].fail();
  assert.deepEqual(f.ids(), ["old"]);
  assert.equal(await refreshed, false);
  assert.equal(f.shown.error, "Library rescan failed.");
  assert.equal(f.shown.loading, false);
});

test("the shelf saved for an offline start is the refreshed one", async () => {
  const f = fixture();
  void f.refreshLibrary();
  await settle();
  await f.listings[0].arrive();
  assert.deepEqual(f.saved, [f.server.books]);
});
