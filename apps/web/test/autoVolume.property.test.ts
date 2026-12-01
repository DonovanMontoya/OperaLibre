import assert from "node:assert/strict";
import test from "node:test";
import { fc, SEED } from "./propertyCheck.ts";
import { createKeyedQueue } from "../src/autoVolume.ts";

const turn = () => new Promise((resolve) => setImmediate(resolve));

// 6dc55286: a book's level and its automatic switch reach the server in the
// order the listener made them, whatever order the requests finish in.
test("requests for one book run one at a time, in the order they were made", async () => {
  const request = fc.record({ key: fc.constantFrom("a", "b", "c"), fails: fc.boolean() });
  await fc.assert(fc.asyncProperty(
    fc.array(request, { minLength: 1, maxLength: 12 }),
    fc.infiniteStream(fc.nat()),
    async (requests, picks) => {
      const run = createKeyedQueue();
      const running: Array<{ index: number; key: string; finish(): void }> = [];
      const started: number[] = [];
      const results = requests.map(({ key, fails }, index) => run(key, () => new Promise<number>((resolve, reject) => {
        started.push(index);
        running.push({ index, key, finish: () => (fails ? reject(new Error("offline")) : resolve(index)) });
      })).then((value) => ({ value }), () => ({ value: "failed" as const })));

      for (let settled = 0; settled < requests.length; settled += 1) {
        await turn();
        const keys = running.map((entry) => entry.key);
        assert.equal(new Set(keys).size, keys.length, "one request per book in flight");
        assert.ok(running.length > 0, "a queued request starts once the one before it settles");
        const [next] = running.splice(picks.next().value % running.length, 1);
        next.finish();
      }

      assert.deepEqual(
        await Promise.all(results),
        requests.map(({ fails }, index) => ({ value: fails ? "failed" : index }))
      );
      for (const key of ["a", "b", "c"]) {
        const asked = requests.flatMap((entry, index) => (entry.key === key ? [index] : []));
        assert.deepEqual(started.filter((index) => requests[index].key === key), asked);
      }
    }
  ), { seed: SEED, numRuns: 150 });
});
