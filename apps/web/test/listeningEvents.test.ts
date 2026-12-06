import assert from "node:assert/strict";
import test from "node:test";
import {
  createListeningEventReporter,
  SKIP_BURST_MS,
  STOP_SETTLE_MS,
  type ListeningEvent
} from "../src/listeningEventsModel.ts";

function harness() {
  let clock = 1_000_000;
  let nextId = 1;
  const timers = new Map<number, { at: number; run: () => void }>();
  const sent: { bookId: string; event: ListeningEvent; keepalive: boolean }[] = [];
  const reporter = createListeningEventReporter({
    send: (bookId, event, keepalive) => sent.push({ bookId, event, keepalive }),
    now: () => clock,
    setTimer: (run, ms) => {
      const id = nextId++;
      timers.set(id, { at: clock + ms, run });
      return id;
    },
    clearTimer: (id) => timers.delete(id as number)
  });
  const advance = (ms: number) => {
    clock += ms;
    for (const [id, timer] of [...timers].sort((a, b) => a[1].at - b[1].at)) {
      if (timer.at <= clock && timers.delete(id)) timer.run();
    }
  };
  return { reporter, sent, advance };
}

test("a pause the listener asked for is recorded as a pause", () => {
  const { reporter, sent, advance } = harness();
  reporter.update({ bookId: "b", playing: true, positionSeconds: 100 });
  reporter.explainStop("paused");
  reporter.update({ bookId: "b", playing: false, positionSeconds: 101 });
  advance(STOP_SETTLE_MS);
  assert.deepEqual(sent.map((row) => row.event), [{ kind: "sessionEnded", reason: "paused" }]);
});

test("a stop nobody explained is unknown, and a stop that plays on at once is not a stop", () => {
  const { reporter, sent, advance } = harness();
  reporter.update({ bookId: "b", playing: true, positionSeconds: 0 });
  reporter.update({ bookId: "b", playing: false, positionSeconds: 5 });
  advance(500);
  reporter.update({ bookId: "b", playing: true, positionSeconds: 5 });
  advance(STOP_SETTLE_MS);
  assert.equal(sent.length, 0);
  reporter.update({ bookId: "b", playing: false, positionSeconds: 9 });
  advance(STOP_SETTLE_MS);
  assert.deepEqual(sent.map((row) => row.event), [{ kind: "sessionEnded", reason: "unknown" }]);
});

test("taps of the skip button in a row are one skip, and short nudges are not reported", () => {
  const { reporter, sent, advance } = harness();
  reporter.update({ bookId: "b", playing: true, positionSeconds: 600 });
  reporter.skipTo("b", 630, "button");
  reporter.skipTo("b", 660, "button");
  reporter.skipTo("b", 690, "button");
  advance(SKIP_BURST_MS);
  assert.deepEqual(sent.map((row) => row.event), [
    { kind: "skipForward", fromSeconds: 600, toSeconds: 690, source: "button" }
  ]);
  reporter.update({ bookId: "b", playing: true, positionSeconds: 700 });
  reporter.skipTo("b", 705, "scrub");
  reporter.skipTo("b", 650, "scrub");
  advance(SKIP_BURST_MS);
  assert.equal(sent.length, 1);
});

test("a jump in another book than the one loaded is ignored", () => {
  const { reporter, sent, advance } = harness();
  reporter.update({ bookId: "b", playing: true, positionSeconds: 0 });
  reporter.skipTo("other", 900, "chapter");
  advance(SKIP_BURST_MS);
  assert.equal(sent.length, 0);
});

test("setting the sleep timer again soon after it stopped the book is keeping going", () => {
  const { reporter, sent, advance } = harness();
  reporter.update({ bookId: "b", playing: true, positionSeconds: 0 });
  reporter.sleepTimerSet(30, false);
  assert.equal(sent.length, 0);
  reporter.explainStop("sleepTimer");
  reporter.update({ bookId: "b", playing: false, positionSeconds: 1800 });
  advance(STOP_SETTLE_MS);
  advance(60_000);
  reporter.sleepTimerSet(15, false);
  reporter.sleepTimerSet(10, true);
  assert.deepEqual(sent.map((row) => row.event), [
    { kind: "sessionEnded", reason: "sleepTimer" },
    { kind: "sleepTimerExtended", minutes: 15 },
    { kind: "sleepTimerExtended", minutes: 10 }
  ]);
});

test("closing the page while a book plays sends one last stop that outlives the page", () => {
  const { reporter, sent } = harness();
  reporter.update({ bookId: "b", playing: true, positionSeconds: 0 });
  reporter.pageClosing();
  assert.deepEqual(sent, [{ bookId: "b", event: { kind: "sessionEnded", reason: "closed" }, keepalive: true }]);
});

test("a book that is not on the server reports nothing", () => {
  const { reporter, sent, advance } = harness();
  reporter.update({ bookId: null, playing: true, positionSeconds: 0 });
  reporter.skipTo("device", 900, "button");
  reporter.sleepTimerSet(15, true);
  reporter.update({ bookId: null, playing: false, positionSeconds: 0 });
  advance(STOP_SETTLE_MS);
  reporter.pageClosing();
  assert.equal(sent.length, 0);
});
