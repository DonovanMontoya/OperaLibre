import assert from "node:assert/strict";
import test from "node:test";
import { mockSourceImports } from "./sourceMocks.mjs";

mockSourceImports("localLibrary.ts", {
  "@capacitor/core": "export const Capacitor = { isNativePlatform: () => true, convertFileSrc: value => value };",
  "@capacitor/filesystem": `export const Directory = { Data: "DATA" };
    export const Filesystem = {
      mkdir: async () => {},
      getUri: async ({path}) => ({uri: path}),
      stat: async () => ({size: 16}),
      writeFile: async ({data}) => globalThis.__importEvents.push(atob(data))
    };`,
  "@capawesome/capacitor-file-picker": "export const FilePicker = { copyFile: async () => {} };",
  "./giftDeviceImport": "export const removeGiftImport = null;",
  "./giftLibraryIndex": "export const recoverGiftIndex = null;",
  "./libraryMerge": "export const mergeLibraryBooks = null, libraryAfterUpload = null;",
  "./audioTags": `export const rangeSource = path => path;
    export const inspectAudioFileTags = async path => {
      if (path.endsWith("0001.mp3")) return null;
      const second = path.endsWith("0002.mp3");
      return {
        album: "Later album", author: "Later author", genres: [], rawFields: [], durationSeconds: 30,
        cover: { bytes: new TextEncoder().encode(second ? "first" : "later"),
          contentType: second ? "image/png" : "image/jpeg" }
      };
    };`
});
const { importDeviceAudioFiles } = await import("../src/localLibrary.ts");

test("an untagged first track keeps the book title fallback and the first later cover", async t => {
  const events: (number | string)[] = [];
  for (const [key, value] of Object.entries({
    __importEvents: events,
    localStorage: { getItem: () => null, setItem: () => {} },
    Audio: class { removeAttribute() {} load() {} },
    window: { setTimeout: (finish: () => void) => finish() }
  })) {
    const previous = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, { value, configurable: true });
    t.after(() => {
      if (previous) Object.defineProperty(globalThis, key, previous);
      else Reflect.deleteProperty(globalThis, key);
    });
  }
  const files = [10, 1, 2].map(n => ({ name: `Story part ${n}.mp3`, path: `picked/${n}` }));
  const book = await importDeviceAudioFiles(files, done => events.push(done));
  assert.equal(book.title, "Story");
  assert.equal(book.author, null);
  assert.equal(book.tracks[1].fileName, "Story part 2.mp3");
  assert.equal(book.tracks[1].metadata?.album, "Later album");
  assert.equal(book.coverArtContentType, "image/png");
  assert.match(book.localCoverPath ?? "", /\/cover\.png$/);
  assert.deepEqual(events, [1, 2, 3, "first"]);
});
