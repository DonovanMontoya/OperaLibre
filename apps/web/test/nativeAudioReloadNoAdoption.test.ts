import assert from "node:assert/strict";
import { test } from "node:test";
import { bridge, ControlElement } from "./nativeAudioHarness.ts";

const { attachNativeAudioPlayer } = await import("../src/nativeAudio.ts");

test("with nothing to take over, the first attachment loads the restored position", async () => {
  const audio = new ControlElement();
  const detach = attachNativeAudioPlayer(
    audio as unknown as HTMLAudioElement,
    () => undefined,
    () => undefined,
    {
      source: "file:///book/track-1.m4b",
      settings: () => ({ rate: 1, volume: 1 }),
      scopeKey: "reader:book",
      trackId: "track-1",
      bookOffsetSeconds: 0,
      queue: () => [],
      pendingPosition: () => 731,
      wantsPlayback: () => false,
      gain: () => 1,
      sleepTimerSeconds: () => 0,
      sleepAtChapterEnd: () => false,
      adopted: () => assert.fail("nothing was playing")
    },
    () => undefined,
    () => undefined,
    () => undefined,
    () => undefined
  );
  for (let tick = 0; tick < 50 && bridge.loads.length === 0; tick += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  assert.equal(bridge.loads[0]?.positionSeconds, 731);
  // A stale timer from the discarded page is still cleared before the load.
  assert.ok(bridge.calls.indexOf("setSleepTimer") < bridge.calls.indexOf("load"));
  detach();
});
