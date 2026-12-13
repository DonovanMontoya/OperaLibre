import assert from "node:assert/strict";
import test from "node:test";
import { chapterNoteCoverage } from "../src/chapterNoteCoverage.ts";

const chapters = Array.from({ length: 30 }, (_, index) => ({ title: String(index + 1), startSeconds: index * 60 }));
const book = { title: "Book", chapters };
const notes = chapters.map((chapter, index) => ({
  ...chapter, index, endSeconds: null, source: "ebook" as const, charactersOfText: 10, summary: "Saved"
}));

test("coverage counts distinct summaries for current chapters only", () => {
  const partial = chapterNoteCoverage(book, [
    ...notes.slice(0, 7), notes[0], { ...notes[7], summary: undefined },
    { ...notes[8], title: "Old" }, { ...notes[9], startSeconds: 0 }, { ...notes[10], index: 31 }
  ]);
  assert.equal(partial.count, 7);
  assert.equal(partial.missing, 23);
  assert.deepEqual(partial.ranges, ["8–30"]);
});

test("gaps stay at their chapter positions", () => {
  const gaps = chapterNoteCoverage(book, notes.filter(note => ![5, 21, 22].includes(note.index)));
  assert.deepEqual(gaps.ranges, ["6", "22–23"]);
  assert.equal(gaps.slots[5], false);
  assert.equal(gaps.slots[6], true);
  assert.equal(chapterNoteCoverage(book, notes).missing, 0);
});

test("books without markers use the same whole-book chapter as generation", () => {
  const whole = { title: "Book", chapters: [] };
  assert.equal(chapterNoteCoverage(whole, []).missing, 1);
  assert.equal(chapterNoteCoverage(whole, [{ ...notes[0], title: "Book" }]).missing, 0);
});
