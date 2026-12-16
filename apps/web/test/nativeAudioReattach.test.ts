import assert from "node:assert/strict";
import { test } from "node:test";
import { bridge, ControlElement, emit } from "./nativeAudioHarness.ts";

const { attachNativeAudioPlayer, forgetDetachedNativeClock } = await import("../src/nativeAudio.ts");
bridge.adoptable = undefined;

function attach(audio: ControlElement, trackId: string, pending?: number, bufferingChanged?: (waiting: boolean) => void, callbacks?: {
  adopted?: (session: unknown) => void;
  trackChanged?: (trackId: string, position: number, bookPosition: number, wantsPlayback: boolean) => boolean;
  error?: (message: string) => void;
  fallback?: (position: number, resume: boolean) => void;
}) {
  return attachNativeAudioPlayer(
    audio as unknown as HTMLAudioElement,
    callbacks?.error ?? (() => undefined),
    callbacks?.fallback ?? (() => undefined),
    {
      source: `file:///book/${trackId}.m4b`,
      settings: () => ({ rate: 1, volume: 1 }),
      scopeKey: "reader:book",
      trackId,
      bookOffsetSeconds: 0,
      queue: () => [],
      pendingPosition: () => pending,
      wantsPlayback: () => false,
      bufferingChanged,
      gain: () => 1,
      sleepTimerSeconds: () => 0,
      sleepAtChapterEnd: () => false,
      adopted: callbacks?.adopted ?? (() => undefined)
    },
    callbacks?.trackChanged ?? (() => undefined),
    () => undefined,
    () => undefined,
    () => undefined
  );
}

test("the native clock distinguishes buffering from a listener pause", async () => {
  const audio = new ControlElement();
  const buffering: boolean[] = [];
  const detach = attach(audio, "track-1", 30, waiting => buffering.push(waiting));
  try {
    await loaded();
    const state = { trackId: "track-1", durationSeconds: 1800, readyToPlay: true, positionReady: true };
    emit("state", { ...state, positionSeconds: 31, isPlaying: true });
    emit("state", { ...state, positionSeconds: 32, isPlaying: false, isBuffering: true });
    emit("state", { ...state, positionSeconds: 32, isPlaying: false, isBuffering: true });
    assert.deepEqual(buffering, [true]);
    assert.equal(audio.currentTime, 32);
    emit("state", { ...state, positionSeconds: 32, isPlaying: false, isBuffering: false });
    assert.deepEqual(buffering, [true, false]);
    emit("state", { ...state, positionSeconds: 33, isPlaying: true });
    assert.equal(audio.currentTime, 33);
  } finally {
    detach();
  }
});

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

test("a same-track refresh keeps the last quarter-second ticks on older iOS builds", async () => {
  const audio = new ControlElement();
  const detach = attach(audio, "track-1", 120);
  await loaded();
  for (const positionSeconds of [120, 120.25, 120.5, 120.75]) {
    emit("state", { trackId: "track-1", positionSeconds, durationSeconds: 1800, isPlaying: true, readyToPlay: true });
  }
  detach();
  const next = attach(audio, "track-1");
  try {
    assert.equal((await loaded()).positionSeconds, 120.75);
  } finally {
    next();
  }
});

test("a refresh between ticks resumes where AVPlayer stopped", async () => {
  const audio = new ControlElement();
  const detach = attach(audio, "track-1", 120);
  await loaded();
  emit("state", { trackId: "track-1", positionSeconds: 121, durationSeconds: 1800, isPlaying: true, readyToPlay: true });
  const stop = Promise.withResolvers<Record<string, unknown>>();
  bridge.stopResult = stop.promise;
  detach();
  bridge.stopResult = undefined;
  const count = bridge.loads.length;
  const next = attach(audio, "track-1");
  try {
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(bridge.loads.length, count, "the replacement loaded before stop completed");
    stop.resolve({ scopeKey: "reader:book", trackId: "track-1", positionSeconds: 121.19 });
    assert.equal((await loaded()).positionSeconds, 121.19);
  } finally {
    next();
  }
});

test("a stop reply for another book or queue item cannot move the replacement clock", async () => {
  for (const [scopeKey, trackId] of [["reader:other", "track-1"], ["reader:book", "track-2"]]) {
    const audio = new ControlElement();
    const detach = attach(audio, "track-1", 120);
    await loaded();
    bridge.stopResult = Promise.resolve({ scopeKey, trackId, positionSeconds: 2 });
    detach();
    bridge.stopResult = undefined;
    const next = attach(audio, "track-1");
    try {
      assert.equal((await loaded()).positionSeconds, 120);
    } finally {
      next();
    }
  }
});

test("the carried clock yields to a pending seek, another track, and CarPlay", async () => {
  const audio = new ControlElement();
  let detach = attach(audio, "track-1", 600);
  await loaded();
  bridge.stopResult = Promise.resolve({ scopeKey: "reader:book", trackId: "track-1", positionSeconds: 600.2 });
  detach();
  bridge.stopResult = undefined;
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

test("an accepted native transition keeps the live queue and sleep timer while the next file buffers", async () => {
  let wantsPlayback: boolean | undefined;
  const detach = attach(new ControlElement(), "track-1", 30, undefined, {
    trackChanged: (_trackId, _position, _bookPosition, requested) => {
      wantsPlayback = requested;
      return true;
    }
  });
  await loaded();
  const callsBeforeTransition = bridge.calls.length;
  emit("trackChanged", {
    trackId: "track-2", positionSeconds: 1, bookPositionSeconds: 181,
    isPlaying: false, isBuffering: true
  });
  detach();
  bridge.adoptable = { positionSeconds: 2, sleepTimerSeconds: 45, sleepAtChapterEnd: false };
  let adopted = false;
  const next = attach(new ControlElement(), "track-2", 1, undefined, {
    adopted: () => { adopted = true; }
  });
  try {
    await new Promise((resolve) => setTimeout(resolve, 0));
    assert.equal(wantsPlayback, true, "buffering lost the native playback intent");
    assert.equal(adopted, true, "the next web clock did not take over the live player");
    assert.deepEqual(bridge.calls.slice(callsBeforeTransition), ["getAdoptableSession"]);
  } finally {
    next();
    bridge.adoptable = undefined;
  }
});

test("an error from another native track or book cannot stop the active stream", async () => {
  const errors: string[] = [];
  const audio = new ControlElement();
  const detach = attach(audio, "track-1", 30, undefined, { error: message => errors.push(message) });
  try {
    await loaded();
    emit("state", { trackId: "track-1", positionSeconds: 31, durationSeconds: 180, readyToPlay: true, isPlaying: true });
    emit("error", { trackId: "track-2", message: "Future file unavailable" });
    emit("error", { scopeKey: "reader:another-book", trackId: "track-1", message: "Old book failed" });
    assert.deepEqual(errors, []);
    assert.equal(audio.muted, true);
  } finally {
    detach();
  }
});

test("a stalled native stream stays on the native player when Play can retry", async () => {
  const errors: string[] = [];
  const fallbacks: number[] = [];
  const audio = new ControlElement();
  const detach = attach(audio, "track-1", 30, undefined, {
    error: message => errors.push(message),
    fallback: position => fallbacks.push(position)
  });
  try {
    await loaded();
    emit("state", { trackId: "track-1", positionSeconds: 31, durationSeconds: 180, readyToPlay: true, isPlaying: true });
    emit("error", { trackId: "track-1", message: "Tap Play to retry", retryInNative: true, positionSeconds: 34 });
    assert.deepEqual(errors, ["Tap Play to retry"]);
    assert.deepEqual(fallbacks, []);
    assert.equal(audio.currentTime, 34);
    assert.equal(audio.muted, true);
  } finally {
    detach();
  }
});


test("a declined native advance leaves the original attachment in charge of cleanup", async () => {
  const detach = attach(new ControlElement(), "track-1", 30, undefined, { trackChanged: () => false });
  await loaded();
  const firstStop = bridge.calls.length;
  emit("trackChanged", { trackId: "track-2", positionSeconds: 1, bookPositionSeconds: 181, isPlaying: true });
  detach();
  assert.deepEqual(bridge.calls.slice(firstStop), ["stop"]);
});
