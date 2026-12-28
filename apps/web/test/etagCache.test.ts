import assert from "node:assert/strict";
import test from "node:test";
import { ConditionalCaches, EtagCache, PER_ITEM_MAX_ENTRIES, SYNC_MAP_MAX_ENTRIES } from "../src/etagCache.ts";

test("EtagCache isolates scopes, returns cached values, and evicts oldest entries by LRU", () => {
  const cache = new EtagCache(2);
  cache.set("server-a\ntoken-1", "/api/books", '"v1"', ["a"]);
  cache.set("server-b\ntoken-2", "/api/books", '"v2"', ["b"]);

  assert.deepEqual(cache.get("server-a\ntoken-1", "/api/books"), { etag: '"v1"', value: ["a"] });
  assert.deepEqual(cache.get("server-b\ntoken-2", "/api/books"), { etag: '"v2"', value: ["b"] });

  // Touch server-a so server-b becomes least recently used.
  cache.get("server-a\ntoken-1", "/api/books");
  cache.set("server-a\ntoken-1", "/api/books/1/sync", '"s1"', { version: 2 });

  assert.ok(cache.get("server-a\ntoken-1", "/api/books"));
  assert.ok(cache.get("server-a\ntoken-1", "/api/books/1/sync"));
  assert.equal(cache.get("server-b\ntoken-2", "/api/books"), undefined);
});

test("EtagCache.seed populates cold-boot snapshots without overwriting fresher entries", () => {
  const cache = new EtagCache(4);
  cache.seed("scope", "/api/books", ' "cold" ', ["cached"]);
  assert.deepEqual(cache.get("scope", "/api/books"), { etag: '"cold"', value: ["cached"] });

  cache.set("scope", "/api/books", '"live"', ["fresh"]);
  cache.seed("scope", "/api/books", '"older"', ["stale"]);
  assert.deepEqual(cache.get("scope", "/api/books"), { etag: '"live"', value: ["fresh"] });

  cache.clear();
  assert.equal(cache.get("scope", "/api/books"), undefined);
});

test("ConditionalCaches keeps only a couple of sync maps without evicting the listing", () => {
  const caches = new ConditionalCaches();
  caches.for("/api/books").set("scope", "/api/books", '"list"', ["book"]);
  for (const id of ["a", "b", "c"]) {
    const path = `/api/books/${id}/sync`;
    caches.for(path).set("scope", path, `"${id}"`, { id });
  }

  assert.equal(SYNC_MAP_MAX_ENTRIES, 2);
  assert.equal(caches.for("/api/books/a/sync").get("scope", "/api/books/a/sync"), undefined);
  assert.ok(caches.for("/api/books/b/sync").get("scope", "/api/books/b/sync"));
  assert.ok(caches.for("/api/books/c/sync").get("scope", "/api/books/c/sync"));
  assert.deepEqual(caches.for("/api/books").get("scope", "/api/books"), { etag: '"list"', value: ["book"] });

  caches.clear();
  assert.equal(caches.for("/api/books").get("scope", "/api/books"), undefined);
  assert.equal(caches.for("/api/books/c/sync").get("scope", "/api/books/c/sync"), undefined);
});

test("a map without its words is cached as a sync map, apart from the whole one", () => {
  const caches = new ConditionalCaches();
  const [whole, wordless] = ["/api/books/a/sync", "/api/books/a/sync?words=0"];
  assert.equal(caches.for(wordless), caches.for(whole));
  assert.notEqual(caches.for(wordless), caches.for("/api/books"));
  caches.for(wordless).set("scope", wordless, '"light"', {});
  assert.equal(caches.for(whole).get("scope", whole), undefined);
});

test("per-book answers and job polls never evict the listing or the catalogue", () => {
  const caches = new ConditionalCaches();
  caches.for("/api/books").set("scope", "/api/books", '"list"', ["book"]);
  caches.for("/api/libation/books").set("scope", "/api/libation/books", '"catalogue"', []);
  for (let index = 0; index < PER_ITEM_MAX_ENTRIES * 2; index += 1) {
    for (const path of [`/api/books/b${index}/clips`, `/api/books/b${index}/rating`, `/api/books/b${index}/chapter-notes`, `/api/jobs/j${index}`]) {
      caches.for(path).set("scope", path, '"x"', {});
    }
  }
  assert.ok(caches.for("/api/books").get("scope", "/api/books"));
  assert.ok(caches.for("/api/libation/books").get("scope", "/api/libation/books"));
  const last = `/api/books/b${PER_ITEM_MAX_ENTRIES * 2 - 1}/rating`;
  assert.ok(caches.for(last).get("scope", last));
  assert.equal(caches.for("/api/books/b0/clips").get("scope", "/api/books/b0/clips"), undefined);
  // The job list and the listing itself stay in the shared cache.
  assert.equal(caches.for("/api/jobs?kind=libation"), caches.for("/api/books"));
  caches.clear();
  assert.equal(caches.for(last).get("scope", last), undefined);
});
