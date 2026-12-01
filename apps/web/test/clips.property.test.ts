import assert from "node:assert/strict";
import test from "node:test";
import { check, fc, SEED } from "./propertyCheck.ts";
import {
  clipPreviewFlag,
  clipSpan,
  clipsForBook,
  deliverQueuedClips,
  forgetInterruptedClipPreview,
  interruptedClipPreviewStart,
  type Clip,
  type ClipDelivery
} from "../src/clips.ts";

/** Clip times sit on eighths of a second. fc.double favours values next to zero and the bounds. */
const eighths = (maxSeconds: number) => fc.integer({ min: 0, max: maxSeconds * 8 }).map((value) => value / 8);

const books = ["one", "two", "three"];
const bookId = fc.constantFrom(...books);

function clip(fields: { id: string; bookId: string; startSeconds: number; deleted?: boolean }): Clip {
  return {
    ...fields,
    endSeconds: fields.startSeconds + 30,
    title: null,
    note: null,
    createdAt: "2026-01-01T00:00:00Z",
    updatedAt: "2026-01-01T00:00:00Z"
  };
}

// A clip id belongs to one book, so the server's copy and a queued copy agree on it.
const clipIdentity = fc.tuple(bookId, fc.constantFrom(1, 2, 3)).map(([book, n]) => ({ id: `${book}-${n}`, bookId: book }));
const clipFields = { identity: clipIdentity, startSeconds: fc.nat(3600) };
const flatten = <T extends { identity: { id: string; bookId: string } }>({ identity, ...rest }: T) => ({ ...identity, ...rest });
const savedClips = fc.uniqueArray(fc.record(clipFields).map(flatten), { selector: (entry) => entry.id });
const queuedClips = fc.uniqueArray(fc.record({ ...clipFields, deleted: fc.boolean() }).map(flatten), {
  selector: (entry) => entry.id
});

// 031a179f: a clip deleted while offline stays gone, even when the server
// still lists it or took the save whose reply was lost.
test("a book lists each of its clips once, in order, and never one queued for deletion", () => {
  check(fc.property(savedClips, queuedClips, bookId, (saved, queued, book) => {
    const listed = clipsForBook(saved.map(clip), queued.map(clip), book);
    const ids = listed.map((entry) => entry.id);
    const removed = new Set(queued.filter((entry) => entry.deleted).map((entry) => entry.id));
    const expected = [...saved, ...queued]
      .filter((entry) => entry.bookId === book && !removed.has(entry.id))
      .map((entry) => entry.id);

    assert.equal(new Set(ids).size, ids.length, "no clip is listed twice");
    assert.deepEqual([...new Set(ids)].sort(), [...new Set(expected)].sort());
    assert.ok(listed.every((entry) => entry.bookId === book));
    assert.ok(listed.every((entry, index) => index === 0 || listed[index - 1].startSeconds <= entry.startSeconds));
  }));
});

// 927bea09: one clip whose book is missing must not strand the clips behind it.
test("queued clips are each tried once, oldest first, until the server is out of reach", async () => {
  const outcome = fc.constantFrom<ClipDelivery>("saved", "held", "waiting", "The server refused this clip.");
  await fc.assert(fc.asyncProperty(fc.array(outcome, { maxLength: 12 }), async (outcomes) => {
    const queue = outcomes.map((_, index) => clip({ id: `c${index}`, bookId: "one", startSeconds: index }));
    const tried: string[] = [];
    await deliverQueuedClips(queue, async (entry) => {
      tried.push(entry.id);
      return outcomes[queue.indexOf(entry)];
    });
    const unreachable = outcomes.indexOf("waiting");
    const reached = unreachable === -1 ? queue : queue.slice(0, unreachable + 1);
    assert.deepEqual(tried, reached.map((entry) => entry.id));
  }), { seed: SEED, numRuns: 300 });
});

// 2a8d46c4: the length beside a clip is the difference of the two times shown.
test("a clip's displayed length agrees with its displayed start and end", () => {
  check(fc.property(
    eighths(100_000),
    eighths(300).filter((length) => length >= 1),
    (startSeconds, length) => {
      const span = clipSpan({ startSeconds, endSeconds: startSeconds + length });
      const [, minutes, seconds] = /^(?:(\d+)m )?(\d+)s$/.exec(span.length)!;
      assert.equal(Number(minutes ?? 0) * 60 + Number(seconds), Math.max(1, span.end - span.start));
    }
  ));
});

function memoryStorage() {
  const values = new Map<string, string>();
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key)
  };
}

type PreviewStep =
  | { kind: "preview"; bookId: string }
  | { kind: "release" }
  | { kind: "returnTo"; positionSeconds: number }
  | { kind: "confirm"; bookId: string; positionSeconds: number }
  | { kind: "forget"; bookId: string; expected: "none" | "current" | "stale" };

const position = fc.integer({ min: 0, max: 20 });
const previewStep: fc.Arbitrary<PreviewStep> = fc.oneof(
  fc.record({ kind: fc.constant("preview" as const), bookId }),
  fc.constant({ kind: "release" as const }),
  fc.record({ kind: fc.constant("returnTo" as const), positionSeconds: position }),
  fc.record({ kind: fc.constant("confirm" as const), bookId, positionSeconds: position }),
  fc.record({
    kind: fc.constant("forget" as const),
    bookId,
    expected: fc.constantFrom("none" as const, "current" as const, "stale" as const)
  })
);

// dd24392c, d3dae102: the record that a preview began is what stops the next
// launch from restoring the clip's position as the listener's own. Only the
// restore that handled it may clear it, and a later preview must not re-date it.
test("an interrupted preview stays on record, with its first start, until a restore that saw it clears it", (t) => {
  let now = 1_000;
  t.mock.method(Date, "now", () => (now += 7));
  const scope = { serverKey: "server", userId: "listener" };
  check(fc.property(fc.array(previewStep, { maxLength: 30 }), (steps) => {
    const storage = memoryStorage();
    const flag = clipPreviewFlag(storage, () => scope);
    const recorded = new Map<string, number>();
    const previewed = new Set<string>();
    const start = (book: string) => interruptedClipPreviewStart(storage, scope.serverKey, scope.userId, book);

    for (const action of steps) {
      let cleared: string | null = null;
      if (action.kind === "preview") {
        flag.current = action.bookId;
      } else if (action.kind === "release") {
        flag.current = null;
      } else if (action.kind === "returnTo") {
        flag.returnTo(action.positionSeconds);
      } else if (action.kind === "confirm") {
        flag.confirmReturn(action.bookId, action.positionSeconds);
      } else {
        const known = start(action.bookId);
        const expected = action.expected === "none" ? undefined
          : action.expected === "current" ? known ?? 0 : (known ?? 0) + 1;
        forgetInterruptedClipPreview(storage, scope.serverKey, scope.userId, action.bookId, expected);
        if (action.expected !== "stale" && (action.expected === "none" || known !== null)) cleared = action.bookId;
      }

      for (const book of books) {
        const actual = start(book);
        if (book === cleared) {
          assert.equal(actual, null, "a restore clears the record it handled");
          recorded.delete(book);
        } else if (recorded.has(book)) {
          assert.equal(actual, recorded.get(book), `${book} keeps its first start`);
        } else if (actual !== null) {
          assert.ok(action.kind === "preview" && action.bookId === book, "only a preview records a start");
          recorded.set(book, actual);
        }
      }
      if (action.kind === "preview" && !previewed.has(action.bookId)) {
        previewed.add(action.bookId);
        assert.notEqual(start(action.bookId), null, "a first preview is recorded");
      }
    }
  }));
});

// 6cc9a1b0: saves stay held after a preview until the player reports the
// position the listener was returned to, for that same book.
test("a return from a preview is acknowledged only by its own book at the returned position", () => {
  const report = fc.record({
    bookId,
    positionSeconds: fc.oneof(eighths(40), fc.constantFrom(NaN, Infinity))
  });
  check(fc.property(bookId, eighths(40), fc.array(report, { maxLength: 10 }),
    (book, target, reports) => {
      const flag = clipPreviewFlag(null, () => ({ serverKey: "server", userId: "listener" }));
      flag.current = book;
      flag.returnTo(target);
      for (const { bookId: reporter, positionSeconds } of reports) {
        const arrived = reporter === book && Math.abs(positionSeconds - target) <= 1.5;
        assert.equal(flag.returningBookId, book, "the return is still protected");
        assert.equal(flag.confirmReturn(reporter, positionSeconds), arrived);
        if (arrived) {
          assert.equal(flag.current, null);
          return;
        }
      }
      assert.equal(flag.current, book);
    }
  ));
});
