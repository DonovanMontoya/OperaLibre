import assert from "node:assert/strict";
import test from "node:test";
import { fc, SEED } from "./propertyCheck.ts";
import { startAfterListeners } from "../src/nativeAudioStartup.ts";

const turn = () => new Promise((resolve) => setImmediate(resolve));

// 875dc775: the native player loads only once every listener has finished
// registering, so its first events are heard. One failed registration must not
// leave the book unloaded.
test("native playback starts once, after every listener registration has settled", async () => {
  await fc.assert(fc.asyncProperty(
    fc.uniqueArray(fc.record({ order: fc.nat(), fails: fc.boolean() }), { selector: (entry) => entry.order, maxLength: 8 }),
    fc.boolean(),
    async (registrations, active) => {
      const pending = registrations.map(({ order, fails }) => {
        let settle = () => {};
        const promise = new Promise<void>((resolve, reject) => {
          settle = () => (fails ? reject(new Error("no bridge")) : resolve());
        });
        return { order, promise, settle };
      });
      let starts = 0;
      const done = startAfterListeners(pending.map((entry) => entry.promise), () => active, () => (starts += 1));

      for (const entry of [...pending].sort((left, right) => left.order - right.order)) {
        await turn();
        assert.equal(starts, 0, "not before the last registration settles");
        entry.settle();
      }
      await done;
      assert.equal(starts, active ? 1 : 0);
    }
  ), { seed: SEED, numRuns: 100 });
});
