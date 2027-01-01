import assert from "node:assert/strict";
import test from "node:test";
import * as reliability from "../src/reliability.ts";
import * as startup from "../src/startup.ts";
import { enrichBooksFromLibation } from "../src/bookMetadata.ts";
import { loadHook } from "./hookHarness.ts";
import type { Book, LibationBook } from "../src/types.ts";

const BLURB = "A ship mind and a drone go looking for trouble.";

function fixture(libationFetches: Array<() => Promise<LibationBook[]>>) {
  const ref = <T>(current: T) => ({ current });
  const noop = () => {};
  Object.assign(globalThis, {
    window: {
      localStorage: { getItem: () => null, setItem: noop },
      setTimeout: () => 0,
      clearTimeout: noop
    }
  });
  Object.defineProperty(globalThis, "navigator", { value: { onLine: true }, configurable: true });
  const serverBook = () => ({
    id: "book", source: "server", title: "Consider Phlebas", author: null, asin: "B00TEST",
    description: null, metadata: {}, chapters: [], tracks: [{ id: "track", title: "Part 1" }], progress: null
  });
  // MainApp owns the Libation list in state; this stands in for that state.
  const libationState = ref<LibationBook[]>([]);
  const shelves: Book[][] = [];
  let fetches = 0;
  const library = loadHook("useLibrary", {
    react: { useCallback: (fn: unknown) => fn, useRef: ref, useEffect: noop },
    "./localLibrary": { backfillDeviceLibraryMetadata: noop, getDeviceBooks: () => [], getDeviceProgress: () => null,
      mergeDeviceAndServerBooks: (books: unknown) => books, migrateDeviceLibraryFileExtensions: noop },
    "./reliability": reliability,
    "./appStorage": { readStoredBookId: () => null, withoutCachedBookGains: (books: unknown) => books },
    "./startup": startup,
    "./api": { getBooks: async () => [serverBook()],
      getLibationBooks: () => libationFetches[Math.min(fetches++, libationFetches.length - 1)](),
      getServerStorageKey: () => "server", isNetworkError: () => false, isServerBusyError: () => false,
      isServerNotReadyError: () => false, saveProgress: async () => null },
    "./offline": { cacheLibrary: async () => {}, getCachedLibrary: async () => [], getCachedProgress: async () => null },
    "./progressSeekIntent": { acknowledgeProgressSeekIntent: noop, progressSeekStorage: () => null,
      progressSeekOptions: () => ({}), readProgressSeekIntent: () => null }
  })({
    audioRef: ref(null), currentUser: { id: "reader" },
    enrichWithLibation: (books: Book[]) => enrichBooksFromLibation(books, libationState.current),
    initialLibraryHydrated: ref(true), isOperaLibre: true,
    libraryProgressReplaysRef: ref(new Map()), libraryRequestGenerationRef: ref(0), libraryRetryTimerRef: ref(null),
    loadBooksRef: ref(async () => undefined), localMode: false, native: false, nativeAudioRef: ref(false),
    nativePlaybackPlayingRef: ref(false), onServerReachable: noop, reconcileServerBookGains: noop,
    resumeReconciliationBookIdRef: ref(null), setBooks: (books: Book[]) => shelves.push(books),
    setError: noop, setIsLoading: noop, setIsOffline: noop,
    setLibationBooks: (catalog: LibationBook[]) => { libationState.current = catalog; },
    setLibationBooksLoaded: noop, setNativeTab: noop, setPlaybackBookId: noop, setSelectedBookId: noop,
    setStartupViewReady: noop, startupNavigationResolved: ref(true), startupNavigationOverridden: ref(false),
    startupViewReadyRef: ref(true), storeCanonicalServerProgress: noop
  });
  const settle = async () => {
    for (let index = 0; index < 5; index += 1) await new Promise(resolve => setImmediate(resolve));
  };
  return { library, shelves, settle, fetches: () => fetches };
}

const catalog: LibationBook[] = [{
  catalogId: "catalog", profileId: "profile", profileName: "Profile", accountId: null,
  asin: "B00TEST", title: "Consider Phlebas", subtitle: null, authors: null, narrators: null,
  lengthMinutes: null, description: BLURB, publisher: null, bookStatus: null, pdfStatus: null,
  contentType: null, locale: null, lastDownloaded: null, isAudiblePlus: false, coverArtUrl: null,
  localBookId: "book"
}];

test("a later library reload keeps descriptions from the Libation list fetched earlier", async () => {
  const f = fixture([async () => catalog]);
  await f.library.loadBooks();
  await f.settle();
  assert.equal(f.fetches(), 1);

  await f.library.loadBooks();
  await f.settle();
  assert.equal(f.fetches(), 1, "the Libation list is fetched once per session");
  assert.equal(f.shelves.at(-1)?.[0].description, BLURB);
});

test("a failed Libation fetch is tried again on the next library load", async () => {
  const f = fixture([async () => { throw new Error("Libation is offline"); }, async () => catalog]);
  await f.library.loadBooks();
  await f.settle();

  await f.library.loadBooks();
  await f.settle();
  assert.equal(f.fetches(), 2);

  await f.library.loadBooks();
  await f.settle();
  assert.equal(f.fetches(), 2);
  assert.equal(f.shelves.at(-1)?.[0].description, BLURB);
});
