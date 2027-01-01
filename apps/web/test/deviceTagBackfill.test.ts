import assert from "node:assert/strict";
import test from "node:test";
import { mockSourceImports } from "./sourceMocks.mjs";
import { library } from "./performance/fixtures.ts";

const state = { fail: false, reads: 0, onRead: () => {} };
mockSourceImports("localLibrary.ts", {
  "@capacitor/core": "export const Capacitor = { isNativePlatform: () => true, convertFileSrc: value => value };",
  "@capacitor/filesystem": `export const Directory = { Data: 'DATA' };
    export const Filesystem = {
      getUri: async ({path}) => ({uri: path}),
      stat: async () => ({size: 16})
    };`,
  "@capawesome/capacitor-file-picker": "export const FilePicker = {};",
  "./giftDeviceImport": "export const removeGiftImport = null;",
  "./giftLibraryIndex": "export const recoverGiftIndex = null;",
  "./libraryMerge": "export const mergeLibraryBooks = null, libraryAfterUpload = null;",
  "./mediaFiles": "export const storedMediaExtension = value => value, isSupportedAudioFileName = () => true;"
});

let launchId = 0;
async function load() {
  const entry = new URL("../src/localLibrary.ts", import.meta.url);
  entry.searchParams.set("launch", String(++launchId));
  const module = await import(entry.href) as typeof import("../src/localLibrary.ts");
  // A second shelf refresh during a scan must see the same results without
  // reading every track again.
  const [first, second] = await Promise.all([
    module.backfillDeviceLibraryMetadata(),
    module.backfillDeviceLibraryMetadata()
  ]);
  assert.equal(second, first);
}

test("only successfully checked device books skip later tag reads, and removals win", async t => {
  const key = "operalibre.deviceLibrary.v1";
  const original = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  const books = library(2).map((book, i) => ({
    ...book, author: null, id: i === 0 ? "device:a" : "device:gift:b",
    tracks: book.tracks.map(track => ({ ...track, localFilePath: track.fileName }))
  }));
  const data = new Map([[key, JSON.stringify(books)]]);
  Object.defineProperty(globalThis, "localStorage", {
    value: { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => data.set(k, v) },
    configurable: true
  });
  t.after(() => {
    if (original) Object.defineProperty(globalThis, "localStorage", original);
    else Reflect.deleteProperty(globalThis, "localStorage");
  });
  t.mock.method(globalThis, "fetch", async () => {
    state.reads++;
    state.onRead();
    if (state.fail) throw Error("temporary read failure");
    return new Response(new Uint8Array(16), { status: 206, headers: { "Content-Length": "16" } });
  });
  state.fail = true;
  await load();
  assert.equal(state.reads, 2);
  state.fail = false;
  await load();
  assert.equal(state.reads, 4);
  await load();
  assert.equal(state.reads, 4);
  assert.deepEqual(JSON.parse(data.get(key)!)[1], books[1]);

  data.set(key, JSON.stringify(books));
  state.onRead = () => data.set(key, "[]");
  await load();
  assert.equal(data.get(key), "[]");
});
