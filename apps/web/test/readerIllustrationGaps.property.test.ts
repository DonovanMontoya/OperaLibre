import assert from "node:assert/strict";
import test from "node:test";
import type { EpubBook } from "../src/epub/index.ts";
import { fc, SEED } from "./propertyCheck.ts";
import { findIllustrationGaps, illustrationGapAt } from "../src/readerIllustrationGaps.ts";
import type { Chapter } from "../src/types.ts";

// A spine section as the gap finder inspects it: prose, or a page that is
// only a picture (with at most a short caption).
function section(href: string, index: number, kind: "prose" | "picture") {
  const picture = { nodeType: 1, localName: "img", childNodes: [], getAttribute: () => "" };
  const text = kind === "prose" ? `Prose of ${href}, long enough to count as a page of reading text.` : "";
  const body = {
    nodeType: 1, localName: "body", textContent: text,
    childNodes: kind === "prose" ? [{ nodeType: 3, textContent: text }] : [picture],
    querySelector: () => kind === "picture" ? picture : null,
    querySelectorAll: () => kind === "picture" ? [picture] : []
  };
  return { href, index, document: { body }, load: async () => undefined, cfiFromElement: () => `${href}-cfi` };
}

function chapter(startSeconds: number, title: string): Chapter {
  return { id: String(startSeconds), title, trackId: "audio", trackIndex: 0, startSeconds, endSeconds: null, source: "embedded" };
}

// Narration that stops at the end of one prose section and resumes in a
// later one, with only other sections between them in the book.
function makeScenario(betweenArb: fc.Arbitrary<Array<"picture" | "prose">>) {
  return fc.record({
    between: betweenArb,
    proseEnds: fc.integer({ min: 20, max: 600 }),
    pause: fc.integer({ min: 15, max: 400 }),
    // Audio chapter markers inside the pause, as tenths of the way through it.
    markers: fc.uniqueArray(fc.integer({ min: 1, max: 9 }), { maxLength: 5 })
  }).map((input) => {
    const kinds = ["prose" as const, ...input.between, "prose" as const];
    const sections = kinds.map((kind, index) => section(`section-${index}.xhtml`, index, kind));
    const book = {
      spine: { get: (key: number | string) => typeof key === "number" ? sections[key] : sections.find((entry) => entry.href === key) },
      load: async () => undefined
    } as unknown as EpubBook;
    const resumes = input.proseEnds + input.pause;
    const fragments = [
      { startSeconds: input.proseEnds - 10, endSeconds: input.proseEnds, href: sections[0].href, text: "The last sentence before the pictures." },
      { startSeconds: resumes, endSeconds: resumes + 8, href: sections.at(-1)!.href, text: "The first sentence after them." }
    ];
    const chapters = [chapter(0, "Chapter 1"),
      ...input.markers.sort((a, b) => a - b).map((tenth, index) => chapter(input.proseEnds + (input.pause * tenth) / 10, `Chapter ${index + 2}`))];
    return { ...input, book, sections, fragments, chapters, resumes };
  });
}

const allPictures = makeScenario(fc.array(fc.constant("picture" as const), { minLength: 1, maxLength: 5 }));
const withProse = makeScenario(
  fc.array(fc.constantFrom("picture" as const, "prose" as const), { minLength: 1, maxLength: 5 })
    .filter((between) => between.includes("prose"))
);

// c3d7caea
test("picture pages narrated between two prose sections are shown in book order until the prose resumes", async () => {
  await fc.assert(fc.asyncProperty(allPictures, async ({ book, sections, fragments, chapters, proseEnds, resumes }) => {
    const gaps = await findIllustrationGaps(book, fragments, chapters);
    const pictures = sections.slice(1, -1).map((entry) => entry.href);
    const shown: string[] = [];
    let begun = false;
    for (let at = proseEnds; at < resumes; at += 0.25) {
      const gap = illustrationGapAt(gaps, at);
      // Once the reader has been turned to the pictures it stays on them.
      if (begun) assert.ok(gap, `no picture page at ${at}`);
      if (!gap) continue;
      begun = true;
      if (shown.at(-1) !== gap.href) shown.push(gap.href);
    }
    assert.deepEqual(shown, pictures);
    assert.equal(illustrationGapAt(gaps, resumes), null);
    assert.equal(illustrationGapAt(gaps, proseEnds - 0.5), null);
    for (const gap of gaps) assert.ok(gap.endSeconds > gap.startSeconds);
  }), { seed: SEED, numRuns: 300 });
});

// c3d7caea
test("a pause is never spent on a page that has text of its own to read", async () => {
  await fc.assert(fc.asyncProperty(withProse, async ({ book, fragments, chapters }) => {
    const gaps = await findIllustrationGaps(book, fragments, chapters);
    assert.deepEqual(gaps, []);
  }), { seed: SEED, numRuns: 300 });
});
