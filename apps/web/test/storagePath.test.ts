import assert from "node:assert/strict";
import test from "node:test";
import { safePathSegment } from "../src/storagePath.ts";

test("path segments keep well-formed ids as they are", () => {
  // Existing downloads sit under these names, so they must never change.
  assert.equal(safePathSegment("b7c1e0d2-4a5f-4c8e-9d3a-0f1e2d3c4b5a"), "b7c1e0d2-4a5f-4c8e-9d3a-0f1e2d3c4b5a");
  assert.equal(safePathSegment("book_12.v2"), "book_12.v2");
  assert.equal(safePathSegment(".hidden"), ".hidden");
  assert.equal(safePathSegment("a..b"), "a..b");
});

test("path segments cannot be empty or name the current or parent directory", () => {
  assert.equal(safePathSegment(".."), "__");
  assert.equal(safePathSegment("."), "_");
  assert.equal(safePathSegment(""), "_");
  assert.equal(safePathSegment("..."), "___");
});

test("path segments cannot contain separators", () => {
  assert.equal(safePathSegment("../.."), ".._..");
  assert.equal(safePathSegment("a/../b"), "a_.._b");
  assert.equal(safePathSegment("..\\..\\etc"), ".._.._etc");
  assert.ok(!safePathSegment("/etc/passwd").includes("/"));
});
