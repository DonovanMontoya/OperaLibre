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
  // How the server answers when asked whether it can order a late save.
  const server = { orders: async () => true };
  const start = () => retry.start(async (waiting: WaitingProgressSave, ordered: boolean) => {
    if (!retry.release(waiting) || !ordered) return;
    const { bookId } = waiting.entry;
    sent.push(bookId);
    if (failure[bookId]) retry.keep(waiting.entry, waiting.scope, failure[bookId]);
    else retry.answered(bookId);
  }, () => server.orders());
  const settle = () => new Promise(resolve => setImmediate(resolve));
  return { retry, sent, failure, server, start, settle,
    delay: () => timer?.delay ?? null,
    async tick() { const due = timer; assert.ok(due, "a retry is waiting"); timer = null; due.run(); await settle(); },
    async online() { windowEvents.dispatchEvent(new Event("online")); await settle(); },
    async visibility(value: DocumentVisibilityState) {
      visibilityState = value;
      documentEvents.dispatchEvent(new Event("visibilitychange"));
      await settle();
    } };
}

test("an unanswered save is asked again more and more slowly until the server answers", async () => {
  const f = fixture();
  f.start();
  f.failure.book = unreachable;
  f.retry.keep(save("book"), "scope", unreachable);
  const delays: Array<number | null> = [];
  for (let attempt = 0; attempt < 8; attempt += 1) {
    delays.push(f.delay());
    await f.tick();
  }
  assert.deepEqual(delays, [1000, 2000, 4000, 8000, 16_000, 30_000, 30_000, 30_000]);
  f.failure.book = null;
  await f.tick();
  assert.equal(f.sent.length, 9);
  assert.equal(f.delay(), null, "nothing is asked once the server has answered");
});

test("clients that lost the same server do not all ask at the same moment", () => {
  const delays = [0, 0.5, 1].map(random => {
    const f = fixture(random);
    f.start();
    for (let attempt = 0; attempt < 6; attempt += 1) {
      f.retry.hold("book").settle(true);
      f.retry.keep(save("book"), "scope", unreachable);
      if (attempt < 5) f.retry.answered("other");
    }
    return f.delay();
  });
  assert.deepEqual(delays, [500, 750, 1000]);
});

for (const [name, error, asksAgain] of [
  ["no connection", unreachable, true],
  ["a timeout", new DOMException("aborted", "AbortError"), true],
  ["a captive network's own page", new SyntaxError("Unexpected token '<'"), true],
  ["500", new ApiError("", 500), true],
  ["502", new ApiError("", 502), true],
  ["503", new ApiError("", 503, 5), true],
  ["429", new ApiError("", 429), true],
  ["404 while a restarted server scans", new ApiError("", 404), true],
  ["400", new ApiError("", 400), false],
  ["401", new ApiError("", 401), false],
  ["403", new ApiError("", 403), false],
  ["409", new ApiError("", 409), false]
] as const) {
  test(`after ${name} the save is ${asksAgain ? "sent again" : "not sent again"}`, () => {
    const f = fixture();
    f.start();
    f.retry.keep(save("book"), "scope", error);
    assert.equal(f.delay() !== null, asksAgain);
  });
}

test("a book that was removed is given up on", async () => {
  const f = fixture();
  f.start();
  f.failure.book = new ApiError("Book not found", 404);
  f.retry.keep(save("book"), "scope", f.failure.book);
  while (f.delay() !== null) await f.tick();
  assert.equal(f.sent.length, 40);
});

test("the network returning or the app coming back asks within a second", async () => {
  const f = fixture();
  f.start();
  f.failure.book = unreachable;
  f.retry.keep(save("book"), "scope", unreachable);
  for (let attempt = 0; attempt < 6; attempt += 1) await f.tick();
  assert.equal(f.delay(), 30_000);
  await f.visibility("hidden");
  assert.equal(f.sent.length, 6, "hiding the app has its own save");
  assert.equal(f.delay(), 30_000, "a hidden tab keeps trying");
  await f.visibility("visible");
  assert.equal(f.delay(), 1000);
  await f.tick();
  assert.equal(f.sent.length, 7);
  f.failure.book = null;
  await f.online();
  await f.tick();
  assert.equal(f.sent.length, 8);
  assert.equal(f.delay(), null);
  await f.online();
  assert.equal(f.sent.length, 8);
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

test("tabs that hear the network return do not all ask at the same moment", async () => {
  const delays = await Promise.all([0, 0.5, 1].map(async random => {
    const f = fixture(random);
    f.start();
    for (const event of [1, 2, 3]) f.retry.keep(save("book"), `scope ${event}`, unreachable);
    await f.online();
    return f.delay();
  }));
  assert.deepEqual(delays, [500, 750, 1000]);
});

test("a server that cannot order a late save is asked once and sent nothing", async () => {
  const f = fixture();
  f.start();
  f.server.orders = async () => false;
  f.retry.keep(save("a"), "scope", unreachable);
  f.retry.keep(save("b"), "scope", unreachable);
  await f.tick();
  assert.deepEqual(f.sent, []);
  assert.equal(f.delay(), null);
});

test("a server that does not answer the question yet is asked again", async () => {
  const f = fixture();
  f.start();
  f.server.orders = async () => { throw unreachable; };
  f.retry.keep(save("book"), "scope", unreachable);
  await f.tick();
  assert.deepEqual(f.sent, []);
  assert.equal(f.delay(), 2000);
  f.server.orders = async () => true;
  await f.tick();
  assert.deepEqual(f.sent, ["book"]);
});

test("a retry waits as long as the server asked, even if the app comes back sooner", async t => {
  t.mock.timers.enable({ apis: ["Date"], now: 1_790_769_600_000 });
  const f = fixture();
  f.start();
  f.failure.book = new ApiError("", 503, 60);
  f.retry.keep(save("book"), "scope", f.failure.book);
  assert.equal(f.delay(), 60_000);
  t.mock.timers.tick(20_000);
  await f.visibility("visible");
  assert.equal(f.delay(), 40_000);
});

test("signing out forgets every waiting save, and a reply that fails later adds none", async () => {
  const f = fixture();
  const stop = f.start();
  f.retry.keep(save("book"), "scope", unreachable);
  stop();
  assert.equal(f.delay(), null);
  f.retry.keep(save("book"), "scope", unreachable);
  f.start();
  await f.online();
  assert.deepEqual(f.sent, []);
  assert.equal(f.delay(), null);
});

test("a held save waits out a finish and comes back only if the finish failed", async () => {
  const f = fixture();
  f.start();
  f.retry.keep(save("book"), "scope", unreachable);
  const held = f.retry.hold("book");
  await f.tick();
  assert.deepEqual(f.sent, []);
  held.settle(false);
  await f.tick();
  assert.deepEqual(f.sent, ["book"]);
});
