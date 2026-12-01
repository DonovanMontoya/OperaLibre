import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { parseGiftSyncMap } from "../src/giftLocalSync.ts";

const ms = (value: number) => Math.round(value * 1000) / 1000;

// A sentence at an arbitrary time, split into words whose times an aligner
// wrote at millisecond precision. Word spans cover "w w w ..." one letter each.
const sentence = fc.record({
  startSeconds: fc.double({ min: 0, max: 3600, noNaN: true }),
  gaps: fc.array(fc.double({ min: 0.01, max: 4, noNaN: true }), { minLength: 1, maxLength: 8 })
}).map(({ startSeconds, gaps }) => {
  const cuts = [startSeconds];
  for (const gap of gaps) cuts.push(cuts[cuts.length - 1] + gap);
  const endSeconds = cuts[cuts.length - 1];
  const words = gaps.map((_, index) => [ms(cuts[index]), ms(cuts[index + 1]), index * 2, 1]);
  return { startSeconds, endSeconds, href: "Text/one.xhtml", text: gaps.map(() => "w").join(" "), words };
});

// 1c88d5e0: word times rounded to the millisecond can land just before their sentence.
test("a sentence's own bounds rounded to the millisecond are valid word times", () => {
  check(fc.property(sentence, fragment => {
    const parsed = parseGiftSyncMap({ version: 2, precision: "sentence", fragments: [fragment] }, fragment.endSeconds + 1);
    assert.deepEqual(parsed.fragments[0].words, fragment.words);
  }));
});

// 1c88d5e0: the rounding allowance is not a licence for words from an earlier sentence.
test("a word that starts well before its sentence is never followed", () => {
  check(fc.property(sentence, fc.double({ min: 0.06, max: 30, noNaN: true }), (fragment, early) => {
    fc.pre(fragment.startSeconds - early >= 0);
    const words = [[fragment.startSeconds - early, fragment.words[0][1], 0, 1], ...fragment.words.slice(1)];
    assert.throws(() => parseGiftSyncMap({ version: 2, precision: "sentence", fragments: [{ ...fragment, words }] }, fragment.endSeconds + 1));
  }));
});
