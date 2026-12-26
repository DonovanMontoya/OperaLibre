// node --test verify_dom_hosts.mjs. Feed actual DOM messages to the host without a browser.
import assert from "node:assert/strict";
import test from "node:test";
import { open } from "./host/host.js";

test("dropping a subtree releases every size observer before any font event", async t => {
  const watched = new Set();
  let observed = 0;
  globalThis.ResizeObserver = class {
    observe(node) { watched.add(node); observed++; }
    unobserve(node) { watched.delete(node); }
  };
  globalThis.document = {
    documentElement: {}, querySelector: () => null,
    createElement: () => ({ remove() {}, insertBefore() {} }),
  };
  globalThis.location = new URL("https://books.test");
  globalThis.navigator ??= {};
  globalThis.matchMedia = () => ({ matches: false });
  globalThis.addEventListener = () => {};
  globalThis.confirm = () => true;
  const word = s => [s.length, ...Buffer.from(s)];
  const size = (id, parent) => [1, id, ...word("div"), 7, id, ...word("size"), 8, parent, id, 0];
  const mount = [...size(1, 0), ...size(2, 1)];
  const drop = [9, 1, 2, 2];
  // The synchronous reply starts the next render after both observers have been installed.
  const next = [10, 1, ...word("confirm"), ...word("{}")];
  const frames = Array.from({ length: 20 }, () => [[...mount, ...next], [...drop, ...next]]).flat();
  frames.push([...mount, ...drop]); // removed before deferred observe() runs
  const memory = new Uint8Array(131072);
  const exports = {
    memory, blood_alloc: () => 0, blood_free() {}, page_open: () => 1, page_answer() {},
    page_take(_, at, capacity) {
      const length = frames[0].length;
      if (capacity >= length) memory.set(frames.shift(), at);
      return length;
    },
  };
  t.mock.method(WebAssembly, "instantiateStreaming", async () => ({ instance: { exports } }));
  await open(null, { insertBefore() {} });
  assert.equal(frames.length, 0);
  assert.equal(observed, 40);
  assert.equal(watched.size, 0);
});
