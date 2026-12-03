import assert from "node:assert/strict";
import { test } from "node:test";
import { bridge, ControlElement, emit } from "./nativeAudioHarness.ts";

const { attachNativeAudioPlayer, forgetDetachedNativeClock } = await import("../src/nativeAudio.ts");
bridge.adoptable = undefined;

function attach(audio: ControlElement, trackId: string, pending?: number) {
  return attachNativeAudioPlayer(
    audio as unknown as HTMLAudioElement,
    () => undefined,
    () => undefined,
    {
      source: `file:///book/${trackId}.m4b`,
      settings: () => ({ rate: 1, volume: 1 }),
      scopeKey: "reader:book",
      trackId,
      bookOffsetSeconds: 0,
      queue: () => [],
      pendingPosition: () => pending,
      wantsPlayback: () => false,
      gain: () => 1,
      sleepTimerSeconds: () => 0,
      sleepAtChapterEnd: () => false,
      adopted: () => undefined
    },
    () => undefined,
    () => undefined,
    () => undefined,
    () => undefined
  );
}

async function loaded() {
  const count = bridge.loads.length;
  for (let tick = 0; tick < 20 && bridge.loads.length === count; tick += 1) {
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  assert.equal(bridge.loads.length, count + 1, "attachment never loaded AVPlayer");
  return bridge.loads.at(-1)!;
}

test("a queue rebuild after restore reloads AVPlayer where the listener was", async () => {
  const audio = new ControlElement();
  // Restore: the pending seek seeds the first load, then loadedmetadata
  // consumes it, so the next attachment sees no pending seek.
  let detach = attach(audio, "track-1", 1209.75);
  assert.equal((await loaded()).positionSeconds, 1209.75);
  emit("state", { trackId: "track-1", positionSeconds: 1209.75, durationSeconds: 1800, isPlaying: false, readyToPlay: true, positionReady: true });
  // The listener skips ahead before the download scan lands.
  emit("intentionalSeek", { positionSeconds: 1239.75 });
  detach();

  detach = attach(audio, "track-1");
  const reload = await loaded();
  assert.equal(reload.positionSeconds, 1239.75);
  assert.equal(audio.currentTime, 1239.75, "the control clock showed 0:00");
  detach();
});

test("the carried clock yields to a pending seek, another track, and CarPlay", async () => {
  const audio = new ControlElement();
  let detach = attach(audio, "track-1", 600);
  await loaded();
  detach();
  detach = attach(audio, "track-1", 45);
  assert.equal((await loaded()).positionSeconds, 45, "a queued seek must win");
  detach();

  detach = attach(audio, "track-2");
  assert.equal((await loaded()).positionSeconds, 0, "another track inherited this clock");
  detach();

  detach = attach(audio, "track-2", 300);
  await loaded();
  detach();
  forgetDetachedNativeClock(audio as unknown as HTMLAudioElement);
  detach = attach(audio, "track-2");
  assert.equal((await loaded()).positionSeconds, 0, "the car's checkpoint owns the resume");
  detach();
});
