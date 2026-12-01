import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  NativeAudioStateSynchronizer,
  NativeForegroundSyncGate,
  refreshDeclinedTrackChange
} from "../src/nativeAudioState.ts";

const TIMEOUT_MS = 5000;

type GateStep =
  | { kind: "background" }
  | { kind: "foreground" }
  | { kind: "nativeState" }
  | { kind: "wait"; ms: number };

const gateStep: fc.Arbitrary<GateStep> = fc.oneof(
  fc.constant({ kind: "background" as const }),
  fc.constant({ kind: "foreground" as const }),
  fc.constant({ kind: "nativeState" as const }),
  // From a moment to a night in the background.
  fc.record({ kind: fc.constant("wait" as const), ms: fc.oneof(fc.integer({ min: 0, max: 2 * TIMEOUT_MS }), fc.integer({ min: 0, max: 8 * 3_600_000 })) })
);

// f9c39b87, cd7a572b (and 9006fe72, 149a4750, which bounded the wait): after
// time in the background the native player reports first, however long the
// app was away, and a player that never reports cannot hold the server off
// for more than the grace period.
test("server adoption waits for the native player after a background stay, and only for the grace period", () => {
  check(fc.property(fc.array(gateStep, { maxLength: 30 }), (steps) => {
    let now = 0;
    const gate = new NativeForegroundSyncGate(() => now, TIMEOUT_MS);
    let phase: { kind: "idle" } | { kind: "background" } | { kind: "resuming"; since: number } = { kind: "idle" };
    let backgrounds = 0;

    for (const action of steps) {
      if (action.kind === "wait") {
        now += action.ms;
      } else if (action.kind === "background") {
        gate.backgrounded();
        backgrounds += 1;
        phase = { kind: "background" };
      } else if (action.kind === "foreground") {
        gate.foregrounded();
        if (phase.kind === "background") phase = { kind: "resuming", since: now };
      } else {
        const waiting = phase.kind === "resuming" && now < phase.since + TIMEOUT_MS;
        assert.equal(gate.nativeStateReceived(), waiting, "only the report after resume is the handoff");
        if (phase.kind === "resuming") phase = { kind: "idle" };
      }

      const defer = phase.kind === "background"
        || (phase.kind === "resuming" && now < phase.since + TIMEOUT_MS);
      assert.equal(gate.shouldDeferServerAdoption(), defer, `${phase.kind} at ${now}`);
      assert.ok(gate.msUntilDeadline() <= TIMEOUT_MS);
      assert.equal(gate.generation, backgrounds);
    }
  }));
});

type SyncStep =
  | { kind: "state"; positionSeconds: number; isPlaying: boolean }
  | { kind: "seekStarts" }
  | { kind: "seekEnds" };

const syncStep: fc.Arbitrary<SyncStep> = fc.oneof(
  { weight: 3, arbitrary: fc.record({ kind: fc.constant("state" as const), positionSeconds: fc.nat(36_000), isPlaying: fc.boolean() }) },
  { weight: 1, arbitrary: fc.constant({ kind: "seekStarts" as const }) },
  { weight: 1, arbitrary: fc.constant({ kind: "seekEnds" as const }) }
);

// cd7a572b: work waiting on the native clock runs when a state has reached
// the web clock, not while a seek is still holding that state back.
test("each native state that reaches the clock is announced once, with the newest position applied", () => {
  check(fc.property(fc.array(syncStep, { maxLength: 30 }), (steps) => {
    const events: string[] = [];
    const audio = {
      currentTime: 0,
      seeking: false,
      dispatchEvent(event: Event) {
        events.push(event.type);
        return true;
      }
    };
    let announced = 0;
    const synchronizer = new NativeAudioStateSynchronizer(audio, () => {
      announced += 1;
      assert.equal(audio.seeking, false, "never announced mid-seek");
    });
    let playing = false;
    let held: SyncStep & { kind: "state" } | null = null;
    let applied = 0;

    for (const action of steps) {
      const before = { time: audio.currentTime, events: events.length };
      let reached: SyncStep & { kind: "state" } | null = null;
      if (action.kind === "seekStarts") {
        audio.seeking = true;
      } else if (action.kind === "seekEnds") {
        audio.seeking = false;
        playing = synchronizer.afterSeek(playing);
        reached = held;
        held = null;
      } else {
        playing = synchronizer.receive(action, playing);
        if (audio.seeking) held = action;
        else {
          reached = action;
          held = null;
        }
      }

      if (reached) {
        applied += 1;
        assert.ok(Math.abs(audio.currentTime - reached.positionSeconds) <= 0.75);
        assert.equal(playing, reached.isPlaying);
      } else {
        assert.deepEqual({ time: audio.currentTime, events: events.length }, before, "nothing moves the clock");
      }
      assert.equal(announced, applied);
    }
  }));
});

// c2f98bcc: a declined track change is offered again from the live clock. Its
// stored position is stale by then, and seeking to it pulls playback backwards.
test("a re-offered track change carries the live position on the same track start", () => {
  const seconds = fc.integer({ min: 0, max: 360_000 }).map((value) => value / 10);
  check(fc.property(
    fc.record({ trackId: fc.constant("track"), positionSeconds: seconds, bookPositionSeconds: seconds, isPlaying: fc.boolean() }),
    fc.record({ positionSeconds: fc.oneof(seconds, fc.constant(NaN)), isPlaying: fc.boolean() }),
    (declined, tick) => {
      fc.pre(declined.bookPositionSeconds >= declined.positionSeconds);
      const offer = refreshDeclinedTrackChange(declined, tick);
      const trackStart = declined.bookPositionSeconds - declined.positionSeconds;
      assert.equal(offer.trackId, declined.trackId);
      assert.equal(offer.isPlaying, tick.isPlaying);
      assert.equal(offer.positionSeconds, Number.isFinite(tick.positionSeconds) ? tick.positionSeconds : declined.positionSeconds);
      assert.ok(Math.abs(offer.bookPositionSeconds - offer.positionSeconds - trackStart) < 1e-6);
    }
  ));
});
