import assert from "node:assert/strict";
import { test } from "node:test";
import { bridge, ControlElement, emit } from "./nativeAudioHarness.ts";
import { clipPreviewFlag, forgetInterruptedClipPreview, interruptedClipPreviewStart } from "../src/clips.ts";

const { attachNativeAudioPlayer } = await import("../src/nativeAudio.ts");
bridge.adoptable = { positionSeconds: 500 };
bridge.retainListeners = true;

test("an interrupted preview cannot be adopted and stays excluded until the restored native position is ready", async () => {
  const values = new Map([["operalibre.clipPreview:server:reader:book", "1"]]);
  const storage = { getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
    removeItem: (key: string) => { values.delete(key); } };
  let previewing = false;
  let established = 0;
  const audio = new ControlElement();
  const detach = attachNativeAudioPlayer(
    audio as unknown as HTMLAudioElement,
    () => undefined,
    () => undefined,
    {
      source: "file:///book/track-1.m4b",
      settings: () => ({ rate: 1, volume: 1 }),
      allowAdoption: false,
      clipPreview: () => previewing,
      normalPositionReady: () => {
        established += 1;
        if (!previewing) forgetInterruptedClipPreview(storage, "server", "reader", "book", 1);
      },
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
  assert.ok(!bridge.calls.includes("getAdoptableSession"), "a playing preview must not be offered for adoption");
  emit("state", { trackId: "track-1", positionSeconds: 500, durationSeconds: 7200,
    readyToPlay: true, positionReady: true, clipPreview: true });
  assert.equal(audio.currentTime, 731);
  assert.equal(established, 0);
  assert.equal(interruptedClipPreviewStart(storage, "server", "reader", "book"), 1);
  emit("state", { trackId: "track-1", positionSeconds: 731, durationSeconds: 7200,
    readyToPlay: false, positionReady: false, clipPreview: false });
  assert.equal(established, 0);
  emit("state", { trackId: "track-1", positionSeconds: 731, durationSeconds: 7200,
    readyToPlay: true, positionReady: true, clipPreview: false });
  assert.equal(established, 1);
  assert.equal(interruptedClipPreviewStart(storage, "server", "reader", "book"), null);
  // A later native tick cannot remove a newer preview's durable marker.
  storage.setItem("operalibre.clipPreview:server:reader:book", "2");
  previewing = true;
  emit("state", { trackId: "track-1", positionSeconds: 731, durationSeconds: 7200,
    readyToPlay: true, positionReady: true, clipPreview: false });
  assert.equal(interruptedClipPreviewStart(storage, "server", "reader", "book"), 2);
  detach();
});

test("native return acknowledgement protects progress from delayed preview state, ended and track changes", async () => {
  const flag = clipPreviewFlag(null, () => ({ serverKey: "server", userId: "reader" }));
  const audio = new ControlElement();
  const persisted: number[] = [];
  const trackChanges: string[] = [];
  audio.addEventListener("timeupdate", () => {
    if (flag.current === null) persisted.push(audio.currentTime);
  });
  audio.addEventListener("ended", () => {
    if (flag.current === null) persisted.push(audio.currentTime);
  });
  const detach = attachNativeAudioPlayer(audio as unknown as HTMLAudioElement,
    () => undefined, () => undefined, {
      source: "file:///book/track-1.m4b", scopeKey: "reader:book", trackId: "track-1", bookOffsetSeconds: 0,
      settings: () => ({ rate: 1, volume: 1 }), queue: () => [], pendingPosition: () => 731,
      wantsPlayback: () => false, gain: () => 1, sleepTimerSeconds: () => 0, sleepAtChapterEnd: () => false,
      clipPreview: () => flag.previewingBookId === "book", awaitingReturn: () => flag.returningBookId === "book",
      normalPositionReady: (position) => {
        if (flag.current === "book" && !flag.confirmReturn("book", position)) return false;
        persisted.push(audio.currentTime);
        return true;
      },
      adopted: () => assert.fail("this is an existing attachment")
    }, (track) => { trackChanges.push(track); }, () => undefined, () => undefined, () => undefined);
  for (let tick = 0; tick < 50 && bridge.loads.length < 2; tick += 1) await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(bridge.loads.length, 2);
  const state = (positionSeconds: number, clipPreview: boolean, ready = true) => ({
    trackId: "track-1", positionSeconds, durationSeconds: 7200, isPlaying: false,
    readyToPlay: ready, positionReady: ready, clipPreview
  });
  emit("state", state(731, false));
  persisted.length = 0;
  flag.current = "book";
  emit("state", state(500, true));
  flag.returnTo(731);
  audio.currentTime = 731; // The return seek updates the UI before AVPlayer acknowledges it.
  emit("state", state(501, true));
  emit("ended", state(540, true));
  emit("trackChanged", { ...state(0, true), trackId: "track-2", bookPositionSeconds: 7200 });
  assert.equal(audio.currentTime, 731);
  assert.equal(flag.current, "book");
  assert.deepEqual(persisted, []);
  assert.deepEqual(trackChanges, []);
  emit("state", state(731, false, false));
  assert.equal(flag.current, "book", "a pending or failed seek cannot release progress");
  emit("state", state(600, false));
  assert.equal(flag.current, "book", "a normal clock at the wrong position is not the return");
  assert.deepEqual(persisted, []);
  emit("state", state(731, false));
  assert.equal(flag.current, null);
  assert.deepEqual(persisted, [731]);
  emit("state", state(502, true));
  emit("ended", state(540, true));
  assert.equal(audio.currentTime, 731);
  assert.deepEqual(persisted, [731]);
  detach();
});
