import assert from "node:assert/strict";
import test from "node:test";
import { fc, SEED } from "./propertyCheck.ts";
import { createStagedGiftTracker } from "../src/giftStagedCleanup.ts";

const STAGED = "operalibre.giftStaged.v1";
const giftId = fc.constantFrom("gift-a__________", "gift-b__________", "gift-c__________");
const step = fc.oneof(
  fc.record({ kind: fc.constant("note" as const), id: giftId }),
  fc.record({ kind: fc.constant("finish" as const), id: giftId }),
  fc.record({ kind: fc.constant("sweep" as const) }),
  fc.record({ kind: fc.constant("wait" as const), minutes: fc.integer({ min: 1, max: 30 * 60 }) }),
  fc.record({ kind: fc.constant("importing" as const), id: fc.option(giftId, { nil: null }) }),
  fc.record({ kind: fc.constant("locked" as const), value: fc.boolean() })
);

// 423d9784, 031ecd41: neither the sweep nor closing the gift may remove an archive
// that an interrupted import still has to read.
test("no sequence of sweeps and closes removes the archive of an import that is still pending", async () => {
  await fc.assert(fc.asyncProperty(fc.array(step, { maxLength: 40 }), async steps => {
    const values = new Map<string, string>();
    const storage = { getItem: (key: string) => values.get(key) ?? null, setItem: (key: string, value: string) => void values.set(key, value), removeItem: (key: string) => void values.delete(key) };
    let time = 1_000_000, locked = false, importing: string | null = null;
    const staged = () => Object.keys(JSON.parse(values.get(STAGED) ?? "{}"));
    // The tracker treats a throwing cleanup as a locked file, so removals are recorded, not asserted, here.
    const removedWhilePending: string[] = [];
    const tracker = createStagedGiftTracker(() => storage, async id => {
      if (id === importing) removedWhilePending.push(id);
      if (locked) throw new Error("locked");
    }, id => id === importing, () => time);
    for (const next of steps) {
      const before = staged();
      if (next.kind === "note") tracker.note(next.id);
      else if (next.kind === "finish") await tracker.finish(next.id);
      else if (next.kind === "sweep") await tracker.sweep();
      else if (next.kind === "wait") time += next.minutes * 60_000;
      else if (next.kind === "importing") importing = next.id;
      else locked = next.value;
      // The note is what lets a later sweep find the archive once the import is recovered.
      if (importing && before.includes(importing)) assert.ok(staged().includes(importing));
      assert.deepEqual(removedWhilePending, []);
    }
  }), { seed: SEED, numRuns: 300 });
});
