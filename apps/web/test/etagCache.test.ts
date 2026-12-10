import assert from "node:assert/strict";
import test from "node:test";
import { EtagCache } from "../src/etagCache.ts";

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
