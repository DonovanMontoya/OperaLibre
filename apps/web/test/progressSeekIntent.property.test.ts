import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  progressSeekOptions,
  readProgressSeekIntent,
  recordProgressSeekIntent
} from "../src/progressSeekIntent.ts";
import type { Progress } from "../src/types.ts";

function memoryStorage() {
  const items = new Map<string, string>();
  return {
    items,
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => { items.set(key, value); },
    removeItem: (key: string) => { items.delete(key); }
  };
}

const real = (min: number, max: number) =>
  fc.integer({ min: Math.ceil(min * 1000), max: Math.floor(max * 1000) }).map((value) => value / 1000);
const instant = fc.integer({ min: 1_600_000_000_000, max: 1_750_000_000_000 });
const seconds = real(0, 400_000);

function checkpoint(updatedAtMs: number, bookPositionSeconds = 0): Progress {
  return {
    bookId: "book", trackId: "track", positionSeconds: 0, bookPositionSeconds,
    durationSeconds: null, updatedAt: new Date(updatedAtMs).toISOString()
  };
}

// 5f22e568: arbitrary corrupt storage never throws and never lifts the reset guard without a target.
test("corrupt stored seeks are safely ignored and an untargeted seek never lifts the reset guard", () => {
  check(fc.property(fc.oneof(fc.string(), fc.json()), instant, seconds, (stored, checkpointAt, serverPosition) => {
    const storage = memoryStorage();
    recordProgressSeekIntent(storage, "server", "user", "book");
    const [key] = [...storage.items.keys()];
    const untargeted = readProgressSeekIntent(storage, "server", "user", "book");
    assert.equal(untargeted?.targetBookPosition, null);
    assert.equal(progressSeekOptions(untargeted, checkpoint(Date.now() + 60_000), serverPosition).intentionalRegression, false);
    storage.items.set(key, stored);
    const intent = readProgressSeekIntent(storage, "server", "user", "book");
    if (intent !== null) {
      assert.ok(intent.id.length > 0 && Number.isFinite(intent.recordedAt));
      assert.ok(intent.targetBookPosition === null || Number.isFinite(intent.targetBookPosition));
    }
    const options = progressSeekOptions(intent, checkpoint(checkpointAt), serverPosition);
    if (!options.intentionalSeek) assert.equal(options.intentionalRegression, false);
  }));
});
