import assert from "node:assert/strict";
import test from "node:test";
import { chordTones, keyOffsetFor, moodForSlide, MOODS } from "../src/wrappedMusic.ts";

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
