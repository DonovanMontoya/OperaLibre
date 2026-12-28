import assert from "node:assert/strict";
import { test } from "node:test";
import { loadHook, type Fixture } from "./hookHarness.ts";
import type { Book } from "../src/types.ts";
import { library } from "./performance/fixtures.ts";

function deferred() {
  let resolve!: () => void;
  const promise = new Promise<void>(done => { resolve = done; });
  return { promise, resolve };
}

function fixture(offline: Record<string, unknown>, options: Record<string, unknown> = {}) {
  const effects: Array<() => void | (() => void)> = [];
  const states: unknown[] = [];
  let cursor = 0;
  const hook = loadHook("useOfflineDownloads", {
    react: {
      useRef: (current: unknown) => ({ current }),
      useEffect: (run: () => void | (() => void)) => effects.push(run),
      useMemo: (run: () => unknown) => run(),
      useState: (initial: unknown) => {
        const index = cursor++;
        if (!(index in states)) states[index] = initial;
        return [states[index], (value: unknown) => { states[index] = value; }];
      }
    },
    "./offline": { downloadCandidates: async (books: unknown) => books, ...offline },
    "./api": { getServerStorageKey: () => "fixture" },
    "./offlineReadiness": { offlineDownloadMessage: () => "complete" }, "./formatting": { errorMessage: (error: Error) => { throw error; } }, "./localLibrary": {}
  });
  const render = () => {
    cursor = 0;
    return hook({ books: [], booksRef: {current: []}, ...options });
  };
  return { render, effects, states };
}

test("catalogue readiness skips optional files without audio and scans books sequentially", async () => {
  const books = library(120);
  const firstAudioChecked = deferred();
  const continueScan = deferred();
  const published = deferred();
  const releaseDetails = deferred();
  const audioChecks: string[] = [];
  const detailedChecks: Array<[string, boolean | undefined]> = [];
  const state = { audio: true, ebook: "missing", sentenceSync: "missing", missingFiles: ["sync"] };
  let downloaded: Set<string> | undefined;
  const harness = fixture({
    isBookDownloaded: async (book: {id: string}) => {
      audioChecks.push(book.id);
      if (book.id === books[0].id) {
        firstAudioChecked.resolve();
        await continueScan.promise;
      }
      return book.id === books[118].id || book.id === books[119].id;
    },
    getBookOfflineReadiness: async (book: {id: string}, audio?: boolean) => {
      detailedChecks.push([book.id, audio]);
      await releaseDetails.promise;
      if (book.id === books[118].id) throw new Error("unreadable companion directory");
      return state;
    }
  }, { books, booksRef: {current: books}, setDownloadedBookIds: (ids: Set<string>) => { downloaded = ids; published.resolve(); } });
  harness.render();
  harness.effects[1]();
  await firstAudioChecked.promise;
  assert.deepEqual(audioChecks, [books[0].id], "the next book must wait for the current audio check");
  continueScan.resolve();
  await published.promise;
  assert.equal(audioChecks.length, 120);
  assert.deepEqual(downloaded, new Set([books[118].id, books[119].id]),
    "downloaded books must be playable offline before their companions and sync maps are inspected");
  assert.deepEqual(harness.states[0], {}, "details are still pending");
  releaseDetails.resolve();
  while (detailedChecks.length < 2 || !Object.keys(harness.states[0] as object).length) {
    await new Promise(resolve => setImmediate(resolve));
  }
  assert.deepEqual(detailedChecks, [[books[118].id, true], [books[119].id, true]],
    "undownloaded books must not scan companions or sync maps, and audio is not checked twice");
  assert.deepEqual(harness.states[0], {[books[119].id]: state});
  assert.deepEqual(downloaded, new Set([books[118].id, books[119].id]),
    "a failed detail check must not hide a book whose audio is on the device");
});

test("offline download controls react to reconnection and remove subscriptions on unmount", (t) => {
  let online = false;
  t.mock.getter(globalThis, "navigator", () => ({onLine: online}) as Navigator);
  const target = new EventTarget();
  const original = Object.getOwnPropertyDescriptor(globalThis, "window");
  Object.defineProperty(globalThis, "window", {configurable: true, value: target});
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "window", original);
    else Reflect.deleteProperty(globalThis, "window");
  });
  const harness = fixture({});
  assert.equal(harness.render().online, false);
  const cleanup = harness.effects[0]() as () => void;
  online = true;
  target.dispatchEvent(new Event("online"));
  assert.equal(harness.render().online, true, "retry should become usable without navigation or another update");
  online = false;
  target.dispatchEvent(new Event("offline"));
  assert.equal(harness.render().online, false);
  cleanup();
  online = true;
  target.dispatchEvent(new Event("online"));
  assert.equal(harness.render().online, false, "unmounted controls must stop receiving events");
});

test("a removal during a delayed scan wins over the previous audio check", async () => {
  const books = library(40);
  const checked = deferred();
  const resume = deferred();
  const published = deferred();
  let ids = new Set([books[0].id]);
  const harness = fixture({
    downloadCandidates: async () => { throw new Error("inventory unavailable"); },
    isBookDownloaded: async (book: { id: string }) => {
      if (book.id === books[1].id) {
        checked.resolve();
        await resume.promise;
      }
      return true;
    },
    removeBookDownload: async () => {},
    getBookOfflineReadiness: async () => ({ audio: true })
  }, {
    books, booksRef: { current: books }, stopCarPlaybackForRemoval: async () => {}, setDownloadStatus: () => {},
    setDownloadedBookIds: (value: Set<string> | ((ids: Set<string>) => Set<string>)) => {
      ids = typeof value === "function" ? value(ids) : value;
      if (ids.has(books[1].id)) published.resolve();
    }
  });
  const hook = harness.render();
  harness.effects[1]();
  await checked.promise;
  await hook.removeFinishedDownload(books[0]);
  resume.resolve();
  await published.promise;
  assert.equal(ids.has(books[0].id), false);
  assert.equal(ids.size, books.length - 1);
});

test("a download completed during the inventory keeps its badge and details", async () => {
  const books = library(40);
  const pending = deferred();
  const published = deferred();
  const state = { audio: true, missingFiles: [] };
  const harness = fixture({
    downloadCandidates: async () => { await pending.promise; return []; },
    getBookOfflineReadiness: async () => state,
    cacheLibrary: async () => {},
    downloadBookForOffline: async () => {}
  }, {
    books, booksRef: { current: books }, capabilities: { downloads: true }, currentUser: { id: "user" },
    setActiveDownloads: () => {}, setDownloadStatus: () => {},
    setDownloadedBookIds: (value: unknown) => {
      if (value instanceof Set) {
        assert.deepEqual(value, new Set([books[0].id]));
        published.resolve();
      }
    }
  });
  const hook = harness.render();
  harness.effects[1]();
  await hook.downloadForOffline(books[0]);
  pending.resolve();
  await published.promise;
  assert.deepEqual(harness.states[0], { [books[0].id]: state });
});

test("progress saves do not spell out every track again, and changed files still rescan", () => {
  const refs: Array<{ current: unknown }> = [];
  let cursor = 0;
  let scanKey: unknown;
  const hook = loadHook("useOfflineDownloads", {
    react: {
      useRef: (current: unknown) => refs[cursor++] ??= { current },
      useEffect: (_run: unknown, deps: unknown[]) => { if (deps.length === 4) scanKey = deps[0]; },
      useMemo: (run: () => unknown) => run(),
      useState: (initial: unknown) => [initial, () => {}]
    },
    "./offline": {}, "./api": { getServerStorageKey: () => scope }, "./offlineReadiness": {}, "./formatting": {}, "./localLibrary": {}
  });
  let scope = "fixture";
  let reads = 0;
  const books = library(20).map((book) => ({
    ...book,
    tracks: book.tracks.map((track) => ({ ...track, get fileName() { reads += 1; return track.fileName; } }))
  }));
  const render = (next: Array<Fixture<Book>>) => {
    cursor = 0;
    reads = 0;
    hook({ books: next, booksRef: { current: next } });
    return scanKey;
  };
  const first = render(books);
  assert.ok(reads > 0, "precondition: the first render reads the tracks");
  const saved = books.map((book, index) => index === 3 ? { ...book, progress: { status: "inProgress" as const } } : book);
  assert.equal(render(saved), first);
  assert.equal(reads, 0, "a progress save must not walk the tracks");

  assert.equal(render(structuredClone(library(20))), first, "a refetch of the same files keeps the finished scan");
  const change = (over: object) => saved.map((book, index) => index === 3 ? { ...book, ...over } : book);
  const seen = new Set([first]);
  for (const over of [
    { tracks: [] }, { readingFile: { name: "new.epub" } }, { companions: [{ name: "map.pdf" }] },
    { syncFile: { name: "new.json" } }, { coverArtUrl: "/new-cover" }, { id: "renamed" }
  ]) {
    render(saved);
    const key = render(change(over));
    assert.ok(!seen.has(key), `${Object.keys(over)[0]} must start a new scan`);
    seen.add(key);
  }
  render(saved);
  assert.notEqual(render(saved.slice(1)), first);
  render(saved);
  scope = "another server";
  assert.notEqual(render(saved), first, "another server must start a new scan");
});
