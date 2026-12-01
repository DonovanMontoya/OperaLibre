import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { createForegroundProgressSync } from "../src/foregroundProgressSync.ts";
import { NativeForegroundSyncGate } from "../src/nativeAudioState.ts";

const GRACE_MS = 5000;

type Step =
  | { kind: "hide" } | { kind: "show" } | { kind: "pagehide" } | { kind: "nativeState" }
  | { kind: "openBook" } | { kind: "dispose" } | { kind: "wait"; ms: number };

const step: fc.Arbitrary<Step> = fc.oneof(
  { weight: 3, arbitrary: fc.constant<Step>({ kind: "hide" }) },
  { weight: 3, arbitrary: fc.constant<Step>({ kind: "show" }) },
  { weight: 1, arbitrary: fc.constant<Step>({ kind: "pagehide" }) },
  { weight: 2, arbitrary: fc.constant<Step>({ kind: "nativeState" }) },
  { weight: 1, arbitrary: fc.constant<Step>({ kind: "openBook" }) },
  { weight: 3, arbitrary: fc.integer({ min: 1, max: 4000 }).map((ms): Step => ({ kind: "wait", ms })) },
  { weight: 1, arbitrary: fc.constant<Step>({ kind: "dispose" }) }
);

/** Drives the real sync with a fake clock and records what it asked the app to do. */
function run(steps: Step[], nativeAudio: boolean, startHidden: boolean) {
  let now = 0;
  let visibilityState: DocumentVisibilityState = startHidden ? "hidden" : "visible";
  let book = 0;
  let disposed = false;
  const documentEvents = new EventTarget();
  const windowEvents = new EventTarget();
  const timers = new Map<number, { at: number; run: () => void }>();
  let nextTimer = 0;
  const log: Array<{ step: number; kind: Step["kind"] | "mount"; action: string; book: number; keepalive?: boolean; visible: boolean; disposed: boolean }> = [];
  let current: { index: number; kind: Step["kind"] | "mount" } = { index: -1, kind: "mount" };
  const record = (action: string, extra: { keepalive?: boolean } = {}) => log.push({
    step: current.index, kind: current.kind, action, book, visible: visibilityState === "visible", disposed, ...extra
  });
  const actions = () => {
    const opened = book;
    return {
      nativeAudio,
      async persistProgress(options?: { keepalive?: boolean }) { record("save", { keepalive: options?.keepalive }); },
      async adoptNewerServerProgress() { record(`adopt:${opened}`); },
      refreshClock() { record("refreshClock"); }
    };
  };
  const gate = new NativeForegroundSyncGate(() => now, GRACE_MS);
  const sync = createForegroundProgressSync(gate, actions, {
    get visibilityState() { return visibilityState; },
    addEventListener: documentEvents.addEventListener.bind(documentEvents),
    removeEventListener: documentEvents.removeEventListener.bind(documentEvents)
  }, {
    addEventListener: windowEvents.addEventListener.bind(windowEvents),
    removeEventListener: windowEvents.removeEventListener.bind(windowEvents),
    setTimeout(handler: TimerHandler, timeout = 0) {
      const id = ++nextTimer;
      timers.set(id, { at: now + timeout, run: handler as () => void });
      return id;
    },
    clearTimeout(id?: number) { if (id !== undefined) timers.delete(id); }
  });
  const maxTimers: number[] = [];
  steps.forEach((entry, index) => {
    current = { index, kind: entry.kind };
    if (entry.kind === "hide" || entry.kind === "show") {
      visibilityState = entry.kind === "hide" ? "hidden" : "visible";
      documentEvents.dispatchEvent(new Event("visibilitychange"));
    } else if (entry.kind === "pagehide") {
      windowEvents.dispatchEvent(new Event("pagehide"));
    } else if (entry.kind === "nativeState") {
      sync.nativeStateSynchronized();
    } else if (entry.kind === "openBook") {
      book += 1;
    } else if (entry.kind === "dispose") {
      sync.dispose();
      disposed = true;
    } else {
      const until = now + entry.ms;
      for (;;) {
        const due = [...timers].filter(([, timer]) => timer.at <= until).sort((a, b) => a[1].at - b[1].at)[0];
        if (!due) break;
        now = due[1].at;
        timers.delete(due[0]);
        due[1].run();
      }
      now = until;
    }
    maxTimers.push(timers.size);
  });
  return { log, maxTimers, timers };
}

const scenario = fc.record({
  steps: fc.array(step, { maxLength: 30 }),
  nativeAudio: fc.boolean(),
  startHidden: fc.boolean()
});

// 1de7074e, 23e80aec: the only saves made here are the last-chance ones, and coming back never writes.
test("progress is saved only as the page goes away, and always as a keepalive", () => {
  check(fc.property(scenario, ({ steps, nativeAudio, startHidden }) => {
    const { log } = run(steps, nativeAudio, startHidden);
    const disposedAt = steps.findIndex((entry) => entry.kind === "dispose");
    for (const [index, entry] of steps.entries()) {
      const saves = log.filter((item) => item.step === index && item.action === "save");
      const live = disposedAt < 0 || index < disposedAt;
      assert.equal(saves.length, live && (entry.kind === "hide" || entry.kind === "pagehide") ? 1 : 0, `${entry.kind} at ${index}`);
      for (const save of saves) assert.equal(save.keepalive, true);
    }
  }));
});

// 9e60a160: web audio redraws its clock on return; the native player's clock arrives on its own event.
test("returning to the foreground redraws the web clock once and never the native one", () => {
  check(fc.property(scenario, ({ steps, nativeAudio, startHidden }) => {
    const { log } = run(steps, nativeAudio, startHidden);
    const disposedAt = steps.findIndex((entry) => entry.kind === "dispose");
    for (const [index, entry] of steps.entries()) {
      const redraws = log.filter((item) => item.step === index && item.action === "refreshClock").length;
      const live = disposedAt < 0 || index < disposedAt;
      assert.equal(redraws, live && entry.kind === "show" && !nativeAudio ? 1 : 0);
    }
  }));
});

// cd7a572b: the server copy is adopted only once the native player has reported, or its grace period ran out.
test("server progress is never adopted while hidden, after teardown, or ahead of the native clock", () => {
  check(fc.property(scenario, ({ steps, nativeAudio, startHidden }) => {
    const { log, maxTimers } = run(steps, nativeAudio, startHidden);
    for (const size of maxTimers) assert.ok(size <= 1, "at most one retry is ever scheduled");
    let awaitingNative = startHidden;
    let shownAt: number | null = null;
    let now = 0;
    let book = 0;
    for (const [index, entry] of steps.entries()) {
      if (entry.kind === "dispose") {
        assert.deepEqual(log.filter((item) => item.step >= index && item.action.startsWith("adopt")), []);
        break;
      }
      if (entry.kind === "openBook") book += 1;
      const adoptions = log.filter((item) => item.step === index && item.action.startsWith("adopt"));
      for (const adoption of adoptions) {
        assert.ok(adoption.visible);
        // The retry timer outlives book changes and must act on the book now open.
        assert.equal(adoption.action, `adopt:${book}`);
      }
      if (entry.kind === "hide") { awaitingNative = true; shownAt = null; }
      if (nativeAudio && awaitingNative) {
        if (entry.kind === "wait") {
          const expires = shownAt === null ? Infinity : shownAt + GRACE_MS;
          if (now + entry.ms < expires) assert.equal(adoptions.length, 0, "grace period still running");
          // A native player that never reports must not block adoption for the rest of the session.
          else { assert.equal(adoptions.length, 1, "grace period ran out"); awaitingNative = false; }
        } else if (entry.kind === "nativeState" && shownAt !== null) {
          assert.equal(adoptions.length, 1);
          awaitingNative = false;
        } else {
          assert.equal(adoptions.length, 0, `${entry.kind} must wait for the native clock`);
        }
      }
      if (entry.kind === "show" && shownAt === null && awaitingNative) shownAt = now;
      if (entry.kind === "show" && !nativeAudio) assert.equal(adoptions.length, 1);
      if (entry.kind === "wait") now += entry.ms;
    }
  }));
});
