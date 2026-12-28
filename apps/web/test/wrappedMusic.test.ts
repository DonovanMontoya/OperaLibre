import assert from "node:assert/strict";
import test from "node:test";
import { chordTones, keyOffsetFor, moodForSlide, MOODS, WrappedMusic } from "../src/wrappedMusic.ts";
import { stubGlobal } from "./globalStub.ts";

test("every mood pattern is one bar of sixteen steps", () => {
  for (const [name, mood] of Object.entries(MOODS)) {
    for (const part of ["kick", "snare", "hat", "bass", "arp", "bell", "toms"] as const) {
      const pattern = mood[part];
      if (pattern !== undefined) assert.match(pattern, /^[.xo]{16}$/, `${name}.${part}`);
    }
    assert.ok(mood.chords.length > 0, `${name} has chords`);
    assert.ok(mood.bpm >= 60 && mood.bpm <= 160, `${name} tempo`);
  }
});

test("the key comes from the listener and stays near A", () => {
  for (const seed of ["", "owner", "a", "someone-else", "x".repeat(200)]) {
    const offset = keyOffsetFor(seed);
    assert.ok(Number.isInteger(offset) && offset >= -3 && offset <= 4, seed);
    assert.equal(keyOffsetFor(seed), offset);
  }
});

test("chords are triads built from the scale", () => {
  assert.deepEqual(chordTones("major", 0), [0, 4, 7]);
  assert.deepEqual(chordTones("minor", 0), [0, 3, 7]);
  assert.deepEqual(chordTones("major", 4), [7, 11, 14]);
  assert.deepEqual(chordTones("minor", 5), [8, 12, 15]);
});

test("genres slide falls back when no theme is present", () => {
  assert.equal(moodForSlide({ kind: "genres" }), "bounce");
  assert.equal(moodForSlide({ kind: "finished" }), "anthem");
  assert.equal(moodForSlide({ kind: "empty" }), "hush");
});

test("seventh chords add the seventh above the triad", () => {
  assert.deepEqual(chordTones("major", 0, true), [0, 4, 7, 11]);
  assert.deepEqual(chordTones("harmonic", 4), [7, 11, 14]);
});

/** Web Audio with a clock the test moves by hand, recording when each sound starts. */
function fakeAudio() {
  const starts: number[] = [];
  const param = () => new Proxy({ value: 0 }, { get: (target, name) => (name in target ? Reflect.get(target, name) : () => {}) });
  const node = () => new Proxy({}, {
    get: (_target, name) => {
      if (name === "connect") return (next: unknown) => next;
      if (name === "start") return (when: number) => starts.push(when);
      if (name === "stop" || name === "disconnect") return () => {};
      return param();
    },
    set: () => true
  });
  class FakeAudioContext extends EventTarget {
    state = "suspended";
    currentTime = 0;
    sampleRate = 100;
    destination = node();
    createBuffer = () => ({ getChannelData: () => new Float32Array(4) });
    createGain = node;
    createDynamicsCompressor = node;
    createConvolver = node;
    createDelay = node;
    createBiquadFilter = node;
    createOscillator = node;
    createBufferSource = node;
    async resume() { this.change("running"); }
    async suspend() { this.change("suspended"); }
    change(state: string) {
      if (state === this.state) return;
      this.state = state;
      this.dispatchEvent(new Event("statechange"));
    }
  }
  let context: FakeAudioContext | null = null;
  class SharedContext extends FakeAudioContext {
    constructor() {
      super();
      context = this;
    }
  }
  const intervals = new Map<number, () => void>();
  let nextId = 1;
  const listeners = new Set<() => void>();
  const page = {
    hidden: false,
    addEventListener: (_type: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_type: string, listener: () => void) => listeners.delete(listener)
  };
  const restore = [
    stubGlobal("document", page),
    stubGlobal("window", {
      AudioContext: SharedContext,
      setInterval: (callback: () => void) => {
        intervals.set(nextId, callback);
        return nextId++;
      },
      clearInterval: (id: number) => intervals.delete(id),
      setTimeout: () => nextId++,
      clearTimeout: () => {}
    })
  ];
  Object.defineProperty(globalThis, "AudioContext", { value: FakeAudioContext, configurable: true });
  return {
    starts,
    intervals,
    context: () => context!,
    /** Let `seconds` of sound play, with the timer firing every 25 ms. */
    play(seconds: number) {
      for (let tick = 0; tick < Math.round(seconds / 0.025); tick += 1) {
        if (context!.state === "running") context!.currentTime += 0.025;
        for (const callback of [...intervals.values()]) callback();
      }
    },
    async hide(hidden: boolean) {
      page.hidden = hidden;
      for (const listener of listeners) listener();
      await Promise.resolve();
    },
    restore() {
      for (const undo of restore) undo();
      Reflect.deleteProperty(globalThis, "AudioContext");
    }
  };
}

test("the note timer runs only while the music can be heard, and never lays a note in the past", async () => {
  const audio = fakeAudio();
  try {
    // The browser holds the sound back until a tap: nothing to schedule yet.
    const music = WrappedMusic.start("owner", false, () => {})!;
    assert.equal(audio.intervals.size, 0);
    music.resume();
    await Promise.resolve();
    assert.equal(audio.intervals.size, 1);

    const sixteenth = 60 / MOODS.rise.bpm / 4;
    const check = (from: number, at: number) => {
      const played = [...new Set(audio.starts.slice(from))].sort((a, b) => a - b);
      assert.ok(played.length > 4, `${played.length} notes`);
      assert.ok(played[0] >= at, "the first note is still ahead");
      // Everything lands on one steady grid of sixteenths.
      for (const time of played) {
        const steps = (time - played[0]) / sixteenth;
        assert.ok(Math.abs(steps - Math.round(steps)) < 1e-6, String(time));
      }
    };
    audio.play(3);
    check(0, 0);

    for (const [stop, go] of [
      [() => audio.context().suspend(), () => music.resume()],
      [() => audio.hide(true), () => audio.hide(false)]
    ]) {
      await stop();
      assert.equal(audio.intervals.size, 0);
      const count = audio.starts.length;
      const at = audio.context().currentTime;
      audio.play(5);
      assert.equal(audio.starts.length, count);
      await go();
      await Promise.resolve();
      assert.equal(audio.intervals.size, 1, "one timer, not one per signal");
      audio.play(3);
      check(count, at);
    }

    music.dispose();
    assert.equal(audio.intervals.size, 0);
    audio.context().change("suspended");
    audio.context().change("running");
    assert.equal(audio.intervals.size, 0, "a finished story stays finished on the shared context");

    // Muted from the start: silent until the listener asks for sound.
    const muted = WrappedMusic.start("owner", true, () => {})!;
    await Promise.resolve();
    assert.equal(audio.intervals.size, 0);
    muted.setMuted(false);
    await Promise.resolve();
    assert.equal(audio.intervals.size, 1);
    muted.dispose();
  } finally {
    audio.restore();
  }
});
