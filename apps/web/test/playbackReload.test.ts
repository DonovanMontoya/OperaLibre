import assert from "node:assert/strict";
import test from "node:test";
import { loadHook } from "./hookHarness.ts";

type Pending = { trackId: string; positionSeconds: number };

/** The controls of a playing book over a bare element that records what is asked of it. */
function player({ error, currentTime, known = { trackId: "second", positionSeconds: currentTime }, pending = null }: {
  error: boolean; currentTime: number; known?: Pending | null; pending?: Pending | null;
}) {
  const ref = <T>(current: T) => ({ current });
  const noop = () => {};
  const calls: string[] = [];
  const refusals: Array<() => void> = [];
  const waiting: boolean[] = [];
  const drawn: number[] = [];
  const pendingSeekRef = ref<Pending | null>(pending);
  const lastPlaceRef = ref<Pending | null>(pending ?? known);
  const audio = {
    currentTime, duration: 600, paused: true, volume: 1, currentSrc: "/stream",
    error: error ? { code: 2 } : null,
    load() {
      calls.push(`load holding ${pendingSeekRef.current?.positionSeconds ?? "nothing"}`);
      this.currentTime = 0;
      this.error = null;
    },
    play() {
      calls.push("play");
      return new Promise<void>((_resolve, reject) => { refusals.push(() => reject(new Error("refused"))); });
    }
  };
  const controls = loadHook("usePlaybackControls", {
    "./reliability": {}, "./progressSeekIntent": { recordProgressSeekIntent: noop, progressSeekStorage: noop },
    "./api": { getServerStorageKey: noop }, "./formatting": { trackOffsetSeconds: () => 600 }, "./bookVolume": { BOOK_GAIN_DEFAULT: 1 },
    "./offlinePlayback": { playbackRestoreBookAfterAction: (_prior: unknown, id: string) => id },
    "./playbackGain": {}, "./carPlay": { carPlaybackOwnsEngine: () => false }, "./playbackPending": { ownsPendingPlay: () => true },
    "./nativeAudio": {}, "./native": {}, "./nativeAudioStartup": {}, "./playbackSpeed": {}, "./appStorage": {}
  })({
    audioRef: ref(audio), currentTrackKey: "second", currentTrack: { id: "second" }, playbackBook: { id: "book" },
    playbackBookIdRef: ref("book"), playbackTouchedRef: ref(false), playbackActionVersionRef: ref(0),
    resumeAutoplayPendingRef: ref(false), resumeReconciliationBookIdRef: ref(null), restoredProgressBookId: ref(null),
    setRestoredPlaybackBookId: noop, playCancelGenerationRef: ref(0), playPendingBookIdRef: ref(null),
    autoResumePlayEventPendingRef: ref(false), setPlayPending: (value: boolean) => { waiting.push(value); },
    setPosition: (value: number) => { drawn.push(value); }, nativeAudio: false, volume: 1,
    // What the last render drew. A move or an error in the same tick comes before the next.
    position: currentTime, lastPlaceRef, latestPlayRequestRef: ref(null), activeTrackIndex: 1, currentUser: { id: "reader" },
    intentionalSeekGenerationRef: ref(new Map()), intentionalSeekTargetRef: ref(new Map()),
    persistProgress: async () => {}, setDuration: noop,
    clipPreviewBookIdRef: ref(null), playbackGainRef: ref(1),
    gainChainRef: ref({ isAttachedTo: () => false }), pendingSeekRef,
    setPendingSeek: (seek: Pending | null) => {
      lastPlaceRef.current = seek ?? pendingSeekRef.current ?? lastPlaceRef.current;
      pendingSeekRef.current = seek;
    }
  });
  return { audio, calls, controls, drawn, pendingSeekRef, refusals, waiting };
}

test("Play loads a failed file again with its place held first", () => {
  const f = player({ error: true, currentTime: 431.5 });
  f.controls.startPlayback(f.audio);
  assert.deepEqual(f.calls, ["load holding 431.5", "play"]);
  assert.deepEqual(f.pendingSeekRef.current, { trackId: "second", positionSeconds: 431.5 });
});

test("a place already held for the failed file outranks its empty clock", () => {
  const f = player({ error: true, currentTime: 0, pending: { trackId: "second", positionSeconds: 212 } });
  f.controls.startPlayback(f.audio);
  f.audio.error = { code: 4 };
  f.controls.startPlayback(f.audio);
  assert.deepEqual(f.calls, ["load holding 212", "play", "load holding 212", "play"]);
});

test("a move made while the file is failed is where it comes back", () => {
  const f = player({ error: true, currentTime: 0, pending: { trackId: "second", positionSeconds: 212 } });
  f.controls.setPlaybackPosition(f.audio, 90);
  f.controls.startPlayback(f.audio);
  assert.deepEqual(f.calls, ["load holding 90", "play"]);
});

test("Play on a healthy file never loads it again", () => {
  const f = player({ error: false, currentTime: 50 });
  f.controls.startPlayback(f.audio);
  assert.deepEqual(f.calls, ["play"]);
  assert.equal(f.pendingSeekRef.current, null);
});

test("a failed file whose clock went back to zero keeps the last known place", () => {
  const f = player({ error: true, currentTime: 0, known: { trackId: "second", positionSeconds: 431.5 } });
  f.controls.holdFailedPlace(f.audio);
  assert.deepEqual(f.pendingSeekRef.current, { trackId: "second", positionSeconds: 431.5 });
  // The start of a file is a place like any other.
  const start = player({ error: true, currentTime: 0, pending: { trackId: "second", positionSeconds: 0 } });
  start.controls.startPlayback(start.audio);
  assert.deepEqual(start.calls, ["load holding 0", "play"]);
});

test("a move made after the reload began and before the file has loaded wins", () => {
  const f = player({ error: true, currentTime: 0, known: { trackId: "second", positionSeconds: 212 } });
  f.controls.startPlayback(f.audio);
  assert.equal(f.audio.error, null);
  f.controls.setPlaybackPosition(f.audio, 90);
  assert.deepEqual(f.pendingSeekRef.current, { trackId: "second", positionSeconds: 90 });
});

test("the refusal of an earlier Play does not end the wait of a later one", async () => {
  const f = player({ error: false, currentTime: 50 });
  f.controls.startPlayback(f.audio);
  f.audio.error = { code: 2 };
  f.controls.startPlayback(f.audio);
  f.refusals[0]();
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(f.waiting, [true, true]);
  f.refusals[1]();
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(f.waiting, [true, true, false]);
});

test("a failed file whose clock still stands is left as it is until Play", () => {
  const f = player({ error: true, currentTime: 292.2, known: { trackId: "second", positionSeconds: 292 } });
  f.controls.holdFailedPlace(f.audio);
  assert.equal(f.pendingSeekRef.current, null);
  f.controls.startPlayback(f.audio);
  assert.deepEqual(f.calls, ["load holding 292.2", "play"]);
  assert.deepEqual(f.drawn, [292.2]);
});

test("reports from a failed file are neither drawn nor saved", () => {
  const f = player({ error: true, currentTime: 0, known: { trackId: "second", positionSeconds: 292 } });
  assert.equal(f.controls.showMediaClock(), false);
  assert.deepEqual(f.drawn, []);
  f.controls.holdFailedPlace(f.audio);
  assert.deepEqual(f.drawn, [292]);
});

for (const [move, to] of [["back", 60], ["forward", 300]] as const) {
  for (const clock of ["kept", "reset to zero"]) {
    test(`a move ${move} is held when the file fails in the same tick, with its clock ${clock}`, () => {
      const f = player({ error: false, currentTime: 120 });
      f.controls.seekTo(to);
      f.audio.error = { code: 2 };
      if (clock === "reset to zero") f.audio.currentTime = 0;
      f.controls.holdFailedPlace(f.audio);
      // A clock that kept the move is what the pause saves, as for any pause.
      assert.equal(f.pendingSeekRef.current?.positionSeconds ?? f.audio.currentTime, to);
      f.controls.startPlayback(f.audio);
      assert.deepEqual(f.calls, [`load holding ${to}`, "play"]);
    });
  }
}

test("a clock update is a known place before it is drawn", () => {
  const f = player({ error: false, currentTime: 120 });
  f.audio.currentTime = 124;
  f.controls.showMediaClock();
  f.audio.error = { code: 2 };
  f.audio.currentTime = 0;
  f.controls.holdFailedPlace(f.audio);
  assert.deepEqual(f.pendingSeekRef.current, { trackId: "second", positionSeconds: 124 });
});

test("the place of another file is never held for this one", () => {
  const f = player({ error: true, currentTime: 0, known: { trackId: "first", positionSeconds: 590 } });
  f.controls.holdFailedPlace(f.audio);
  assert.equal(f.pendingSeekRef.current, null);
});

test("a file that fails while a clip plays is held where the listener left it once the clip is over", () => {
  // A clip at 30 played over a place at 200; ending it moves back there.
  const f = player({ error: false, currentTime: 200 });
  f.controls.setPlaybackPosition(f.audio, 30);
  f.audio.error = { code: 2 };
  f.audio.currentTime = 0;
  f.controls.holdFailedPlace(f.audio);
  f.controls.setPlaybackPosition(f.audio, 200);
  assert.deepEqual(f.pendingSeekRef.current, { trackId: "second", positionSeconds: 200 });
});
