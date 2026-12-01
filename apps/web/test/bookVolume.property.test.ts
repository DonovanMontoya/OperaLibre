import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  BOOK_GAIN_DEFAULT,
  bookVolumeStorageKey,
  createBookGainSync,
  mergeServerBookGains,
  normalizeBookGain,
  readBookGains,
  readUnsyncedBookGains,
  unsyncedBookGainStorageKey,
  writeBookGains,
  writeUnsyncedBookGains
} from "../src/bookVolume.ts";

const bookIds = ["a", "b", "c", "d"];
const bookId = fc.constantFrom(...bookIds);
// A small set of levels so a payload often repeats what a device wrote.
const gain = fc.constantFrom(0.5, 1, 2, 4, 16);
const boostedGain = fc.constantFrom(0.5, 2, 4, 16);

function memoryStorage() {
  const values = new Map<string, string>();
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value)
  };
}

// 308fa056: a library payload older than a slider move must not undo it.
test("the mirror follows the server except for books with an unconfirmed write", () => {
  check(fc.property(
    fc.dictionary(bookId, boostedGain, { noNullPrototype: true }),
    fc.uniqueArray(fc.record({ id: bookId, volumeGain: fc.option(gain, { nil: undefined }) }), {
      selector: (book) => book.id
    }),
    fc.dictionary(bookId, gain, { noNullPrototype: true }),
    (local, books, written) => {
      const pending = new Map(Object.entries(written));
      const result = mergeServerBookGains(local, books, pending);
      const merged = result ?? local;
      const served = new Map(books.map((book) => [book.id, book.volumeGain]));
      for (const id of bookIds) {
        const payload = served.get(id);
        const guarded = id in written && payload !== written[id];
        if (payload === undefined || guarded) {
          assert.equal(merged[id], local[id], `${id} keeps its level`);
          assert.equal(pending.get(id), written[id], `${id} keeps its guard`);
        } else {
          assert.equal(merged[id], payload === BOOK_GAIN_DEFAULT ? undefined : payload, `${id} follows the server`);
          assert.equal(pending.has(id), false, `${id} is released once echoed`);
        }
      }
      assert.equal(result === null, JSON.stringify(sorted(merged)) === JSON.stringify(sorted(local)));
    }
  ));
});

function sorted(record: Record<string, number>) {
  return Object.fromEntries(Object.entries(record).sort(([a], [b]) => a.localeCompare(b)));
}

type Outcome = "stored" | "unconfirmable" | "failed";
type Step =
  | { kind: "write"; bookId: string; gain: number }
  | { kind: "settle"; bookId: string; outcome: Outcome }
  | { kind: "retry" };

const step: fc.Arbitrary<Step> = fc.oneof(
  { weight: 4, arbitrary: fc.record({ kind: fc.constant("write" as const), bookId, gain }) },
  {
    weight: 4,
    arbitrary: fc.record({
      kind: fc.constant("settle" as const),
      bookId,
      outcome: fc.constantFrom<Outcome>("stored", "unconfirmable", "failed")
    })
  },
  { weight: 1, arbitrary: fc.constant({ kind: "retry" as const }) }
);

/** Requests answer only when the test says so, the way a slow server would. */
function gainServer() {
  const open: Array<{ bookId: string; gain: number; answer(outcome: Outcome): void }> = [];
  const sent: Array<{ bookId: string; gain: number }> = [];
  const write = (bookId: string, gain: number) => ({
    then(stored: (value: boolean) => void, failed: () => void) {
      sent.push({ bookId, gain });
      open.push({
        bookId,
        gain,
        answer: (outcome) => (outcome === "failed" ? failed() : stored(outcome === "stored"))
      });
    }
  }) as unknown as Promise<boolean>;
  return { open, sent, write };
}

// 873dbd53, 1277bb63, 096a87e7: slider writes land in order, a write that
// cannot be confirmed releases its guard, and a write the server has not
// taken stays guarded and recorded, including across a restart.
test("a book's last level is the last one written, and stays owed until the server takes it", () => {
  check(fc.property(fc.array(step, { maxLength: 40 }), (steps) => {
    const server = gainServer();
    const pending = new Map<string, number>();
    const storage = memoryStorage();
    const key = unsyncedBookGainStorageKey("server", "listener");
    const store = {
      read: () => readUnsyncedBookGains(storage, key),
      write: (entries: Record<string, number>) => writeUnsyncedBookGains(storage, key, entries)
    };
    const sync = createBookGainSync(server.write, pending, store);
    const asked = new Map<string, number>();
    const lastOutcome = new Map<string, Outcome>();

    for (const action of steps) {
      if (action.kind === "write") {
        sync.write(action.bookId, action.gain);
        asked.set(action.bookId, action.gain);
        lastOutcome.delete(action.bookId);
      } else if (action.kind === "retry") {
        sync.retry();
      } else {
        const index = server.open.findIndex((request) => request.bookId === action.bookId);
        if (index === -1) continue;
        const [request] = server.open.splice(index, 1);
        request.answer(action.outcome);
        lastOutcome.set(action.bookId, action.outcome);
      }

      for (const [id, level] of asked) {
        const inFlight = server.open.filter((request) => request.bookId === id);
        assert.ok(inFlight.length <= 1, `${id} has one request in flight at a time`);
        const outcome = inFlight.length ? undefined : lastOutcome.get(id);
        const owed = store.read()[id];
        if (outcome === "stored" || outcome === "unconfirmable") {
          assert.equal(server.sent.findLast((request) => request.bookId === id)?.gain, level);
          assert.equal(owed, undefined, `${id} is no longer owed`);
          assert.equal(pending.get(id), outcome === "stored" ? level : undefined);
        } else {
          assert.equal(owed, level, `${id} is recorded as owed`);
          assert.equal(pending.get(id), level, `${id} stays guarded`);
        }
      }
    }

    // A restart finds what is still owed, guards it, and sends it again.
    const restarted = gainServer();
    const restoredPending = new Map<string, number>();
    createBookGainSync(restarted.write, restoredPending, store).retry();
    assert.deepEqual(Object.fromEntries(restoredPending), store.read());
    assert.deepEqual(
      Object.fromEntries(restarted.sent.map((request) => [request.bookId, request.gain])),
      store.read()
    );
  }));
});

// 1277bb63: a reset to Original made offline is still a write the server owes.
test("the record of owed writes keeps every level, including Original", () => {
  check(fc.property(fc.dictionary(
    fc.stringMatching(/^[a-z0-9]{1,8}$/),
    fc.oneof(fc.constant(BOOK_GAIN_DEFAULT), fc.double({ min: 0.01, max: 100, noNaN: true })),
    { noNullPrototype: true }
  ), (entries) => {
    const storage = memoryStorage();
    writeUnsyncedBookGains(storage, "key", entries);
    assert.deepEqual(
      readUnsyncedBookGains(storage, "key"),
      Object.fromEntries(Object.entries(entries).map(([id, value]) => [id, normalizeBookGain(value)]))
    );
  }));
});

// 0d83fa3b: one listener's levels must not reach the next person to sign in.
test("stored levels are visible only to the server and listener that saved them", () => {
  const scope = fc.record({ serverKey: fc.stringMatching(/^operalibre-[0-9a-f]{8}$/), userId: fc.uuid() });
  check(fc.property(scope, scope, fc.dictionary(bookId, boostedGain, { minKeys: 1, noNullPrototype: true }), (owner, other, gains) => {
    fc.pre(owner.serverKey !== other.serverKey || owner.userId !== other.userId);
    const storage = memoryStorage();
    writeBookGains(storage, bookVolumeStorageKey(owner.serverKey, owner.userId), gains);
    writeUnsyncedBookGains(storage, unsyncedBookGainStorageKey(owner.serverKey, owner.userId), gains);
    assert.deepEqual(readBookGains(storage, bookVolumeStorageKey(owner.serverKey, owner.userId)), gains);
    assert.deepEqual(readBookGains(storage, bookVolumeStorageKey(other.serverKey, other.userId)), {});
    assert.deepEqual(readUnsyncedBookGains(storage, unsyncedBookGainStorageKey(other.serverKey, other.userId)), {});
  }));
});
