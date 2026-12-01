import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { classifyPageGesture, narrationTextOffset, pageTurnAtEdge } from "../src/readerPagination.ts";
import type { SyncFragment } from "../src/types.ts";

const millis = (min: number, max: number) => fc.integer({ min: min * 1000, max: max * 1000 }).map((value) => value / 1000);
const words = fc.array(fc.stringMatching(/^[a-z]{1,9}$/), { minLength: 2, maxLength: 14 });

// A narrated sentence: with word timings (some of them unusable), or with
// only the sentence's own start and end as older maps have.
const fragment: fc.Arbitrary<SyncFragment> = fc
  .tuple(words, millis(0, 600), fc.array(fc.tuple(millis(0, 2), millis(0, 2)), { minLength: 14, maxLength: 14 }), fc.boolean())
  .map(([list, startSeconds, timings, timed]) => {
    const text = list.join(" ");
    let clock = startSeconds;
    let offset = 0;
    const timedWords = list.map((word, index) => {
      const [pause, length] = timings[index];
      const start = clock + pause;
      clock = start + length;
      const entry: [number, number, number, number] = [start, clock, offset, word.length];
      offset += word.length + 1;
      return entry;
    });
    return { startSeconds, endSeconds: clock + 0.5, href: "chapter.xhtml", text, ...(timed ? { words: timedWords } : {}) };
  });

const wordStarts = (text: string) => [...text.matchAll(/\S+/gu)].map((match) => match.index);

// 6fd6bff6
test("the place kept in view is a word of the sentence and never moves back as narration advances", () => {
  check(fc.property(fragment, millis(0, 40), millis(0, 40), (sentence, first, second) => {
    const [earlier, later] = [first, second].sort((a, b) => a - b).map((offset) => sentence.startSeconds - 2 + offset);
    const before = narrationTextOffset(sentence, earlier);
    const after = narrationTextOffset(sentence, later);
    assert.ok(wordStarts(sentence.text).includes(before) && wordStarts(sentence.text).includes(after));
    assert.ok(before <= after, `went from ${before} back to ${after}`);
  }));
});

// 6fd6bff6
test("by the end of a sentence its last word is the place kept in view", () => {
  check(fc.property(fragment, millis(0, 30), (sentence, past) => {
    // A word whose timing has no length cannot be followed; the last one that can be is.
    const timed = sentence.words?.filter(([start, end]) => end > start) ?? [];
    const last = timed.length ? timed.at(-1)![2] : wordStarts(sentence.text).at(-1);
    assert.equal(narrationTextOffset(sentence, sentence.endSeconds + past), last);
  }));
});

// c624b639
test("a follow lead shows the place the narration reaches that much later", () => {
  check(fc.property(fragment, millis(0, 40), fc.constantFrom(0.15, 0.5), (sentence, into, lead) => {
    const at = sentence.startSeconds - 2 + into;
    assert.equal(narrationTextOffset(sentence, at, lead), narrationTextOffset(sentence, at + lead));
    assert.ok(narrationTextOffset(sentence, at, lead) >= narrationTextOffset(sentence, at));
  }));
});

const width = fc.integer({ min: 320, max: 2800 });

// 2964717f, 5265fcb9
test("a tap at a thumb's reach from either side turns the page, and the middle never does", () => {
  check(fc.property(width, fc.integer({ min: 0, max: 1000 }), (screen, fraction) => {
    const nearEdge = (44 * fraction) / 1000;
    assert.equal(pageTurnAtEdge(nearEdge, screen), "prev");
    assert.equal(pageTurnAtEdge(screen - nearEdge, screen), "next");
    const reading = screen * 0.15 + (screen * 0.7 * fraction) / 1000;
    assert.equal(pageTurnAtEdge(reading, screen), null);
  }));
});

// 2964717f
test("the two page-turn margins mirror each other", () => {
  check(fc.property(width, fc.integer({ min: 0, max: 2800 }), (screen, pixel) => {
    const x = Math.min(pixel, screen);
    const mirrored = { prev: "next", next: "prev" } as const;
    const turn = pageTurnAtEdge(x, screen);
    assert.equal(pageTurnAtEdge(screen - x, screen), turn ? mirrored[turn] : null);
  }));
});

// 848038cd
test("a sweep that travels mostly sideways turns the page however far the thumb arcs", () => {
  check(fc.property(fc.integer({ min: 36, max: 900 }), fc.integer({ min: 0, max: 1000 }), fc.boolean(), fc.boolean(),
    fc.integer({ min: 1, max: 3000 }), (across, arc, leftward, upward, durationMs) => {
      const down = (across / 1.15) * (arc / 1000) * (upward ? -1 : 1);
      assert.equal(classifyPageGesture(leftward ? -across : across, down, durationMs), leftward ? "next" : "prev");
    }));
});

// 848038cd
test("a drag that travels mostly up or down never turns the page", () => {
  check(fc.property(fc.integer({ min: 13, max: 900 }), fc.integer({ min: 0, max: 999 }), fc.boolean(),
    fc.integer({ min: 1, max: 3000 }), (down, lean, leftward, durationMs) => {
      const across = (down * lean) / 1000;
      assert.equal(classifyPageGesture(leftward ? -across : across, down, durationMs), null);
    }));
});
