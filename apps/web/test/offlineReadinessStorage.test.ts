import assert from "node:assert/strict";
import { mockSourceImports } from "./sourceMocks.mjs";
import { test } from "node:test";
import { library } from "./performance/fixtures.ts";
import type { Book, Progress, SyncMap } from "../src/types.ts";
import type { BackgroundDownloadFile } from "../src/backgroundDownloads.ts";

const state = {
  native: false,
  scope: "server-a",
  files: new Map<string, string>(),
  directories: new Set<string>(),
  mkdirError: null as Error | null,
  mkdirRace: false,
  listingFails: false,
  listings: [] as string[],
  stats: 0, libraryReads: [] as (number | undefined)[],
  dataReads: 0, dataTransactions: 0,
  stores: { data: new Map<string, unknown>(), media: new Map<string, unknown>() },
  jobs: new Map<string, { state: string; fraction: number; files: BackgroundDownloadFile[] }>(),
  activeJobReads: 0,
  attempts: [] as BackgroundDownloadFile[][],
  hold: false,
  fail: true,
  enqueued: () => {}
};
Reflect.set(globalThis, "__offlineReadinessStorage", state);
const fixture = "globalThis.__offlineReadinessStorage";
const later = (run: () => void) => queueMicrotask(run);
Reflect.set(globalThis, "indexedDB", { open() {
  const request = { result: { onversionchange: null, transaction(store: "data" | "media", mode: string) {
    if (store === "data" && mode === "readonly") state.dataTransactions++;
    const tx = { oncomplete: null as null | (() => void), objectStore() {
      return {
        getAllKeys(range: { lower: string; upper: string } | undefined, limit: number) {
          const keys = [...state.stores[store].keys()].filter((key) => !range || (key >= range.lower && key < range.upper));
          const req = { result: keys.slice(0, limit), onsuccess: null as null | (() => void) };
          later(() => req.onsuccess?.());
          return req;
        },
        get(key: string) {
          if (store === "data") state.dataReads++;
          const req = { result: undefined as unknown, onsuccess: null as null | (() => void) };
          later(() => { req.result = state.stores[store].get(key); req.onsuccess?.(); });
          return req;
        },
        put(value: { key?: string }, key?: string) { later(() => { state.stores[store].set(key ?? value.key!, value); tx.oncomplete?.(); }); },
        delete(key: string) { later(() => { state.stores[store].delete(key); tx.oncomplete?.(); }); }
      };
    } };
    return tx;
  } }, onsuccess: null as null | (() => void) };
  later(() => request.onsuccess?.());
  return request;
} });
const mocks: Record<string, string> = {
  "@capacitor/core": `export const Capacitor = { isNativePlatform: () => ${fixture}.native, convertFileSrc: value => value };`,
  "@capacitor/filesystem": `export const Directory = { Data: "DATA" }; export const Filesystem = {
    stat: async ({path}) => { ${fixture}.stats++; const file = ${fixture}.files.get(path); if (file !== undefined) return {type: 'file', size: atob(file).length};
      if (${fixture}.directories.has(path) || [...${fixture}.files.keys()].some(key => key.startsWith(path + '/'))) return {type: 'directory', size: 1}; throw Error('missing'); },
    getUri: async ({path}) => ({uri: 'file://' + path}),
    mkdir: async ({path}) => {
      if (${fixture}.mkdirError) throw ${fixture}.mkdirError;
      if (${fixture}.directories.has(path) || ${fixture}.files.has(path) || [...${fixture}.files.keys()].some(key => key.startsWith(path + '/'))) throw Error('Directory already exists, cannot be overwritten.');
      ${fixture}.directories.add(path);
      if (${fixture}.mkdirRace) throw Error('Directory already exists, cannot be overwritten.');
    },
    readdir: async ({path}) => {
      ${fixture}.listings.push(path);
      if (${fixture}.listingFails) throw Error('Temporary directory listing failure');
      const names = [...${fixture}.files.keys()].filter(key => key.startsWith(path + '/')).map(key => key.slice(path.length + 1).split('/')[0]);
      return {files: [...new Set(names)].map((name, i) => ({name, mtime: i, type: "file", uri: "file://" + path + "/" + name}))};
    },
    readFile: async ({path, length}) => {
      if (!${fixture}.files.has(path)) throw Error('missing');
      const data = ${fixture}.files.get(path);
      if (path.includes('/library-')) ${fixture}.libraryReads.push(length);
      return {data: length ? btoa(atob(data).slice(0, length)) : data};
    },
    writeFile: async ({path, data}) => { ${fixture}.files.set(path, data); },
    deleteFile: async ({path}) => { ${fixture}.files.delete(path.startsWith("file://") ? path.slice(7) : path); },
    rmdir: async ({path}) => { for (const key of ${fixture}.files.keys()) if (key.startsWith(path + '/')) ${fixture}.files.delete(key); }
  };`,
  "./api": `export const getServerStorageKey = () => {
    if (!${fixture}.scope) throw Error('Storage unavailable');
    return ${fixture}.scope;
  }; export const getServerUrl = () => '';`,
  "./backgroundDownloads": `
    export const getActiveBackgroundDownloadJobIds = async () => {
      ${fixture}.activeJobReads += 1;
      return [...${fixture}.jobs].filter(([, job]) => job.state === 'queued' || job.state === 'running').map(([id]) => id);
    };
    export const getBackgroundBookDownloadStatus = async id => { const job = ${fixture}.jobs.get(id); if (!job) throw Error('missing job'); return job; };
    export const cancelBackgroundBookDownload = async id => {
      const job = ${fixture}.jobs.get(id);
      for (const file of job?.files ?? []) ${fixture}.files.delete(file.path.slice(7));
      ${fixture}.jobs.delete(id);
    };
    export const runBackgroundBookDownload = async (id, title, origin, files, progress, signal) => {
      ${fixture}.attempts.push(files);
      ${fixture}.enqueued();
      ${fixture}.jobs.set(id, {state: 'running', fraction: 0, files});
      if (${fixture}.hold) return new Promise((resolve, reject) => signal.addEventListener('abort', () => reject(signal.reason), {once: true}));
      for (const file of files) {
        if (${fixture}.fail && !file.required) continue;
        if (!${fixture}.files.has(file.path.slice(7))) ${fixture}.files.set(file.path.slice(7), btoa(file.label === 'read-along sync' ? JSON.stringify({version: 1, fragments: [{startSeconds: 0, endSeconds: 1, href: 'chapter.xhtml', text: 'Hello'}]}) : 'downloaded'));
      }
      ${fixture}.jobs.set(id, {state: 'completed', fraction: 1, files});
      progress(1, 'completed');
    };`,
  "./mediaFiles": `export const fileExtension = (name, fallback) => name.split('.').pop() || fallback; export const storedMediaExtension = value => value;`
};
mockSourceImports("offline.ts", mocks);
const offline = await import("../src/offline.ts");
const epub = { id: "ebook", fileName: "book.epub", extension: "epub", contentType: "application/epub+zip", url: "/ebook" };
const book: Book = { ...library(1)[0], readingFile: epub,
  companions: [{ ...epub, kind: "book", sizeBytes: 20 }], syncFile: { url: "/sync", fileName: "book.sync.json", source: "sidecar" } };
const progress = { bookId: book.id, trackId: book.tracks[0].id, positionSeconds: 42, bookPositionSeconds: 42, updatedAt: "2026-10-07T00:00:00Z" } as Progress;

function reset(native: boolean) {
  state.scope = "server-a"; state.native = native; state.files.clear(); state.stores.data.clear(); state.stores.media.clear();
  state.attempts.length = 0; state.jobs.clear(); state.hold = false; state.fail = true;
  state.stats = 0; state.libraryReads = [];
  state.activeJobReads = 0; state.listings = []; state.dataReads = 0; state.dataTransactions = 0;
  state.directories.clear(); state.mkdirError = null; state.mkdirRace = false; state.listingFails = false;
}

test("one native lookup reattaches active downloads for the current shelf", async () => {
  reset(true);
  const books = Array.from({ length: 500 }, (_, index) => ({ ...book, id: `book-${index}` }));
  state.jobs.set("server-a-book-2", { state: "running", fraction: 0, files: [] });
  state.jobs.set("server-a-book-2-missing", { state: "queued", fraction: 0, files: [] });
  state.jobs.set("server-a-book-3-missing", { state: "queued", fraction: 0, files: [] });
  state.jobs.set("server-a-book-4", { state: "completed", fraction: 1, files: [] });
  state.jobs.set("server-b-book-5", { state: "queued", fraction: 0, files: [] });
  assert.deepEqual(await offline.getActiveBookBackgroundDownloads(books), [
    { book: books[2], retryMissing: false },
    { book: books[3], retryMissing: true }
  ]);
  assert.equal(state.activeJobReads, 1);
});

test("web partial downloads and retries survive offline reopening with listening progress intact", async (t) => {
  reset(false);
  let fail = true;
  const requests: string[] = [];
  t.mock.method(globalThis, "fetch", async (url: string) => {
    requests.push(url);
    if (fail && ["/ebook", "/sync"].includes(url)) return new Response(null, {status: 404});
    return new Response(url === '/sync' ? JSON.stringify({version: 1, fragments: [{startSeconds: 0, endSeconds: 1, href: 'chapter.xhtml', text: 'Hello'}]}) : url);
  });
  await offline.cacheProgress("reader", progress);
  await offline.cacheLibrary("reader", [book]);
  await offline.downloadBookForOffline(book, url => url, () => {});
  const reopened: typeof offline = await import("../src/offline.ts?web-reopened" as string);
  requests.length = 0;
  assert.equal((await reopened.getBookOfflineReadiness(book)).ebook, "missing");
  assert.equal((await reopened.getCachedLibrary("reader"))[0].id, book.id);
  assert.equal(await reopened.isBookDownloaded(book), true);
  assert.deepEqual(requests, [], "reopening inspects storage without reaching the server");
  const audio = state.stores.media.get(`server-a:${book.id}:track:${book.tracks[0].id}`);
  fail = false;
  await reopened.downloadBookForOffline(book, url => url, () => {}, undefined, true);
  assert.deepEqual(requests, ["/ebook", "/sync"]);
  assert.equal(state.stores.media.get(`server-a:${book.id}:track:${book.tracks[0].id}`), audio);
  assert.equal((await reopened.getBookOfflineReadiness(book)).sentenceSync, "available");
  assert.deepEqual(await reopened.getCachedProgress("reader", book.id), progress);
});

test("native missing-file jobs exclude audio, preserve progress, and reopen using their original cancellation list", async (t) => {
  reset(true);
  t.mock.method(globalThis, "fetch", async (url: string) => new Response(atob(state.files.get(url.slice(7))!)));
  await offline.cacheProgress("reader", progress);
  await offline.cacheLibrary("reader", [book]);
  await offline.downloadBookForOffline(book, url => url, () => {});
  assert.equal((await offline.getBookOfflineReadiness(book)).audio, true);
  assert.equal((await offline.getBookOfflineReadiness(book)).ebook, "missing");
  state.files.set(`offline-media/server-a/${book.id}/sync.json`, btoa("broken JSON"));
  const before = new Map(state.files);
  state.hold = true;
  const controller = new AbortController();
  const enqueued = new Promise<void>(resolve => { state.enqueued = resolve; });
  const attempt = offline.downloadBookForOffline(book, url => url, () => {}, controller.signal, true);
  const rejection = assert.rejects(attempt, {name: "AbortError"});
  // Wait for the real planning and persistence boundary, rather than a delay.
  await enqueued;
  assert.ok(!state.files.has(`offline-media/server-a/${book.id}/sync.json`), "iOS must replace unreadable JSON instead of precounting it");
  const files = state.attempts[1];
  assert.equal(files.length, 2);
  assert.ok(files.every(file => !file.required && !file.path.includes('/track-')));
  const reopened: typeof offline = await import("../src/offline.ts?native-reopened" as string);
  // One optional file finishes while the WebView is away.
  state.files.set(files[0].path.slice(7), btoa("ebook"));
  state.hold = false; state.fail = false;
  await reopened.downloadBookForOffline(book, url => url, () => {}, undefined, true);
  assert.deepEqual(state.attempts[2], files, "reattachment must not replace the live job's file list");
  assert.equal((await reopened.getBookOfflineReadiness(book)).sentenceSync, "available");
  await reopened.cancelBookOfflineDownload(book, true);
  controller.abort();
  await rejection;
  for (const track of book.tracks) {
    const key = `offline-media/server-a/${book.id}/track-${track.id}.wav`;
    assert.equal(state.files.get(key), before.get(key), "retry cancellation must never delete existing audio");
  }
  assert.equal(await reopened.isBookDownloaded(book), true);
  assert.deepEqual(await reopened.getCachedProgress("reader", book.id), progress);
  assert.equal((await reopened.getBookOfflineReadiness(book)).ebook, "missing");
  await reopened.removeBookDownload(book);
  assert.equal(await reopened.isBookDownloaded(book), false);
  assert.equal(state.jobs.size, 0, "removal must stop persisted jobs before they can recreate files");
  assert.deepEqual(await reopened.getCachedProgress("reader", book.id), progress);
});

const sentenceMap: SyncMap = { version: 1, precision: "sentence", fragments: [
  { startSeconds: 0, endSeconds: 1, href: "chapter.xhtml", text: "Hello" }
] };
const chapterMap: SyncMap = { ...sentenceMap, precision: "chapter", fragments: [
  { ...sentenceMap.fragments[0], text: "Hello!" }
] };

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>((done) => { resolve = done; });
  return { promise, resolve };
}

for (const native of [false, true]) {
  test(`${native ? "native" : "web"} shelf checks keep sync storage lookups but skip decoding without a usable ebook`, async (t) => {
    reset(native);
    const shelfBook = { ...book, id: "shelf" };
    const withoutEbook = { ...shelfBook, readingFile: null, companions: [] };
    const data = JSON.stringify(sentenceMap);
    let reads = 0;
    if (native) {
      state.files.set("offline-media/server-a/shelf/sync.json", btoa(data));
      t.mock.method(globalThis, "fetch", async () => { reads++; return new Response(data); });
    } else {
      const blob = new Blob([data]);
      t.mock.method(blob, "text", async () => { reads++; return data; });
      state.stores.media.set("shelf:sync", { key: "shelf:sync", blob });
    }

    assert.deepEqual(await offline.getBookOfflineReadiness(withoutEbook, true),
      { audio: true, ebook: "not-present", sentenceSync: "unsupported", missingFiles: [] });
    if (native) assert.equal(state.stats, 1, "check the book directory, then stop before sync.json");
    else {
      assert.ok(state.stores.media.has("server-a:shelf:sync"));
      assert.ok(!state.stores.media.has("shelf:sync"));
    }
    const pdf = { ...epub, id: "primary", extension: "pdf", kind: "book" as const, sizeBytes: 10 };
    const secondaryEpub = { ...shelfBook, readingFile: pdf, companions: [...book.companions!, pdf] };
    assert.equal((await offline.getBookOfflineReadiness(secondaryEpub, true)).ebook, "unsupported");
    assert.equal(reads, 0);

    const legacyEpub = { ...shelfBook, companions: undefined };
    assert.equal((await offline.getBookOfflineReadiness(legacyEpub, true)).sentenceSync, "needs-ebook");
    assert.equal(reads, 1, "a missing EPUB can still use a stored map");
    await offline.getBookOfflineReadiness({ ...withoutEbook, deviceBookId: "matched" }, true);
    await offline.getBookOfflineReadiness(withoutEbook);
    assert.equal(reads, 3, "matched copies and refreshes still read the map");
  });

  test(`${native ? "native" : "web"} readiness observes same-size sync replacements and removals`, async (t) => {
    reset(native);
    state.fail = false;
    t.mock.method(globalThis, "fetch", async (url: string) => new Response(url.startsWith("file://")
      ? atob(state.files.get(url.slice(7))!) : url === "/sync" ? JSON.stringify(sentenceMap) : url));
    await offline.downloadBookForOffline(book, url => url, () => {});
    await offline.saveOfflineSyncMap(book, sentenceMap);
    assert.equal((await offline.getBookOfflineReadiness(book)).sentenceSync, "available");
    assert.equal(JSON.stringify(sentenceMap).length, JSON.stringify(chapterMap).length);
    // Another WebView/tab has its own module state but shares durable storage.
    const otherView: typeof offline = await import(`../src/offline.ts?replacement-${native}` as string);
    await otherView.saveOfflineSyncMap(book, chapterMap);
    assert.equal((await offline.getBookOfflineReadiness(book)).sentenceSync, "unsupported");
    if (native) state.files.delete(`offline-media/server-a/${book.id}/sync.json`);
    else state.stores.media.delete(`server-a:${book.id}:sync`);
    assert.deepEqual((await offline.getBookOfflineReadiness(book)).missingFiles, ["sync"]);
  });

  test(`${native ? "native" : "web"} readiness retries a transient stored-map read failure`, async (t) => {
    reset(native);
    state.fail = false;
    t.mock.method(globalThis, "fetch", async (url: string) => new Response(url.startsWith("file://")
      ? atob(state.files.get(url.slice(7))!) : url === "/sync" ? JSON.stringify(sentenceMap) : url));
    await offline.downloadBookForOffline(book, url => url, () => {});
    await offline.saveOfflineSyncMap(book, sentenceMap);
    if (native) {
      const fetchFile = globalThis.fetch;
      let fail = true;
      t.mock.method(globalThis, "fetch", async (...args: Parameters<typeof fetch>) => {
        if (fail && String(args[0]).endsWith("/sync.json")) {
          fail = false;
          throw new TypeError("Temporary local file read failure");
        }
        return fetchFile(...args);
      });
    } else {
      const readBlob = Blob.prototype.text;
      let fail = true;
      t.mock.method(Blob.prototype, "text", async function(this: Blob) {
        if (fail && this.type === "application/json") {
          fail = false;
          throw new Error("Temporary stored blob read failure");
        }
        return readBlob.call(this);
      });
    }
    assert.equal((await offline.getBookOfflineReadiness(book)).sentenceSync, "missing");
    const recovered = await offline.getBookOfflineReadiness(book);
    assert.equal(recovered.sentenceSync, "available");
    assert.deepEqual(recovered.missingFiles, []);
  });
}

test("a concurrent same-size sync save is visible after an older readiness read completes", async (t) => {
  reset(false);
  t.mock.method(globalThis, "fetch", async (url: string) =>
    new Response(url === "/sync" ? JSON.stringify(sentenceMap) : url));
  await offline.downloadBookForOffline(book, url => url, () => {});
  await offline.saveOfflineSyncMap(book, sentenceMap);
  const reading = deferred();
  const release = deferred();
  const readBlob = Blob.prototype.text;
  let held = false;
  t.mock.method(Blob.prototype, "text", async function(this: Blob) {
    const text = await readBlob.call(this);
    if (!held && this.type === "application/json") {
      held = true;
      reading.resolve();
      await release.promise;
    }
    return text;
  });
  const oldRead = offline.getBookOfflineReadiness(book);
  await reading.promise;
  await offline.saveOfflineSyncMap(book, chapterMap);
  release.resolve();
  await oldRead;
  assert.equal((await offline.getBookOfflineReadiness(book)).sentenceSync, "unsupported");
});

test("switching servers during readiness cannot contaminate the original server's next inspection", async (t) => {
  reset(false);
  t.mock.method(globalThis, "fetch", async (url: string) =>
    new Response(url === "/sync" ? JSON.stringify(sentenceMap) : url));
  await offline.downloadBookForOffline(book, url => url, () => {});
  state.scope = "server-b";
  await offline.downloadBookForOffline(book, url => url, () => {});
  await offline.saveOfflineSyncMap(book, chapterMap);
  state.scope = "server-a";
  const readRecord = state.stores.media.get.bind(state.stores.media);
  let switched = false;
  t.mock.method(state.stores.media, "get", (key: string) => {
    const record = readRecord(key);
    if (!switched && key === `server-a:${book.id}:sync`) {
      switched = true;
      state.scope = "server-b";
    }
    return record;
  });
  await offline.getBookOfflineReadiness(book);
  state.scope = "server-a";
  assert.equal((await offline.getBookOfflineReadiness(book)).sentenceSync, "available");
  state.scope = "server-b";
  assert.equal((await offline.getBookOfflineReadiness(book)).sentenceSync, "unsupported");
});

test("native retry reuses an existing download directory without touching audio", async () => {
  reset(true);
  await offline.downloadBookForOffline(book, url => url, () => {});
  const audio = book.tracks.map(track => state.files.get(`offline-media/server-a/${book.id}/track-${track.id}.wav`));
  state.fail = false;
  await offline.downloadBookForOffline(book, url => url, () => {}, undefined, true);
  assert.equal(state.attempts.length, 2);
  assert.ok(state.attempts[1].every(file => !file.required));
  assert.equal((await offline.getBookOfflineReadiness(book)).ebook, "available");
  assert.deepEqual(book.tracks.map(track => state.files.get(`offline-media/server-a/${book.id}/track-${track.id}.wav`)), audio);
});

for (const native of [false, true]) {
  test(`${native ? "native" : "web"} existing offline artwork satisfies readiness after a cover revision changes`, async (t) => {
    reset(native);
    const illustrated = { ...library(1)[0], coverArtUrl: '/cover?v=old', coverArtContentType: 'image/jpeg' };
    state.fail = false;
    t.mock.method(globalThis, "fetch", async (url: string) => new Response(url));
    await offline.downloadBookForOffline(illustrated, url => url, () => {});
    const revised = { ...illustrated, coverArtUrl: '/cover?v=new', coverArtContentType: 'image/png' };
    const before = native ? new Map(state.files) : new Map(state.stores.media);
    assert.deepEqual((await offline.getBookOfflineReadiness(revised)).missingFiles, []);
    assert.deepEqual(native ? state.files : state.stores.media, before, "readiness does not rewrite downloaded files");
    if (native) state.files.set(`offline-media/server-a/${illustrated.id}/cover-new.png`, "");
    else state.stores.media.set(`server-a:${illustrated.id}:cover:new`, {key: `server-a:${illustrated.id}:cover:new`, blob: new Blob([])});
    assert.deepEqual((await offline.getBookOfflineReadiness(revised)).missingFiles, [], "empty newer artwork must not hide a usable offline fallback");
    if (native) state.files.delete(`offline-media/server-a/${illustrated.id}/cover-old.jpg`);
    else {
      state.stores.media.delete(`server-a:${illustrated.id}:cover:old`);
      state.stores.media.delete(`server-a:${illustrated.id}:cover`);
    }
    assert.deepEqual((await offline.getBookOfflineReadiness(revised)).missingFiles, ["cover:new"]);
  });
}

test("native catalogue writes can update an existing directory and tolerate a creation race", async () => {
  reset(true);
  state.mkdirRace = true;
  await offline.cacheLibrary("reader", [book]);
  state.mkdirRace = false;
  const updated = { ...book, title: "Updated title" };
  await offline.cacheLibrary("reader", [updated]);
  const saved = state.files.get("offline-media/server-a/library-reader.json");
  assert.ok(saved, "both native snapshots must be written, not only IndexedDB");
  assert.equal(JSON.parse(atob(saved)).books[0].title, updated.title);
});

test("native migration preserves legacy audio when directory creation is denied", async () => {
  reset(true);
  const legacy = { ...book, id: "mkdir-denied" };
  const audioPath = `offline-media/${legacy.id}/track-${legacy.tracks[0].id}.wav`;
  state.files.set(audioPath, btoa("legacy audio"));
  state.mkdirError = new Error("Permission denied");
  await assert.rejects(offline.downloadBookForOffline(legacy, url => url, () => {}), /Permission denied/);
  assert.equal(state.files.get(audioPath), btoa("legacy audio"));
  assert.deepEqual(state.attempts, []);
});

test("native artwork remains ready when directory enumeration fails but an older cover is readable", async () => {
  reset(true);
  state.fail = false;
  const original = { ...library(1)[0], coverArtUrl: '/cover', coverArtContentType: 'image/jpeg' };
  await offline.downloadBookForOffline(original, url => url, () => {});
  const revised = { ...original, coverArtUrl: '/cover?v=new', coverArtContentType: 'image/png' };
  state.listingFails = true;
  assert.deepEqual((await offline.getBookOfflineReadiness(revised)).missingFiles, []);
  assert.equal(await offline.getOfflineCoverUrl(revised, true), `file://offline-media/server-a/${original.id}/cover.jpg`);
});

test("the audio inventory checks scoped and legacy candidates without guessing completeness", async () => {
  reset(false);
  const books = library(1000);
  const media = state.stores.media;
  const keys = ["server-a:book-1:track:track-1-0", "book-1:track:track-1-1", "book-2:track:track-2-0",
    "server-b:book-3:track:track-3-0", "server-a:book-4:cover"];
  for (const key of keys) media.set(key, { key, blob: new Blob(["audio"]) });
  const candidates = await offline.downloadCandidates(books, state.scope);
  assert.deepEqual(candidates, [books[1], books[2]]);
  assert.equal(await offline.isBookDownloaded(books[1]), true);
  assert.equal(await offline.isBookDownloaded(books[2]), false);
  assert.ok(media.has("server-a:book-1:track:track-1-1"));
  for (let i = 0; i <= 20_000; i++) media.set(String(i), {});
  assert.equal(await offline.downloadCandidates(books, state.scope), books);
  reset(true);
  assert.equal(await offline.downloadCandidates(books, state.scope), books);
});

test("progress inventory skips absent ids and retains scoped and legacy positions", async (t) => {
  reset(false);
  const batch = { scope: state.scope, userId: "reader" };
  const legacy = { ...progress, bookId: "book-42" };
  state.stores.data.set("server-a:progress:reader:book-0", progress);
  state.stores.data.set("server-b:progress:reader:book-1", progress);
  state.stores.data.set("progress:reader:book-42", legacy);
  state.stores.data.set("progress:reader:book-0", { ...progress, positionSeconds: 12 });
  Reflect.set(globalThis, "IDBKeyRange", { bound: (lower: string, upper: string) => ({ lower, upper }) });
  t.after(() => { Reflect.deleteProperty(globalThis, "IDBKeyRange"); });
  const saved = await Promise.all(library(1000).map(({ id }) => offline.getCachedProgress("reader", id, batch)));
  assert.deepEqual(saved.filter(Boolean), [progress, legacy]);
  assert.equal(state.dataReads, 3);
  assert.deepEqual(state.stores.data.get("server-a:progress:reader:book-42"), legacy);
  assert.ok(!state.stores.data.has("progress:reader:book-42"));
  // A truncated list is inconclusive, even if it omitted the requested id.
  for (let i = 0; i <= 20_000; i++) state.stores.data.set("server-a:progress:reader:older-" + i, {});
  state.stores.data.set("server-a:progress:reader:last", { ...progress, bookId: "last" });
  assert.equal((await offline.getCachedProgress("reader", "last", { scope: state.scope, userId: "reader" }))?.bookId, "last");
});

test("a populated shelf groups position reads and releases the read transaction before the next save", async t => {
  reset(false);
  Reflect.set(globalThis, "IDBKeyRange", { bound: (lower: string, upper: string) => ({ lower, upper }) });
  t.after(() => { Reflect.deleteProperty(globalThis, "IDBKeyRange"); });
  const batch = { scope: state.scope, userId: "reader" };
  const ids = Array.from({ length: 1000 }, (_, i) => `book-${i}`);
  for (const id of ids) state.stores.data.set(`server-a:progress:reader:${id}`, { ...progress, bookId: id });
  const saved = await Promise.all(ids.map(id => offline.getCachedProgress("reader", id, batch)));
  assert.deepEqual(saved.map(value => value?.bookId), ids);
  assert.equal(state.dataTransactions, 2);
  await offline.cacheProgress("reader", { ...progress, positionSeconds: 100 });
  assert.equal((await offline.getCachedProgress("reader", progress.bookId, batch))?.positionSeconds, 100);
  assert.equal(state.dataTransactions, 3);
});

test("native queue uses directory URIs, reads both download generations and sees removals", async () => {
  reset(true);
  const copy = { ...book, id: "many-parts", tracks: library(50).flatMap(item => item.tracks) };
  const paths = copy.tracks.map(track => `offline-media/server-a/many-parts/track-${track.id}.wav`);
  for (const path of paths) state.files.set(path, btoa("audio"));
  const resolve = async () => Promise.all(copy.tracks.map(await offline.offlineQueueLookup(copy, copy.tracks)));
  assert.deepEqual(await resolve(), paths.map(path => "file://" + path));
  assert.ok(state.stats <= 2);
  assert.equal(state.listings.length, 2);
  state.files.delete(paths[0]);
  state.files.delete(paths[1]);
  const legacy = paths[1].replace("server-a/", "");
  state.files.set(legacy, btoa("audio"));
  state.files.set(paths[0].replace("server-a", "server-b"), btoa("another library"));
  assert.deepEqual((await resolve()).slice(0, 3), [null, "file://" + legacy, "file://" + paths[2]]);
  state.listingFails = true;
  assert.deepEqual((await resolve()).slice(0, 3), [null, "file://" + legacy, "file://" + paths[2]]);
});

test("imported queue tracks use their exact directory, including a matching name elsewhere", async () => {
  reset(true);
  const tracks = ["one/a.wav", "one/b.wav", "two/b.wav", "one/gone.wav"].map((localFilePath, i) =>
    ({ ...book.tracks[0], id: String(i), localFilePath }));
  for (const track of tracks.slice(0, 3)) state.files.set(track.localFilePath, btoa("audio"));
  const lookup = await offline.offlineQueueLookup({ ...book, tracks }, tracks);
  assert.deepEqual(await Promise.all(tracks.map(lookup)), ["file://one/a.wav", "file://one/b.wav", "file://two/b.wav", null]);
  assert.equal(state.stats, 2);
});

test("a blocked storage scope cannot select another server's cached shelf", async () => {
  for (const native of [true, false]) {
    reset(native);
    await offline.cacheLibrary("reader", [book], "only-on-a");
    state.scope = "";
    assert.deepEqual(await offline.getCachedLibrarySnapshot("reader"), { books: [], etag: null });
    assert.deepEqual(state.libraryReads, []);
  }
});

test("a duplicate native catalogue only reads its header and newer or unfamiliar copies still win", async () => {
  reset(true);
  const id = "cached";
  await offline.cacheLibrary(id, [book], "cached-etag");
  const path = "offline-media/server-a/library-cached.json";
  const snapshot = JSON.parse(atob(state.files.get(path)!));
  assert.equal((await offline.getCachedLibrarySnapshot(id)).etag, "cached-etag");
  assert.deepEqual(state.libraryReads, [48]);
  const updated = { ...book, title: "Récit 📖" };
  for (const copy of [
    { cachedAt: snapshot.cachedAt + 1, books: [updated] },
    { books: [updated], cachedAt: snapshot.cachedAt + 2 }
  ]) {
    state.files.set(path, Buffer.from(JSON.stringify(copy)).toString("base64"));
    assert.deepEqual(await offline.getCachedLibrary(id), [updated]);
  }
  assert.deepEqual(state.libraryReads, [48, 48, undefined, 48, undefined]);
  state.files.set(path, btoa("{"));
  assert.deepEqual(await offline.getCachedLibrary(id), [book]);
});
