import assert from "node:assert/strict";
import test from "node:test";
import type { ChapterNotesBook } from "../src/api.ts";
import { groupNotesBooks, missingChapters, notesAction } from "../src/chapterNotesBooks.ts";

function book(title: string, written: number, overrides: Partial<ChapterNotesBook> = {}): ChapterNotesBook {
  return {
    id: title, title, author: null, total: 10, written, saved: written,
    missing: written < 10 ? [[written, 9]] : [], canMake: true, generation: null, ...overrides
  };
}

test("books are grouped by what their notes still need", () => {
  const groups = groupNotesBooks([
    book("Done", 10), book("Half", 5), book("Nearly", 9), book("B", 0), book("A", 0), book("No text", 0, { canMake: false })
  ]);
  const titles = Object.fromEntries(Object.entries(groups).map(([kind, books]) => [kind, books.map(entry => entry.title)]));
  assert.deepEqual(titles, { incomplete: ["Nearly", "Half"], none: ["A", "B"], unavailable: ["No text"], complete: ["Done"] });
});

test("missing chapters are numbered from one and long lists are cut short", () => {
  assert.equal(missingChapters([[2, 2], [6, 8]]), "3, 7–9");
  assert.equal(missingChapters([0, 2, 4, 6, 8, 10, 12, 14].map(index => [index, index + (index === 14 ? 3 : 0)])), "1, 3, 5, 7, 9, 11 and 5 more");
});

test("the button says what it would do", () => {
  assert.equal(notesAction(book("A", 0), true), "Write notes");
  assert.equal(notesAction(book("A", 7), true), "Add 3 missing");
  assert.equal(notesAction(book("A", 10), true), null);
  assert.equal(notesAction(book("A", 0, { canMake: false }), true), null);
  assert.equal(notesAction(book("A", 0, { saved: 4 }), false), "Transcribe");
  assert.equal(notesAction(book("A", 0, { saved: 10 }), false), null);
});
