import assert from "node:assert/strict";
import test from "node:test";
import { ApiError } from "../src/apiError.ts";
import { createProgressRetry, type WaitingProgressSave } from "../src/progressRetry.ts";
import type { QueuedProgressSave } from "../src/playbackTypes.ts";

const unreachable = new TypeError("Failed to fetch");
const save = (bookId: string): QueuedProgressSave => ({ bookId, isPaused: true, intentionalSeekGeneration: 0,
  intentionalRegression: false, progress: { bookId, trackId: "track", positionSeconds: 10, bookPositionSeconds: 10,
    durationSeconds: 100, updatedAt: "2026-09-30T12:00:00Z" } });

function fixture(random = 1) {
  const windowEvents = new EventTarget();
  const documentEvents = new EventTarget();
  let visibilityState: DocumentVisibilityState = "visible";
  let timer: { delay: number; run: () => void } | null = null;
  const sent: string[] = [];
  // What the server does with each book's next save; null answers it.
  const failure: Record<string, unknown> = {};
  const later = new Set<string>();
  const retry = createProgressRetry({
    addEventListener: windowEvents.addEventListener.bind(windowEvents),
    removeEventListener: windowEvents.removeEventListener.bind(windowEvents),
    setTimeout(handler: TimerHandler, delay = 0) {
      assert.equal(timer, null, "only one retry waits at a time");
      timer = { delay, run: handler as () => void };
      return 1;
    },
    clearTimeout() { timer = null; }
  }, {
    get visibilityState() { return visibilityState; },
    addEventListener: documentEvents.addEventListener.bind(documentEvents),
    removeEventListener: documentEvents.removeEventListener.bind(documentEvents)
  }, () => random);
  const start = () => retry.start(async ({ entry, scope }: WaitingProgressSave) => {
    if (later.has(entry.bookId)) return true;
    sent.push(entry.bookId);
    if (failure[entry.bookId]) retry.keep({ ...entry, resend: true }, scope, failure[entry.bookId]);
    return false;
  });
  const settle = () => new Promise(resolve => setImmediate(resolve));
  return { retry, sent, failure, later, start,
    delay: () => timer?.delay ?? null,
    async tick() { const due = timer; assert.ok(due, "a retry is waiting"); timer = null; due.run(); await settle(); },
    online() { windowEvents.dispatchEvent(new Event("online")); },
    visibility(value: DocumentVisibilityState) {
      visibilityState = value;
      documentEvents.dispatchEvent(new Event("visibilitychange"));
    } };
}

for (const [name, error, longest] of [
  ["an unreachable server", unreachable, 30_000],
  ["an older server, which has no resend route,", new ApiError("Unknown API route", 404), 300_000]
] as const) {
  test(`${name} is asked more and more slowly until it takes the save`, async () => {
    const f = fixture();
    f.start();
    f.failure.book = error;
    f.retry.keep(save("book"), "scope", unreachable);
    const delays: Array<number | null> = [];
    for (let attempt = 0; attempt < 11; attempt += 1) {
      delays.push(f.delay());
      await f.tick();
    }
    assert.deepEqual(delays, [1, 1, 2, 4, 8, 16, 32, 64, 128, 256, 512].map((_, index) =>
      Math.min(index === 0 ? 1000 : longest, 1000 * 2 ** index)));
    f.failure.book = null;
    await f.tick();
    assert.equal(f.delay(), null, "nothing is asked once the server has answered");
  });
}

for (const [name, error, asksAgain] of [
  ["no connection", unreachable, true],
  ["a timeout", new DOMException("aborted", "AbortError"), true],
  ["500", new ApiError("", 500), true],
  ["503", new ApiError("", 503, 5), true],
  ["429", new ApiError("", 429), true],
  ["400", new ApiError("", 400), false],
  ["401", new ApiError("", 401), false],
  ["403", new ApiError("", 403), false]
] as const) {
  test(`after ${name} the save is ${asksAgain ? "sent again" : "not sent again"}`, () => {
    const f = fixture();
    f.start();
    f.retry.keep(save("book"), "scope", error);
    assert.equal(f.delay() !== null, asksAgain);
  });
}

test("the network returning or the app coming back asks within a second, and not every tab at once", async () => {
  for (const [random, delay] of [[0, 500], [0.5, 750], [1, 1000]]) {
    const f = fixture(random);
    f.start();
    f.failure.book = unreachable;
    f.retry.keep(save("book"), "scope", unreachable);
    for (let attempt = 0; attempt < 6; attempt += 1) await f.tick();
    const waiting = f.delay()!;
    assert.ok(waiting >= 15_000);
    f.visibility("hidden");
    assert.equal(f.delay(), waiting, "a hidden tab keeps trying");
    f.visibility("visible");
    assert.equal(f.delay(), delay);
    await f.tick();
    f.online();
    assert.equal(f.delay(), delay);
  }
});

test("listening on while saves fail does not speed the retry up or put it off", async () => {
  const f = fixture();
  f.start();
  f.failure.book = unreachable;
  f.retry.keep(save("book"), "scope", unreachable);
  for (const delay of [1000, 2000, 4000, 8000, 16_000, 30_000]) {
    assert.equal(f.delay(), delay);
    // The newer save replaces the one waiting, and the timer stays as it is.
    f.retry.keep(save("book"), "scope", unreachable);
    assert.equal(f.delay(), delay);
    await f.tick();
  }
  f.failure.book = null;
  await f.tick();
  f.retry.keep(save("book"), "scope", unreachable);
  assert.equal(f.delay(), 1000, "a new outage starts over");
});

const HOUR_MS = 3_600_000;
const NOON = 1_790_769_600_000;

for (const [name, seconds, wait] of [["a short", 120, 120_000], ["a long", 7200, 300_000],
  ["a huge", 1e15, 300_000]] as const) {
  test(`${name} Retry-After is waited out up to five minutes, however the retry is woken`, async t => {
    t.mock.timers.enable({ apis: ["Date"], now: NOON });
    const f = fixture();
    f.start();
    const busy = new ApiError("", 503, seconds);
    f.failure.book = busy;
    f.retry.keep(save("book"), "scope", busy);
    assert.equal(f.delay(), wait + 1000);
    t.mock.timers.tick(20_000);
    f.online();
    assert.equal(f.delay(), wait + 1000, "the timer already set stays");
    f.retry.keep(save("book"), "scope", unreachable);
    assert.equal(f.delay(), wait + 1000);
    await f.tick();
    assert.deepEqual(f.sent, ["book"]);
  });
}

test("a failure without Retry-After does not inherit an earlier one", async () => {
  const f = fixture();
  f.start();
  f.failure.book = unreachable;
  f.retry.keep(save("book"), "scope", new ApiError("", 503, 120));
  await f.tick();
  assert.equal(f.delay(), 2000);
});

test("a save the server answers ends the wait it asked for", () => {
  const f = fixture();
  f.start();
  f.retry.keep(save("book"), "scope", new ApiError("", 503, 120));
  f.retry.answered();
  assert.equal(f.delay(), 1000);
});

for (const [name, error, wait] of [["a plain failure", unreachable, 1000],
  ["a Retry-After", new ApiError("", 503, 120), 121_000]] as const) {
  test(`setting the device clock back does not lengthen the wait after ${name}`, async t => {
    t.mock.timers.enable({ apis: ["Date"], now: NOON });
    const f = fixture();
    f.start();
    f.failure.book = error;
    f.retry.keep(save("book"), "scope", error);
    t.mock.timers.setTime(NOON - 3 * HOUR_MS);
    f.online();
    assert.equal(f.delay(), wait);
    await f.tick();
    assert.deepEqual(f.sent, ["book"]);
    assert.ok(f.delay()! <= wait + 1000);
  });
}

test("a phone that slept through the wait asks within a second of waking", t => {
  t.mock.timers.enable({ apis: ["Date"], now: NOON });
  const f = fixture();
  f.start();
  f.retry.keep(save("book"), "scope", new ApiError("", 503, 120));
  // Its timers stood still, so all of the wait is still ahead of them.
  t.mock.timers.setTime(NOON + 8 * HOUR_MS);
  f.visibility("visible");
  assert.equal(f.delay(), 1000);
});

test("a dead server costs one request per try however many books wait, and one bad book does not block the rest", async () => {
  const f = fixture();
  f.start();
  for (const book of ["a", "b", "c"]) {
    f.failure[book] = unreachable;
    f.retry.keep(save(book), "scope", unreachable);
  }
  await f.tick();
  assert.deepEqual(f.sent, ["a"]);
  f.failure.a = new ApiError("", 500);
  f.failure.b = f.failure.c = null;
  await f.tick();
  assert.deepEqual(f.sent, ["a", "b", "c", "a"]);
  assert.notEqual(f.delay(), null);
});

test("a save that cannot go out yet waits without holding up another book", async () => {
  const f = fixture();
  f.start();
  f.later.add("a");
  f.retry.keep(save("a"), "scope", unreachable);
  f.retry.keep(save("b"), "scope", unreachable);
  await f.tick();
  assert.deepEqual(f.sent, ["b"]);
  f.later.clear();
  await f.tick();
  assert.deepEqual(f.sent, ["b", "a"]);
  assert.equal(f.delay(), null);
});

test("signing out forgets every waiting save, and a reply that fails later adds none", () => {
  const f = fixture();
  const stop = f.start();
  f.retry.keep(save("book"), "scope", unreachable);
  stop();
  assert.equal(f.delay(), null);
  f.retry.keep(save("book"), "scope", unreachable);
  f.start();
  f.online();
  assert.equal(f.delay(), null);
});
