import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { findActiveFragmentIndex, parseReadalongLabel } from "../src/readalong.ts";
import type { SyncFragment } from "../src/types.ts";

// Whole milliseconds: fast-check's doubles crowd towards zero, and a narration
// clock has to land anywhere in the book.
const millis = (min: number, max: number) => fc.integer({ min: min * 1000, max: max * 1000 }).map((value) => value / 1000);
const seconds = millis(0, 900);
const lead = fc.constantFrom(0, 0.15, 0.5);

// Sentences in narration order, with pauses of any length between them.
const fragments: fc.Arbitrary<SyncFragment[]> = fc
  .array(fc.tuple(millis(0, 120), millis(1, 30)),
    { minLength: 1, maxLength: 12 })
  .map((steps) => {
    let clock = 0;
    return steps.map(([pause, length], index) => {
      const startSeconds = clock + pause;
      clock = startSeconds + length;
      return { startSeconds, endSeconds: clock, href: "chapter.xhtml", text: `sentence ${index}` };
    });
  });

// c3d7caea
test("a sentence is not held through a long stretch nothing is mapped to", () => {
  check(fc.property(fragments, seconds, lead, (map, at, leadSeconds) => {
    const index = findActiveFragmentIndex(map, at, leadSeconds);
    if (index < 0) return;
    assert.ok(map[index].startSeconds <= at + leadSeconds);
    // Only a short pause may keep the sentence that preceded it.
    assert.ok(at + leadSeconds < map[index].endSeconds + leadSeconds + 5 + 1e-9,
      `sentence ${index} ended at ${map[index].endSeconds} but is active at ${at}`);
  }));
});

const titleWord = fc.constantFrom("The", "Long", "Road", "Home", "Winter", "Storm", "Letters", "Arrival", "Harbor");
const title = fc.array(titleWord, { minLength: 1, maxLength: 4 }).map((words) => words.join(" "));

// 91686c38
test("a bare number before a chapter title reads the same as a spelled-out chapter label", () => {
  check(fc.property(fc.integer({ min: 1, max: 400 }), title, fc.constantFrom(" ", "  ", ". ", ": ", " - "),
    (number, name, separator) => {
      const labelled = parseReadalongLabel(`Chapter ${number}: ${name}`);
      assert.equal(labelled.number, number);
      assert.deepEqual(parseReadalongLabel(`${number}${separator}${name}`), labelled);
      assert.deepEqual(parseReadalongLabel(String(number)), { number, series: "", key: "" });
    }));
});
