import assert from "node:assert/strict";
import test from "node:test";
import { EtagCache } from "../src/etagCache.ts";
import {
  createResponseSnapshots,
  keepSnapshot,
  loadSnapshot,
  SYNC_MAP_PLACES,
  type ResponseSnapshot
} from "../src/responseSnapshots.ts";

function fixture() {
  const records = new Map<string, unknown>();
  const context = { server: "server-a", user: "reader" as string | null };
  const store = createResponseSnapshots({
    read: async (key) => records.get(key),
    write: async (key, snapshot) => { records.set(key, snapshot); },
    remove: async (key) => { records.delete(key); },
    removePrefix: async (prefix) => { for (const key of [...records.keys()]) if (key.startsWith(prefix)) records.delete(key); }
  }, () => context.server, () => context.user);
  return { records, context, store };
}

test("only the launch-time answers are kept, per server and account", () => {
  const { context, store } = fixture();
  const feed = store.keyFor("/api/activity/finishes");
  const catalogue = store.keyFor("/api/libation/books");
  assert.ok(feed && catalogue);
  assert.equal(store.keyFor("/api/books/b1/clips"), null);
  assert.equal(store.keyFor("/api/auth/me"), null);
  context.user = "other";
  assert.notEqual(store.keyFor("/api/libation/books"), catalogue);
  context.server = "server-b";
  assert.notEqual(store.keyFor("/api/libation/books"), catalogue);
  context.user = null;
  assert.equal(store.keyFor("/api/libation/books"), null, "nothing is kept without a known account");
});

test("a kept answer seeds the next launch's first request", async () => {
  const { store } = fixture();
  const key = store.keyFor("/api/libation/books")!;
  await keepSnapshot(store, key, "\"v1\"", [{ asin: "A" }], null);
  const kept = await loadSnapshot(store, key);
  assert.deepEqual(kept, { etag: "\"v1\"", value: [{ asin: "A" }] });
  // A fresh run's memory cache is empty, so the copy goes in as a seed.
  const memory = new EtagCache();
  memory.seed("scope", "/api/libation/books", kept!.etag, kept!.value);
  assert.equal(memory.get("scope", "/api/libation/books")?.etag, "\"v1\"");
});

test("answers that cannot be revalidated or are too large are not kept", async () => {
  const { records, store } = fixture();
  const key = store.keyFor("/api/activity/finishes")!;
  assert.equal(await keepSnapshot(store, key, "\"v1\"", { finishes: [] }, null), "\"v1\"");
  assert.equal(records.size, 1);
  // An older server sends no ETag: the earlier copy no longer describes it.
  assert.equal(await keepSnapshot(store, key, null, { finishes: [] }, "\"v1\""), null);
  assert.equal(records.size, 0);
  assert.equal(await keepSnapshot(store, key, "\"big\"", { text: "x".repeat(200) }, undefined, 100), null);
  assert.equal(records.size, 0);
});

test("a server that sends no ETag costs no storage writes", async () => {
  const { store } = fixture();
  const key = store.keyFor("/api/activity/finishes")!;
  let touched = 0;
  const counting = { ...store, save: async () => { touched += 1; }, remove: async () => { touched += 1; } };
  assert.equal(await keepSnapshot(counting, key, null, {}, null), null);
  assert.equal(await keepSnapshot(counting, key, null, {}, null), null);
  assert.equal(touched, 0, "nothing stored, nothing to remove");
  // Unknown storage is cleared once, and then known to be empty.
  assert.equal(await keepSnapshot(counting, key, null, {}, undefined), null);
  assert.equal(touched, 1);
});

test("an unchanged answer is not written again", async () => {
  const { store } = fixture();
  const key = store.keyFor("/api/activity/finishes")!;
  let writes = 0;
  const counting = { ...store, save: async (k: string, s: ResponseSnapshot) => { writes += 1; await store.save(k, s); } };
  await keepSnapshot(counting, key, "\"v1\"", {}, null);
  await keepSnapshot(counting, key, "\"v1\"", {}, "\"v1\"");
  assert.equal(writes, 1);
  await keepSnapshot(counting, key, "\"v2\"", {}, "\"v1\"");
  assert.equal(writes, 2);
});

test("unreadable or slow storage only costs the head start", async () => {
  const { store } = fixture();
  const key = store.keyFor("/api/activity/finishes")!;
  const failing = { ...store, load: async () => { throw new Error("IndexedDB unavailable"); } };
  assert.equal(await loadSnapshot(failing, key), undefined, "unknown, not empty");
  const hanging = { ...store, load: () => new Promise<ResponseSnapshot | null>(() => {}) };
  assert.equal(await loadSnapshot(hanging, key, 5), undefined);
  assert.equal(await loadSnapshot(store, key), null, "nothing kept yet");
  const broken = { ...store, save: async () => { throw new Error("quota"); } };
  assert.equal(await keepSnapshot(broken, key, "\"v1\"", {}, null), undefined);
  // Malformed records read as nothing.
  const { records, store: other } = fixture();
  records.set(key, { etag: "", value: 1 });
  assert.equal(await other.load(key), null);
  records.set(key, "garbage");
  assert.equal(await other.load(key), null);
});

test("signing out drops every kept answer for that server only", async () => {
  const { records, context, store } = fixture();
  await keepSnapshot(store, store.keyFor("/api/activity/finishes")!, "\"a\"", {}, null);
  context.user = "other";
  await keepSnapshot(store, store.keyFor("/api/libation/books")!, "\"b\"", [], null);
  context.server = "server-b";
  await keepSnapshot(store, store.keyFor("/api/libation/books")!, "\"c\"", [], null);
  records.set("server-a:library:reader", { books: [] });
  context.server = "server-a";
  await store.forget();
  assert.deepEqual([...records.keys()].sort(), ["server-a:library:reader", "server-b:response:other:/api/libation/books"]);
});

test("sync maps are kept for a few books, never one in place of another", async () => {
  const { records, context, store } = fixture();
  context.server = "https://host/api/books/proxy";
  const keys = Array.from({ length: 50 }, (_, book) => store.keyFor(`/api/books/book-${book}/sync?words=0`)!);
  assert.equal(new Set(keys).size, 50);
  let kept = 0;
  for (const [book, key] of keys.entries()) {
    await store.save(key, { etag: `"${book}"`, value: { book } });
    assert.deepEqual(await store.load(key), { etag: `"${book}"`, value: { book } });
  }
  for (const [book, key] of keys.entries()) {
    const found = await store.load(key);
    if (found) { kept += 1; assert.deepEqual(found.value, { book }); }
  }
  assert.equal(kept, records.size);
  assert.ok(kept > 1 && kept <= SYNC_MAP_PLACES);

  // The whole map belongs to downloaded books, and a chapter's words to the reader.
  assert.equal(store.keyFor("/api/books/book-1/sync"), null);
  assert.equal(store.keyFor("/api/books/book-1/sync?href=c1.xhtml"), null);
  context.user = "other";
  for (let book = 0; book < 50; book += 1) {
    assert.equal(await store.load(store.keyFor(`/api/books/book-${book}/sync?words=0`)!), null);
  }
  await store.forget();
  assert.equal(records.size, 0);
});
