import assert from "node:assert/strict";
import { mockSourceImports } from "./sourceMocks.mjs";
import test from "node:test";
import { loadHook } from "./hookHarness.ts";
import { library } from "./performance/fixtures.ts";
import * as bookCover from "../src/bookCover.ts";
import type { Book } from "../src/types.ts";

const files = new Map<string, string>();
const state = { server: "server-a", failWrites: false, files, probes: [] as string[] };
Reflect.set(globalThis, "__editedCoverCache", state);
const mocks: Record<string, string> = {
  "@capacitor/core": "export const Capacitor = { isNativePlatform: () => true, convertFileSrc: value => value };",
  "@capacitor/filesystem": `const state = globalThis.__editedCoverCache;
    export const Directory = { Data: "DATA" };
    export const Filesystem = {
      mkdir: async () => {},
      stat: async ({path}) => { state.probes.push(path); if (!state.files.has(path)) throw new Error('missing'); return {type:'file', size:state.files.get(path).length}; },
      deleteFile: async ({path}) => { state.files.delete(path); },
      getUri: async ({path}) => ({uri:'file://' + path}),
      writeFile: async ({path,data}) => { if (state.failWrites) throw new Error('full'); state.files.set(path,data); },
      readFile: async ({path}) => { if (!state.files.has(path)) throw new Error('missing'); return {data:state.files.get(path)}; },
      readdir: async ({path}) => ({files: [...state.files.keys()].filter(file => file.startsWith(path + '/'))
        .map(file => ({name:file.slice(path.length + 1)}))})
    };`,
  "./api": "export const getServerStorageKey = () => globalThis.__editedCoverCache.server; export const getServerUrl = () => '';",
  "./backgroundDownloads": "export const cancelBackgroundBookDownload = null, getActiveBackgroundDownloadJobIds = null, getBackgroundBookDownloadStatus = null, runBackgroundBookDownload = null;",
  "./mediaFiles": "export const fileExtension = () => ''; export const storedMediaExtension = value => value;",
  "./companionCache": "export const revalidatedCompanion = null;",
  "./offlineDownload": "export const downloadWebBook = null;"
};
mockSourceImports("offline.ts", mocks);
const offline = await import("../src/offline.ts");

function fixture() {
  files.clear();
  state.server = "server-a";
  state.failWrites = false;
  let books: Book[] = library(2).map(book => ({ ...book, source: "server", hasCoverOverride: true,
    coverArtUrl: `/api/books/${book.id}/cover?v=old`, coverArtContentType: "image/png" }));
  books.push({ ...library(1)[0], id: "device-book", source: "device" });
  let userId = "owner";
  const slots: unknown[] = [];
  let index = 0;
  const useState = (initial: unknown) => {
    const slot = index++;
    if (!(slot in slots)) slots[slot] = initial;
    return [slots[slot], (value: unknown) => { slots[slot] = typeof value === "function" ? value(slots[slot]) : value; }];
  };
  const writes: string[] = [];
  const api = {
    getServerStorageKey: () => state.server,
    updateBookMetadata: async (_id: string, update: object) => ({ ...books[0], ...update }),
    uploadBookCover: async () => { writes.push("upload"); return { ...books[0], coverArtUrl: "/cover?v=new" }; },
    removeBookCover: async () => { writes.push("remove"); return { ...books[0], hasCoverOverride: false, coverArtUrl: null, coverArtContentType: null }; }
  };
  const hook = loadHook("useMetadataEditor", {
    react: { useState, useRef: (value: unknown) => useState({current:value})[0], useEffect: () => {} },
    "./metadataEditor": { metadataEditorFromBook: (book: Book) => ({title:book.title}), metadataUpdateFromEditor: (form: unknown) => form },
    // Read through `api` on each call so a test can swap a method after load.
    "./api": {
      getServerStorageKey: () => api.getServerStorageKey(),
      updateBookMetadata: (id: string, update: object) => api.updateBookMetadata(id, update),
      uploadBookCover: () => api.uploadBookCover(),
      removeBookCover: () => api.removeBookCover()
    },
    "./bookCover": bookCover, "./offline": offline,
    "./formatting": { errorMessage: (error: Error) => error.message }
  });
  const render = () => { index = 0; return hook({books, currentUserId:userId, selectedBook:books[0],
    setBooks: (update: (books: Book[]) => Book[]) => { books = update(books); }}); };
  render().openMetadataEditor(books[0]);
  const audioPath = `offline-media/server-a/${books[0].id}/track.wav`;
  files.set(audioPath, "original audio");
  files.set(`offline-media/server-a/${books[0].id}/cover-old.png`, "old artwork");
  return {render, api, writes, audioPath, books: () => books,
    changeUser: () => { userId = "other-owner"; render(); },
    advance: () => { books = books.map(book => ({...book, progress:{...book.progress!, bookPositionSeconds:180}})); render(); }};
}

for (const operation of ["replace", "restore"] as const) {
  test(`${operation} survives offline catalogue reload without changing downloaded audio or live progress`, async () => {
    const f = fixture();
    await offline.cacheLibrary("owner", f.books().filter(book => book.source !== "device"));
    if (operation === "restore") f.render().removeCover();
    else f.render().chooseCover(new File(["cover"], "cover.png", {type:"image/png"}));
    f.api.updateBookMetadata = async () => {
      const stale = {...f.books()[0]};
      f.advance();
      return stale;
    };
    await f.render().saveMetadata({preventDefault() {}});
    const reloaded = await offline.getCachedLibrary("owner");
    assert.equal(reloaded.length, 2, "device-only books stay in their own catalogue");
    assert.equal(reloaded[0].coverArtUrl, operation === "restore" ? null : "/cover?v=new");
    assert.equal(reloaded[0].hasCoverOverride, operation !== "restore");
    assert.equal(reloaded[0].progress?.bookPositionSeconds, 180);
    if (operation === "restore") assert.equal(await offline.getOfflineCoverUrl(reloaded[0], true), null);
    assert.equal(files.get(f.audioPath), "original audio");
    assert.equal(f.render().metadataEditOpen, false);
  });
}

test("a failed offline catalogue write leaves a retryable warning after the server saves", async () => {
  const f = fixture();
  f.render().removeCover();
  state.failWrites = true;
  await f.render().saveMetadata({preventDefault() {}});
  assert.deepEqual(f.writes, ["remove"]);
  assert.equal(f.books()[0].coverArtUrl, null);
  assert.match(f.render().metadataError ?? "", /saved on the server.*offline library/);
  state.failWrites = false;
  await f.render().saveMetadata({preventDefault() {}});
  assert.equal((await offline.getCachedLibrary("owner"))[0].coverArtUrl, null);
  assert.equal(f.render().metadataEditOpen, false);
});

for (const boundary of ["server", "user"] as const) {
  test(`switching ${boundary} during Save Info cannot write the next scope or send its cover`, async () => {
    const f = fixture();
    f.render().removeCover();
    f.api.updateBookMetadata = async () => {
      if (boundary === "server") state.server = "server-b";
      else f.changeUser();
      return f.books()[0];
    };
    await f.render().saveMetadata({preventDefault() {}});
    assert.deepEqual(f.writes, []);
    assert.equal([...files.keys()].some(path => path.endsWith(".json")), false);
  });
}

test("a shelf cover is kept on the device and replaced when its revision changes", async () => {
  files.clear();
  state.server = "server-a";
  const realFetch = globalThis.fetch;
  let fetches = 0;
  globalThis.fetch = (async () => {
    fetches += 1;
    return new Response(new Uint8Array([1, 2, 3]), { headers: { "content-type": "image/png" } });
  }) as typeof fetch;
  try {
    const book: Book = { ...library(1)[0], source: "server", coverArtUrl: "/api/books/b/cover?v=one", coverArtContentType: "image/png" };
    assert.equal(await offline.getOfflineCoverUrl(book, false), null);
    await offline.cacheShelfCover(book, "https://server/cover?v=one&token=a");
    const first = await offline.getOfflineCoverUrl(book, false);
    assert.match(first ?? "", /cover-cache\/server-a\/.*-one\.png$/);
    state.probes.length = 0;
    assert.equal(await offline.getOfflineCoverUrl(book, true), first);
    assert.equal(state.probes.some(path => path.startsWith("offline-media/")), false,
      "a saved shelf cover needs no audio-directory probes or legacy migration");
    // A new session token is the same cover; nothing is fetched again.
    await offline.cacheShelfCover(book, "https://server/cover?v=one&token=b");
    assert.equal(fetches, 1);
    const replaced = { ...book, coverArtUrl: "/api/books/b/cover?v=two" };
    await offline.cacheShelfCover(replaced, "https://server/cover?v=two&token=b");
    assert.match(await offline.getOfflineCoverUrl(replaced, false) ?? "", /-two\.png$/);
    assert.equal(await offline.getOfflineCoverUrl(book, false), null, "the earlier revision is removed");

    // Thumbnail and display variants coexist for the same revision, and a
    // revision bump evicts both variants of the previous revision.
    await offline.cacheShelfCover(replaced, "https://server/cover?v=two&size=thumb&token=b", "thumb");
    assert.match(await offline.getOfflineCoverUrl(replaced, false, "thumb") ?? "", /-two-thumb\.jpg$/);
    assert.match(await offline.getOfflineCoverUrl(replaced, false, "display") ?? "", /-two\.png$/);
    const third = { ...book, coverArtUrl: "/api/books/b/cover?v=three" };
    await offline.cacheShelfCover(third, "https://server/cover?v=three&size=thumb&token=b", "thumb");
    assert.match(await offline.getOfflineCoverUrl(third, false, "thumb") ?? "", /-three-thumb\.jpg$/);
    assert.equal(await offline.getOfflineCoverUrl(replaced, false, "thumb"), null);
    assert.equal(await offline.getOfflineCoverUrl(replaced, false, "display"), null);

    // A book only seen on the shelf has just the thumbnail. Its page keeps
    // loading the large cover first, and falls back to the thumbnail offline.
    assert.equal(await offline.getOfflineCoverUrl(third, false, "display"), null);
    assert.match(await offline.getOfflineCoverUrl(third, true, "display") ?? "", /-three-thumb\.jpg$/);
  } finally {
    globalThis.fetch = realFetch;
  }
});

test("switching servers while a cover is fetched cannot clean up the next server's artwork", async () => {
  files.clear();
  state.server = "server-a";
  const realFetch = globalThis.fetch;
  const otherCover = "cover-cache/server-b/book-0-previous.png";
  files.set(otherCover, "other server artwork");
  globalThis.fetch = (async () => {
    state.server = "server-b";
    return new Response(new Uint8Array([1, 2, 3]), { headers: { "content-type": "image/png" } });
  }) as typeof fetch;
  try {
    const book = { ...library(1)[0], coverArtUrl: "/cover?v=one", coverArtContentType: "image/png" };
    await offline.cacheShelfCover(book, "https://server-a/cover?v=one");
    assert.equal(files.get(otherCover), "other server artwork");
    assert.equal([...files.keys()].some(path => path.startsWith("cover-cache/server-a/") && path.endsWith("-one.png")), true);
  } finally {
    globalThis.fetch = realFetch;
    state.server = "server-a";
  }
});
