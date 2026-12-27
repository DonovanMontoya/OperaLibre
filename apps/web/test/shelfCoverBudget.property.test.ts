import assert from "node:assert/strict";
import test from "node:test";
import { check, fc, SEED } from "./propertyCheck.ts";
import {
  SHELF_COVER_MAX_BYTES,
  SHELF_COVER_MAX_FILES,
  createShelfCoverQueue,
  shelfCoverEvictions
} from "../src/shelfCoverBudget.ts";

const MEBIBYTE = 1024 * 1024;
// Sizes large enough that a few dozen covers reach the byte budget, and
// counts that reach the file budget with small ones, spread by a drawn step
// because drawing thousands of files one by one takes minutes.
const cachedCovers = fc.oneof(
  fc.array(fc.tuple(fc.integer({ min: 0, max: 16 * MEBIBYTE }), fc.nat(1_000)), { maxLength: 40 }),
  fc.tuple(fc.integer({ min: SHELF_COVER_MAX_FILES - 12, max: SHELF_COVER_MAX_FILES + 18 }), fc.integer({ min: 1, max: 4_096 }))
    .map(([count, step]) => Array.from({ length: count }, (_, i): [number, number] => [(i * step) % 4_097, (i * step) % 1_001]))
).map((files) => files.map(([size, mtime], index) => ({ path: `covers/${index}`, size, mtime })));

// 33b2c943
test("after its evictions the cover cache has room for the incoming cover and loses only its oldest copies", () => {
  check(fc.property(cachedCovers, fc.integer({ min: 1, max: SHELF_COVER_MAX_BYTES }), (files, incoming) => {
    const evicted = new Set(shelfCoverEvictions(files, incoming));
    assert.equal(evicted.size, shelfCoverEvictions(files, incoming).length);
    const kept = files.filter((file) => !evicted.has(file.path));
    const gone = files.filter((file) => evicted.has(file.path));
    assert.equal(kept.length + gone.length, files.length);
    assert.ok(kept.reduce((total, file) => total + file.size, incoming) <= SHELF_COVER_MAX_BYTES);
    assert.ok(kept.length + 1 <= SHELF_COVER_MAX_FILES);
    const newestGone = Math.max(...gone.map((file) => file.mtime));
    for (const file of kept) assert.ok(file.mtime >= newestGone);
    // Nothing is evicted beyond what the budget needs.
    if (gone.length) {
      const last = gone.filter((file) => file.mtime === newestGone).at(-1)!;
      const withLast = kept.reduce((total, file) => total + file.size, incoming + last.size);
      assert.ok(withLast > SHELF_COVER_MAX_BYTES || kept.length + 2 > SHELF_COVER_MAX_FILES || last.size === 0);
    }
  }), 100);
});

const RUN = { seed: SEED, numRuns: 200 };

// a189867c
test("every cover asked for is written once, one at a time, whatever fails along the way", async () => {
  const request = fc.record({ key: fc.constantFrom("a", "b", "c", "d", "e"), fails: fc.boolean(), ticks: fc.integer({ min: 0, max: 3 }) });
  await fc.assert(fc.asyncProperty(fc.array(request, { minLength: 1, maxLength: 12 }), async (requests) => {
    const queue = createShelfCoverQueue();
    const written: string[] = [];
    let writing = 0;
    const jobs = requests.map(({ key, fails, ticks }) => queue(key, async () => {
      writing += 1;
      assert.equal(writing, 1);
      for (let tick = 0; tick < ticks; tick += 1) await Promise.resolve();
      written.push(key);
      writing -= 1;
      if (fails) throw new Error("cover unavailable");
    }));
    const outcomes = await Promise.allSettled(jobs);
    // Asked for together, a cover is fetched once; the first request decides how.
    const distinct = [...new Set(requests.map((entry) => entry.key))];
    assert.deepEqual(written, distinct);
    for (const [index, { key }] of requests.entries()) {
      const first = requests.find((entry) => entry.key === key)!;
      assert.equal(outcomes[index].status, first.fails ? "rejected" : "fulfilled");
    }
    // Once settled, the same cover can be asked for again.
    let again = false;
    await queue(requests[0].key, async () => { again = true; });
    assert.ok(again);
  }), RUN);
});
