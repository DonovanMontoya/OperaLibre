import assert from "node:assert/strict";
import test from "node:test";
import { coversPerPage, firstShelfRows, shelfRowCount } from "../src/shelfStaging.ts";

/** A shelf run; firstShelfRows sets `total` on a run it shortens. */
type TestRun = { label: string; collapsed: boolean; items: string[]; total?: number };

const run = (label: string, size: number, collapsed = false): TestRun => ({
  label,
  collapsed,
  items: Array.from({ length: size }, (_, index) => `${label}${index}`)
});

test("a leaf keeps whole runs until the limit and shortens the run it falls in", () => {
  const a = run("A", 3), b = run("B", 4), c = run("C", 2);
  const [leaf] = firstShelfRows([[a, b, c]], 5);
  assert.equal(leaf.length, 2);
  assert.equal(leaf[0], a, "an untouched run is the same object, so its rows are reused");
  assert.deepEqual(leaf[1].items, ["B0", "B1"]);
  assert.equal(leaf[1].total, 4);
  assert.equal(leaf[1].label, "B");
});

test("every leaf gets its own first rows", () => {
  const columns = [[run("A", 10)], [run("M", 10)]];
  const staged = firstShelfRows(columns, 4);
  assert.deepEqual(staged.map(leaf => leaf[0].items.length), [4, 4]);
  assert.equal(shelfRowCount(staged), 8);
  assert.equal(shelfRowCount(columns), 20);
});

test("a shelf that fits is returned run for run", () => {
  const a = run("A", 2), b = run("B", 2);
  const [leaf] = firstShelfRows([[a, b]], 4);
  assert.deepEqual(leaf, [a, b]);
  assert.equal(leaf[1], b);
});

test("a collapsed run takes none of the room", () => {
  const closed = run("A", 50, true), open = run("B", 3);
  const [leaf] = firstShelfRows([[closed, open]], 3);
  assert.equal(leaf[0], closed);
  assert.equal(leaf[1], open);
});

test("a page of covers ends on a full row at any width, and is one size at the usual ones", () => {
  for (let columns = 1; columns <= 40; columns++) {
    const size = coversPerPage(columns);
    assert.equal(size % columns, 0, `${columns} across`);
    assert.ok(size >= 36 && size < 36 + columns, `${columns} across holds ${size}`);
  }
  assert.deepEqual([1, 2, 3, 4].map(coversPerPage), [36, 36, 36, 36]);
});
