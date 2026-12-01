import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { syncMapCacheReducer } from "../src/syncMapCache.ts";
import type { SyncMap } from "../src/types.ts";

const bookId = fc.constantFrom("a", "b", "c");
const map = fc.option(fc.integer({ min: 1, max: 9 }).map((version) => ({ version, fragments: [] }) as SyncMap), { nil: null });
const action = fc.oneof(
  fc.record({ type: fc.constant("loaded" as const), bookId, map }),
  fc.record({ type: fc.constantFrom("invalidate" as const, "forget" as const), bookId }),
  fc.record({ type: fc.constant("reset" as const) })
);

// deb23fe6
test("every invalidated sync map is dropped together with a new reload signal", () => {
  check(fc.property(fc.array(action, { maxLength: 25 }), (actions) => {
    let state = { maps: {} as Record<string, SyncMap | null>, revision: 0 };
    for (const step of actions) {
      const next = syncMapCacheReducer(state, step);
      assert.ok(next.revision >= state.revision);
      if (step.type === "invalidate" || step.type === "reset") {
        // A reader holding the old map only reloads when the signal changes.
        assert.ok(next.revision > state.revision);
        const dropped = step.type === "reset" ? Object.keys(state.maps) : [step.bookId];
        for (const id of dropped) assert.equal(id in next.maps, false);
      }
      if (step.type === "loaded") {
        assert.equal(next.maps[step.bookId], step.map);
        assert.equal(next.revision, state.revision);
      }
      // Other books' maps are never disturbed by one book's change.
      if (step.type !== "reset") {
        for (const [id, held] of Object.entries(state.maps)) {
          if (id !== step.bookId) assert.equal(next.maps[id], held);
        }
      }
      state = next;
    }
  }));
});
