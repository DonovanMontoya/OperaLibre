import assert from "node:assert/strict";
import test from "node:test";
import type { Book } from "../src/types.ts";
import { loadHook } from "./hookHarness.ts";
import { mockSourceImports } from "./sourceMocks.mjs";

mockSourceImports("giftDeviceImport.ts", {
  "./giftNativePlugin.ts": `export const nativeGift = {
    extract: async ({ giftId }) => ({ directory: "device-library/gift-" + giftId })
  };`
});
const gifts = await import("../src/giftDeviceImport.ts");
const local = await import("../src/localLibrary.ts");

test("a native import reaches the mounted shelf and survives a listing already in flight", async t => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  const values = new Map<string, string>();
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => values.set(key, value),
    removeItem: (key: string) => values.delete(key)
  } });
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, "localStorage", previous);
    else Reflect.deleteProperty(globalThis, "localStorage");
  });
  const ref = <T>(current: T) => ({ current });
  const noop = () => {};
  const pending = Promise.withResolvers<Book[]>();
  let requests = 0;
  let shelf: Book[] = [];
  let unmount: (() => void) | undefined;
  const { loadBooks } = loadHook("useLibrary", {
    react: { useRef: ref, useCallback: (fn: unknown) => fn, useEffect: (subscribe: () => () => void) => { unmount = subscribe(); } },
    "./localLibrary": { ...local, migrateDeviceLibraryFileExtensions: noop, backfillDeviceLibraryMetadata: noop },
    "./giftDeviceImport": gifts,
    "./api": { getBooks: () => { requests++; return pending.promise; }, getServerStorageKey: () => "server" },
    "./appStorage": {}, "./startup": {}, "./progressSeekIntent": {}, "./reliability": {},
    "./offline": { cacheLibrary: noop }
  })({
    native: true, localMode: false, isOperaLibre: false, currentUser: { id: "reader" },
    libraryRequestGenerationRef: ref(0), libraryRetryTimerRef: ref(null), initialLibraryHydrated: ref(true),
    nativeAudioRef: ref(true), nativePlaybackPlayingRef: ref(false), setError: noop, setIsLoading: noop,
    setBooks: (update: Book[] | ((current: Book[]) => Book[])) => {
      shelf = typeof update === "function" ? update(shelf) : update;
    },
    setSelectedBookId: noop, setPlaybackBookId: noop, reconcileServerBookGains: noop, setIsOffline: noop, onServerReachable: noop
  });
  t.after(() => unmount?.());
  const load = loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  const track = { name: "audio.mp3", size: 42, kind: "audio" as const, sha256: "a".repeat(64) };
  const id = "gift____________";
  await assert.rejects(gifts.importNativeGift(id, [], { title: "Incomplete" }));
  assert.equal(shelf.length, 0);
  assert.equal(await gifts.importNativeGift(id, [track], { title: "From a friend" }), "imported");
  assert.equal(shelf[0]?.tracks[0]?.localFilePath, `device-library/gift-${id}/audio.mp3`);
  pending.resolve([]);
  await load;
  assert.equal(shelf[0]?.title, "From a friend");
  assert.equal(await gifts.importNativeGift(id, [track], { title: "From a friend" }), "duplicate");
  assert.equal(shelf.length, 1);
  assert.equal(requests, 1);
  unmount?.();
  await gifts.importNativeGift("other___________", [track], { title: "Second book" });
  assert.equal(shelf.length, 1);
  assert.equal(local.getDeviceBooks().length, 2);
});
