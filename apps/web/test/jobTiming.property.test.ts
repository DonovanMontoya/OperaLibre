import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { jobElapsedMinutes } from "../src/jobTiming.ts";

const NOW = 1_800_000_000_000;

// ac94408d: jobs recorded by older servers carry only startedAt, and newer
// ones time their run from runningAt because they may wait in the queue first.
test("a running job always shows how long it has run, measured from when it began running", () => {
  const minutesAgo = fc.integer({ min: 0, max: 100_000 });
  check(fc.property(
    minutesAgo,
    fc.option(fc.integer({ min: 0, max: 100_000 }), { nil: undefined }),
    fc.integer({ min: 0, max: 59_999 }),
    fc.constantFrom("queued", "running", "paused", "completed", "failed"),
    (ranMinutes, queuedMinutes, extraMs, status) => {
      const began = NOW - ranMinutes * 60_000 - extraMs;
      const job = queuedMinutes === undefined
        ? { status, startedAt: String(began) }
        : { status, startedAt: String(began - queuedMinutes * 60_000), runningAt: String(began) };
      const elapsed = jobElapsedMinutes(job as Parameters<typeof jobElapsedMinutes>[0], NOW);
      assert.equal(elapsed, status === "running" ? ranMinutes : null);
    }
  ));
});
