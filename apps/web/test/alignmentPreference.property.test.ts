import assert from "node:assert/strict";
import test from "node:test";
import { fc, SEED } from "./propertyCheck.ts";
import { createAlignmentStatusUpdater } from "../src/alignmentPreference.ts";
import type { AlignmentStatus } from "../src/types.ts";

type Step =
  | { kind: "poll"; fails: boolean }
  | { kind: "change" }
  | { kind: "invalidate" }
  | { kind: "answer"; pick: number };

const step: fc.Arbitrary<Step> = fc.oneof(
  fc.record({ kind: fc.constant("poll" as const), fails: fc.boolean() }),
  fc.record({ kind: fc.constantFrom("change" as const, "invalidate" as const) }),
  fc.record({ kind: fc.constant("answer" as const), pick: fc.nat(8) })
);

// 500a739d
test("a status poll answered after a newer poll or an admin change is never applied", async () => {
  await fc.assert(fc.asyncProperty(fc.array(step, { maxLength: 24 }), async (steps) => {
    // Each status carries the moment its request was issued in cliPath.
    const applied: number[] = [];
    const updater = createAlignmentStatusUpdater((status) => applied.push(Number(status.cliPath)));
    const waiting: Array<{ issued: number; fails: boolean; settle: (status: AlignmentStatus | null) => void; done: Promise<void> }> = [];
    let issued = 0;
    for (const action of steps) {
      if (action.kind === "poll") {
        const at = ++issued;
        let settle!: (status: AlignmentStatus | null) => void;
        const answer = new Promise<AlignmentStatus>((resolve, reject) => {
          settle = (status) => status ? resolve(status) : reject(new Error("offline"));
        });
        waiting.push({ issued: at, fails: action.fails, settle, done: updater.refresh(() => answer) });
      } else if (action.kind === "change") {
        const at = ++issued;
        updater.update({ enabled: at % 2 === 0, cliPath: String(at) });
        assert.equal(applied.at(-1), at);
      } else if (action.kind === "invalidate") {
        issued += 1;
        updater.invalidate();
      } else if (waiting.length) {
        const [request] = waiting.splice(action.pick % waiting.length, 1);
        const before = applied.length;
        request.settle(request.fails ? null : { enabled: true, cliPath: String(request.issued) });
        await request.done;
        const superseded = request.issued !== issued;
        assert.equal(applied.length, before + (superseded || request.fails ? 0 : 1));
        if (applied.length > before) assert.equal(applied.at(-1), request.issued);
      }
    }
  }), { seed: SEED, numRuns: 300 });
});
