import assert from "node:assert/strict";
import test from "node:test";
import { epubBook } from "./epubFake.ts";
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
    const book = epubBook({
      spine: { get: (key: number | string) => typeof key === "number" ? sections[key] : sections.find((entry) => entry.href === key) },
      load: async () => undefined
    });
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

type FakeNode = {
  nodeType: number;
  localName?: string;
  textContent: string;
  childNodes: FakeNode[];
  querySelector: () => null;
  querySelectorAll: () => FakeNode[];
};

function fakeNode(nodeType: number, content: string | FakeNode[], localName?: string): FakeNode {
  const childNodes = typeof content === "string" ? [] : content;
  const textContent = typeof content === "string" ? content : content.map((child) => child.textContent).join("");
  return { nodeType, localName, textContent, childNodes, querySelector: () => null, querySelectorAll: () => [] };
}
const textNode = (text: string) => fakeNode(3, text);
const element = (localName: string, children: FakeNode[] = []) => fakeNode(1, children, localName);

/** Chapter text as it reads when each space is decided from the whole string so far. */
function referenceText(body: FakeNode) {
  const images: Array<{ element: FakeNode; offset: number }> = [];
  let text = "";
  const visit = (node: FakeNode) => {
    if (node.nodeType === 3) {
      for (const ch of node.textContent) {
        if (ch === "\u00ad") continue;
        if (/\s/.test(ch)) {
          if (text && !text.endsWith(" ")) text += " ";
        } else {
          text += ch.toLowerCase();
        }
      }
    } else if (node.nodeType === 1) {
      if (/^(img|svg|image)$/i.test(node.localName ?? "")) images.push({ element: node, offset: text.length });
      else node.childNodes.forEach(visit);
    }
  };
  visit(body);
  return { text, images };
}

/** The picture between two sentences, chosen from the reference text. */
function referencePicture(body: FakeNode, before: string, after: string) {
  const { text, images } = referenceText(body);
  const [beforeNeedle, afterNeedle] = [before, after].map((value) => referenceText(textNode(value)).text.trim());
  if (!beforeNeedle || !afterNeedle) return null;
  const afterAt = text.indexOf(afterNeedle);
  const beforeAt = text.lastIndexOf(beforeNeedle, afterAt);
  if (afterAt < 0 || beforeAt < 0) return null;
  return images.find(({ offset }) => offset >= beforeAt + beforeNeedle.length && offset <= afterAt)?.element ?? null;
}

/** The picture the reader turns to in a pause between two sentences of one section. */
async function pictureShown(body: FakeNode, before: string, after: string) {
  let shown: unknown = null;
  const only = {
    href: "one.xhtml", index: 0, document: { body },
    cfiFromElement: (picture: unknown) => { shown = picture; return "picture-cfi"; }
  };
  const book = epubBook({ spine: { get: (key) => key === 0 || key === only.href ? only : null }, load: async () => undefined });
  await findIllustrationGaps(book, [
    { startSeconds: 0, endSeconds: 10, href: only.href, text: before },
    { startSeconds: 14, endSeconds: 20, href: only.href, text: after }
  ]);
  return shown;
}

// Spaces that do and do not collapse, characters that vanish, change length in
// lower case or take two units, and halves of a pair split across nodes.
const awkward = fc.constantFrom(
  " ", " ", "  ", "\n\t", "\r", "\f", "\v", "\u00a0", "\u1680", "\u2003", "\u2028", "\u2029", "\u202f", "\u3000", "\ufeff",
  "\u00ad", " \u00ad ", "\u200b", "\u0085", "a", "a", "B", "b", ".", "\u0130", "\u03a3", "\u00df", "\u{1f600}", "\u{10400}", "\ud83d", "\ude00"
);
const awkwardText = fc.array(awkward, { maxLength: 6 }).map((parts) => parts.join(""));
const nodes = fc.letrec<{ node: FakeNode }>((tie) => ({
  node: fc.oneof(
    { maxDepth: 4, withCrossShrink: true },
    { weight: 5, arbitrary: awkwardText.map(textNode) },
    { weight: 2, arbitrary: fc.constantFrom("img", "svg", "image", "IMG").map((name) => element(name)) },
    { weight: 1, arbitrary: awkwardText.map((text) => fakeNode(8, text)) },
    { weight: 3, arbitrary: fc.array(tie("node"), { maxLength: 5 }).map((children) => element("span", children)) }
  )
})).node;

test("the picture shown in a pause is the one a whole-string reading of the chapter picks", async () => {
  let found = 0;
  await fc.assert(fc.asyncProperty(
    fc.array(nodes, { maxLength: 10 }).map((children) => element("body", children)),
    // Sentences are cut from the chapter around one of its pictures.
    fc.record({ picture: fc.nat(), before: fc.integer({ min: 1, max: 12 }), after: fc.integer({ min: 1, max: 12 }), skip: fc.nat({ max: 2 }) }),
    async (body, cut) => {
      const { text, images } = referenceText(body);
      const at = images.length ? images[cut.picture % images.length].offset : 0;
      const before = text.slice(Math.max(0, at - cut.before), at);
      const after = text.slice(at + cut.skip, at + cut.skip + cut.after);
      const expected = referencePicture(body, before, after);
      if (expected) found += 1;
      assert.ok(await pictureShown(body, before, after) === expected, JSON.stringify({ text, before, after }));
    }
  ), { seed: SEED, numRuns: 1500 });
  assert.ok(found > 150, `only ${found} runs had a picture to find`);
});

test("finding a picture does not reread the chapter for every word", async () => {
  const sentences = Array.from({ length: 400 }, (_, index) => `Sentence number ${index} of a long chapter. `);
  const picture = element("img");
  const body = element("body", sentences.flatMap((sentence, index) =>
    index === 200 ? [picture, element("p", [textNode(sentence)])] : [element("p", [textNode(sentence)])]));
  const endsWith = String.prototype.endsWith;
  let reread = 0;
  String.prototype.endsWith = function (this: string, ...args) {
    reread += this.length;
    return endsWith.apply(this, args);
  };
  try {
    assert.equal(await pictureShown(body, sentences[199], sentences[200]), picture);
  } finally {
    String.prototype.endsWith = endsWith;
  }
  assert.ok(reread <= body.textContent.length, `${reread} characters reread in a ${body.textContent.length} character chapter`);
});
