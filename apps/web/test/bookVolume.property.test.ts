import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  createBookGainSync,
  readUnsyncedBookGains,
  unsyncedBookGainStorageKey,
  writeUnsyncedBookGains
} from "../src/bookVolume.ts";

const bookIds = ["a", "b", "c", "d"];
const bookId = fc.constantFrom(...bookIds);
// A small set of levels so a payload often repeats what a device wrote.
const gain = fc.constantFrom(0.5, 1, 2, 4, 16);

function memoryStorage() {
  const values = new Map<string, string>();
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value)
  };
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
