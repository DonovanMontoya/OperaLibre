import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  acknowledgeProgressSeekIntent,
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

// Evenly spread over the range at millisecond resolution. fc.double spreads
// over bit patterns instead, so nearly every value it draws is next to zero.
const real = (min: number, max: number) =>
  fc.integer({ min: Math.ceil(min * 1000), max: Math.floor(max * 1000) }).map((value) => value / 1000);

const instant = fc.integer({ min: 1_600_000_000_000, max: 1_750_000_000_000 });
const seconds = real(0, 400_000);
const name = fc.string({ maxLength: 10 });

function checkpoint(updatedAtMs: number, bookPositionSeconds = 0): Progress {
  return {
    bookId: "book", trackId: "track", positionSeconds: 0, bookPositionSeconds,
    durationSeconds: null, updatedAt: new Date(updatedAtMs).toISOString()
  };
}

// 5f22e568: a seek recorded after a checkpoint cannot authorize replaying that older position.
test("a seek authorizes only checkpoints written at or after it", () => {
  check(fc.property(
    instant, instant, fc.option(seconds, { nil: undefined }), fc.option(seconds, { nil: undefined }),
    (recordedAt, checkpointAt, target, serverPosition) => {
      const storage = memoryStorage();
      recordProgressSeekIntent(storage, "server", "user", "book", target, recordedAt);
      const intent = readProgressSeekIntent(storage, "server", "user", "book");
      const options = progressSeekOptions(intent, checkpoint(checkpointAt), serverPosition);
      assert.equal(options.intentionalSeek, checkpointAt >= recordedAt);
      if (!options.intentionalSeek) assert.equal(options.intentionalRegression, false);
      assert.deepEqual(progressSeekOptions(null, checkpoint(checkpointAt), serverPosition),
        { intentionalSeek: false, intentionalRegression: false });
    }
  ));
});

// 201d3711: an adopted offline seek keeps the time it was made, so the checkpoint it produced still carries it.
test("a seek recorded with its original time authorizes the checkpoint made at that time", () => {
  check(fc.property(instant, fc.integer({ min: 0, max: 86_400_000 }), seconds, (seekAt, later, target) => {
    const storage = memoryStorage();
    const recorded = recordProgressSeekIntent(storage, "server", "user", "book", target, seekAt);
    assert.deepEqual(readProgressSeekIntent(storage, "server", "user", "book"), recorded);
    assert.equal(recorded?.recordedAt, seekAt);
    assert.equal(progressSeekOptions(recorded ?? null, checkpoint(seekAt + later, target)).intentionalSeek, true);
  }));
});

// 5f22e568: a seek survives until its own acknowledgement, for its own book only.
test("only a seek's own acknowledgement clears it, and only for its server, user and book", () => {
  check(fc.property(name, name, name, name, name, name, seconds, seconds, (server, user, book, otherServer, otherUser, otherBook, first, second) => {
    const storage = memoryStorage();
    const stale = recordProgressSeekIntent(storage, server, user, book, first)!;
    const current = recordProgressSeekIntent(storage, server, user, book, second)!;
    assert.notEqual(stale.id, current.id);
    // A late reply to the superseded seek must leave the newer one pending.
    acknowledgeProgressSeekIntent(storage, server, user, book, stale.id);
    acknowledgeProgressSeekIntent(storage, server, user, book, undefined);
    assert.deepEqual(readProgressSeekIntent(storage, server, user, book), current);
    if (otherServer !== server) assert.equal(readProgressSeekIntent(storage, otherServer, user, book), null);
    if (otherUser !== user) assert.equal(readProgressSeekIntent(storage, server, otherUser, book), null);
    if (otherBook !== book) assert.equal(readProgressSeekIntent(storage, server, user, otherBook), null);
    acknowledgeProgressSeekIntent(storage, server, user, book, current.id);
    assert.equal(readProgressSeekIntent(storage, server, user, book), null);
  }));
});

// 5f22e568: a stored seek that cannot be read back never authorizes anything.
test("unreadable stored seeks are ignored and a missing target never lifts the reset guard", () => {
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
      assert.equal(typeof intent.id, "string");
      assert.ok(Number.isFinite(intent.recordedAt));
      assert.ok(intent.targetBookPosition === null || Number.isFinite(intent.targetBookPosition));
    }
    assert.equal(typeof progressSeekOptions(intent, checkpoint(checkpointAt), serverPosition).intentionalSeek, "boolean");
  }));
});
