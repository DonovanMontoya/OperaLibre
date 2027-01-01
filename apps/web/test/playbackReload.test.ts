import assert from "node:assert/strict";
import test from "node:test";
import { loadHook } from "./hookHarness.ts";

type Pending = { trackId: string; positionSeconds: number };

/** The controls of a playing book over a bare element that records what is asked of it. */
function player({ error, currentTime, known = { trackId: "second", positionSeconds: currentTime }, pending = null, chosen = false }: {
  error: boolean; currentTime: number; known?: Pending | null; pending?: Pending | null;
  /** Whether the known place is a move the player has not been heard at yet. */
  chosen?: boolean;
}) {
  const ref = <T>(current: T) => ({ current });
  const noop = () => {};
  const calls: string[] = [];
  const refusals: Array<() => void> = [];
  const waiting: boolean[] = [];
  const drawn: number[] = [];
  const pendingSeekRef = ref<Pending | null>(pending);
  const place = pending ?? known;
  const lastPlaceRef = ref<Pending & { chosen: boolean } | null>(place && { ...place, chosen });
  const setPendingSeek = (seek: Pending | null) => {
    const place = seek ?? pendingSeekRef.current;
    if (place) lastPlaceRef.current = { ...place, chosen: true };
    pendingSeekRef.current = seek;
  };
  const audio = {
    currentTime, duration: 600, paused: true, seeking: false, playbackRate: 1, volume: 1, currentSrc: "/stream",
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
    "./nativeAudio": {}, "./native": {}, "./nativeAudioStartup": {}, "./playbackSpeed": { normalizePlaybackSpeed: (value: number) => value }, "./appStorage": { writeStoredSpeed: noop }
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
    persistProgress: async () => {}, setDuration: noop, setSpeed: noop,
    clipPreviewBookIdRef: ref(null), playbackGainRef: ref(1),
    gainChainRef: ref({ isAttachedTo: () => false }), pendingSeekRef,
    setPendingSeek
  });
  return { audio, calls, controls, drawn, setPendingSeek, pendingSeekRef, refusals, waiting };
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
  for (const clock of ["kept", "reset to zero", "still at the old place"]) {
    test(`a move ${move} is held when the file fails in the same tick, with its clock ${clock}`, () => {
      const f = player({ error: false, currentTime: 120 });
      f.controls.seekTo(to);
      f.audio.error = { code: 2 };
      if (clock === "reset to zero") f.audio.currentTime = 0;
      if (clock === "still at the old place") f.audio.currentTime = 120;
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

for (const speed of [1, 2, 3]) {
  test(`playback at ${speed}x that ran on after the last clock update keeps its own clock`, () => {
    const known = { trackId: "second", positionSeconds: 196 };
    const f = player({ error: true, currentTime: 196 + 4 * speed, known });
    f.controls.holdFailedPlace(f.audio);
    // Nothing is staged, so the pause saves the clock.
    assert.equal(f.pendingSeekRef.current, null);
    // The clock can still be lost before Play is pressed.
    f.audio.currentTime = 0;
    f.controls.startPlayback(f.audio);
    assert.deepEqual(f.calls, [`load holding ${196 + 4 * speed}`, "play"]);
  });
}

test("a clock further on than there was time to play is not a place", () => {
  const known = { trackId: "second", positionSeconds: 60 };
  const f = player({ error: true, currentTime: 120, known, chosen: true });
  f.controls.holdFailedPlace(f.audio);
  assert.equal(f.pendingSeekRef.current?.positionSeconds, 60);
});

test("a move still under way counts no playing time", () => {
  const known = { trackId: "second", positionSeconds: 105 };
  const f = player({ error: true, currentTime: 120, known, chosen: true });
  f.audio.seeking = true;
  f.controls.holdFailedPlace(f.audio);
  assert.equal(f.pendingSeekRef.current?.positionSeconds, 105);
});

test("a failure in the first second of a file stays there", () => {
  const f = player({ error: true, currentTime: 0.4, known: { trackId: "second", positionSeconds: 0 }, chosen: true });
  f.controls.holdFailedPlace(f.audio);
  assert.equal(f.pendingSeekRef.current, null);
  f.controls.startPlayback(f.audio);
  assert.deepEqual(f.calls, ["load holding 0.4", "play"]);
});

test("a new speed does not put what was played before it in doubt", () => {
  const known = { trackId: "second", positionSeconds: 100 };
  const f = player({ error: false, currentTime: 130, known });
  f.controls.updateSpeed(1);
  f.audio.playbackRate = 1;
  f.audio.error = { code: 2 };
  f.controls.holdFailedPlace(f.audio);
  assert.equal(f.pendingSeekRef.current, null);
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

/** Where a failure now leaves the listener, and where Play then loads from. */
function failAt(f: ReturnType<typeof player>, clock: number) {
  f.audio.error = { code: 2 };
  f.audio.currentTime = clock;
  f.controls.holdFailedPlace(f.audio);
  const held = f.pendingSeekRef.current?.positionSeconds ?? f.audio.currentTime;
  f.controls.startPlayback(f.audio);
  assert.deepEqual(f.calls.slice(-2), [`load holding ${held}`, "play"]);
  return held;
}

/** A clock report. The element says it is done seeking unless told otherwise. */
function report(f: ReturnType<typeof player>, clock: number, { seeking = false, event = "timeupdate" } = {}) {
  f.audio.currentTime = clock;
  f.audio.seeking = seeking;
  if (event === "seeked") f.controls.noteHeardPlace();
  else f.controls.showMediaClock();
}

for (const state of ["paused", "buffering"]) {
  test(`a rewind that never landed while ${state} is not undone by the old clock`, () => {
    const f = player({ error: false, currentTime: 120 });
    f.audio.paused = state === "paused";
    f.controls.seekTo(105);
    // However long it goes on, and even with seeking cleared, the clock stands where it was.
    for (let index = 0; index < 60; index += 1) report(f, 120, { seeking: index < 30 });
    assert.equal(failAt(f, 120), 105);
  });
}

for (const [name, steps, clock, held] of [
  ["a seek that landed and played on while updates were lost", [["seeked", 105]], 131, 131],
  ["a seek that landed late, once it is seen to play on", [["timeupdate", 124], ["timeupdate", 125.5]], 131, 131],
  ["a seek that landed late and was seen only once", [["timeupdate", 124]], 124, 105],
  ["the end of an earlier seek reported after the move", [["seeked", 120]], 120, 105],
  ["a trembling clock at the place that was left", [["timeupdate", 120], ["timeupdate", 120.3], ["timeupdate", 119.8], ["timeupdate", 120.4]], 120.4, 105],
  ["a seek reported at the old place first and then landing", [["timeupdate", 120], ["timeupdate", 105.2]], 109, 109]
] as const) {
  test(`after a rewind to 105, ${name} leaves ${held}`, () => {
    const f = player({ error: false, currentTime: 120 });
    f.controls.seekTo(105);
    for (const [event, at] of steps) report(f, at, { event });
    assert.equal(failAt(f, clock), held);
  });
}

test("of two quick moves the last one stands, whatever the first still reports", () => {
  const f = player({ error: false, currentTime: 120 });
  f.controls.seekTo(105);
  f.controls.seekTo(90);
  report(f, 105, { event: "seeked", seeking: true });
  report(f, 105, { event: "seeked" });
  assert.equal(failAt(f, 105), 90);
});

test("a skip past the end of a file is held at its end", () => {
  const f = player({ error: false, currentTime: 590 });
  f.controls.seekTo(630);
  assert.equal(failAt(f, 590), 600);
});

test("a place reached from a staged start stands when the file fails before it is heard", () => {
  const f = player({ error: false, currentTime: 0, pending: { trackId: "second", positionSeconds: 212 } });
  f.audio.currentSrc = "/stream";
  // The metadata arrived and the seek was asked for, which clears the staged place.
  f.controls.setPlaybackPosition(f.audio, 212);
  f.setPendingSeek(null);
  report(f, 0, { seeking: true });
  assert.equal(failAt(f, 0), 212);
});

test("a new file that fails before its first clock report stays at its start", () => {
  const f = player({ error: false, currentTime: 0, pending: { trackId: "second", positionSeconds: 0 } });
  f.setPendingSeek(null);
  assert.equal(failAt(f, 0), 0);
});

test("the return from a clip stands over the clip's own clock", () => {
  const f = player({ error: false, currentTime: 200 });
  f.controls.setPlaybackPosition(f.audio, 30);
  report(f, 30, { event: "seeked" });
  report(f, 38);
  // The clip is over and the player is sent back, but fails before it gets there.
  f.controls.setPlaybackPosition(f.audio, 200);
  report(f, 38);
  assert.equal(failAt(f, 38), 200);
});
