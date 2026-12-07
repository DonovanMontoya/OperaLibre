import assert from "node:assert/strict";
import test from "node:test";
import { chordTones, keyOffsetFor, moodForSlide, MOODS } from "../src/wrappedMusic.ts";
import { GENRE_THEMES, type GenreThemeName, type WrappedSlideKind } from "../src/wrappedModel.ts";

const SLIDE_KINDS: WrappedSlideKind[] = [
  "intro", "empty", "minutes", "topBook", "pullBooks", "topBooks", "fastest", "author", "narrator",
  "genres", "clock", "rhythm", "speed", "finished", "summary"
];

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

test("every slide has a mood", () => {
  for (const kind of SLIDE_KINDS) assert.ok(MOODS[moodForSlide({ kind })], kind);
  assert.equal(moodForSlide({ kind: "finished" }), "anthem");
  assert.equal(moodForSlide({ kind: "empty" }), "hush");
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

test("each genre theme plays its own mood on the genres slide", () => {
  for (const theme of Object.keys(GENRE_THEMES) as GenreThemeName[]) {
    assert.equal(moodForSlide({ kind: "genres", theme }), theme);
    assert.ok(MOODS[theme], theme);
  }
  assert.equal(moodForSlide({ kind: "genres" }), "bounce");
});

test("seventh chords add the seventh above the triad", () => {
  assert.deepEqual(chordTones("major", 0, true), [0, 4, 7, 11]);
  assert.deepEqual(chordTones("harmonic", 4), [7, 11, 14]);
});
