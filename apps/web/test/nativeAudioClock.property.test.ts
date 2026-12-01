import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { NativeAudioControlClock } from "../src/nativeAudioClock.ts";

const reading = fc.oneof(
  fc.integer({ min: -100, max: 36_000 }).map((value) => value / 4),
  fc.constantFrom(NaN, Infinity, -Infinity)
);

// 35d605af: a native report made before the player's resume seek is ready, or
// one that is not a position at all, must not move the control clock.
test("the control clock only ever holds a real position the native player was ready to report", () => {
  const step = fc.oneof(
    fc.record({ kind: fc.constant("native" as const), position: reading, ready: fc.boolean() }),
    fc.record({ kind: fc.constant("assign" as const), position: reading })
  );
  check(fc.property(reading, fc.array(step, { maxLength: 20 }), (initial, steps) => {
    let updates = 0;
    const audio = { dispatchEvent: () => (updates += 1, true) } as unknown as HTMLAudioElement;
    const clock = new NativeAudioControlClock(audio, "https://server/audio", initial);
    for (const action of steps) {
      const before = { time: audio.currentTime, updates };
      if (action.kind === "assign") {
        audio.currentTime = action.position;
      } else {
        clock.synchronizePosition(action.position, action.ready);
        const usable = action.ready && Number.isFinite(action.position) && action.position >= 0;
        if (usable) assert.deepEqual({ time: audio.currentTime, updates }, { time: action.position, updates: before.updates + 1 });
        else assert.deepEqual({ time: audio.currentTime, updates }, before);
      }
      assert.ok(Number.isFinite(audio.currentTime) && audio.currentTime >= 0);
    }
    clock.destroy();
  }));
});
