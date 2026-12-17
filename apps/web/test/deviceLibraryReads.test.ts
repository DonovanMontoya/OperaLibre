import assert from "node:assert/strict";
import test, { type TestContext } from "node:test";
import { loadHook } from "./hookHarness.ts";

function mockStorage(t: TestContext, getItem: (key: string) => string | null) {
  const previous = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
  Object.defineProperty(globalThis, "localStorage", { configurable: true, value: { getItem } });
  t.after(() => {
    if (previous) Object.defineProperty(globalThis, "localStorage", previous);
    else Reflect.deleteProperty(globalThis, "localStorage");
  });
}

test("a shelf refresh reads the device position document once and later replays see new writes", t => {
  let reads = 0;
  let position = 42;
  mockStorage(t, () => {
    reads++;
    return JSON.stringify({ a: { positionSeconds: position }, b: { positionSeconds: 120 } });
  });
  const getProgress = loadHook("localLibrary", {
    "@capawesome/capacitor-file-picker": {}, "@capacitor/core": {}, "@capacitor/filesystem": {},
    "./mediaFiles": {}, "./libraryMerge": {}, "./giftLibraryIndex": {}, "./giftDeviceImport": {}, "./reliability.ts": {}
  }, "getDeviceProgress") as typeof import("../src/localLibrary.ts").getDeviceProgress;
  const batch = {};
  assert.equal(getProgress("a", batch)?.positionSeconds, 42);
  assert.equal(getProgress("b", batch)?.positionSeconds, 120);
  assert.equal(getProgress("missing", batch), null);
  assert.equal(reads, 1);
  position = 65;
  assert.equal(getProgress("a")?.positionSeconds, 65);
  assert.equal(getProgress("a", {})?.positionSeconds, 65);
});
