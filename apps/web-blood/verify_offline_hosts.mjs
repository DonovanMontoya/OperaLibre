// node --test verify_offline_hosts.mjs. Exercise both hosts through the page protocol, without a server or a real library.
import assert from "node:assert/strict";
import test from "node:test";
import { open } from "./host/host.js";

globalThis.document = { documentElement: {}, querySelector: () => null };
globalThis.location = new URL("https://books.test");
globalThis.navigator ??= {};
globalThis.matchMedia = () => ({ matches: false });
globalThis.addEventListener = () => {};
globalThis.ResizeObserver = class {};

// A single data store with IndexedDB's structured cloning and transaction completion.
const data = new Map();
globalThis.indexedDB = {
  open() {
    const request = { result: { transaction() {
      const tx = { objectStore: () => ({
        get: key => ({ result: structuredClone(data.get(key)) }),
        put: (value, key) => { data.set(key, structuredClone(value)); return { result: key }; }
      }) };
      queueMicrotask(() => tx.oncomplete());
      return tx;
    } } };
    queueMicrotask(() => request.onsuccess());
    return request;
  }
};

// The page sends bytes to hold (11) followed by a single request (10). See dom/page.blood.
function text(s) {
  const bytes = Buffer.from(s);
  assert.ok(bytes.length < 128);
  return [bytes.length, ...bytes];
}
async function ask(t, what, details, held) {
  const memory = new Uint8Array(131072);
  let changes = [...(held ? [11, ...text("books"), ...text(held)] : []), 10, 1, ...text(what), ...text(JSON.stringify(details))];
  let answer;
  const done = new Promise(resolve => { answer = resolve; });
  const exports = {
    memory, blood_alloc: () => 0, blood_free() {}, page_open: () => 1,
    page_take(_, at, room) {
      const n = changes.length;
      if (room >= n) { memory.set(changes, at); changes = []; }
      return n;
    },
    page_answer(_, id, now, status, tag, wait, at, n) {
      const bytes = Buffer.from(memory.buffer, at, n);
      answer([status, bytes.toString("utf8", tag), bytes.toString("utf8", 0, tag)]);
    }
  };
  const stub = t.mock.method(WebAssembly, "instantiateStreaming", async () => ({ instance: { exports } }));
  try { await open(null, {}); return await done; } finally { stub.mock.restore(); }
}

const key = "s:library:u", path = "media/library.json", books = [{ id: "a", title: "Café" }], etag = '"v1"';
for (const phone of [false, true]) {
  const host = phone ? "phone" : "browser";
  const get = t => phone ? ask(t, "phone", { do: "library", key, path }) : ask(t, "get", { key });
  test(host + " writes the same snapshot React reads, even without native storage", async t => {
    globalThis.Capacitor = { async nativePromise() { throw Error("storage unavailable"); } };
    data.clear();
    const put = { key, hold: "books", at: 42, etag };
    const result = await ask(t, phone ? "phone" : "put", phone ? { ...put, do: "shelve", path } : put, JSON.stringify(books));
    assert.equal(result[0], 1);
    assert.deepEqual(data.get(key), { cachedAt: 42, etag, books });
    assert.deepEqual(await get(t), [1, JSON.stringify(books), etag]);
  });
  test(host + " still reads a byte snapshot", async t => {
    data.set(key, { cachedAt: 41, etag, bytes: new TextEncoder().encode(JSON.stringify(books)).buffer });
    assert.deepEqual(await get(t), [1, JSON.stringify(books), etag]);
  });
  test(host + " keeps the old catalogue if the new response is invalid", async t => {
    data.set(key, { cachedAt: 41, etag, books });
    for (const bad of ["[", "{}"]) {
      const put = { key, hold: "books", at: 42, etag };
      const [status] = await ask(t, phone ? "phone" : "put", phone ? { ...put, do: "shelve", path } : put, bad);
      assert.equal(status, 0);
      assert.deepEqual(data.get(key), { cachedAt: 41, etag, books });
    }
  });
}

test("a missing legacy folder is harmless but a refused removal is reported", async t => {
  globalThis.Capacitor = {
    async nativePromise(name, method, { path }) {
      assert.equal(name, "Filesystem");
      assert.equal(method, "rmdir");
      if (path === "current") throw Error("Permission denied");
      if (path === "legacy") throw Object.assign(Error("Missing"), { code: "OS-PLUG-FILE-0008" });
      throw Error("File does not exist.");
    }
  };
  const all = ["current", "legacy", "older"].map(path => ["rmdir", path]);
  const [status, result] = await ask(t, "phone", { do: "disk", all });
  assert.equal(status, 1);
  assert.deepEqual(JSON.parse(result), [[false, "Permission denied"], [true, null], [true, null]]);
});
