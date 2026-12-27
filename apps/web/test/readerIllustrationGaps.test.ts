import assert from "node:assert/strict";
import { it } from "node:test";
import type { EpubContents as Contents } from "../src/epub/index.ts";
import { epubBook } from "./epubFake.ts";
import type { Chapter } from "../src/types.ts";
import { findIllustrationGaps, illustrationGapAt, imageCfiOnPage, watchIllustrationGaps, type IllustrationGap } from "../src/readerIllustrationGaps.ts";

it("acknowledges a visible image even when the page's text bounds stop before its CFI", () => {
  const cfi = "epubcfi(/6/20!/4/10/2)";
  const viewport = { left: 0, right: 320, top: 50, bottom: 550 };
  let rectangle = { left: 976, right: 1264, top: 0, bottom: 420, width: 288, height: 420 };
  let frame = { left: -960, top: 50 };
  const image = { nodeType: 1, localName: "img", getBoundingClientRect: () => rectangle };
  const contents = {
    cfiBase: "/6/20", range: () => ({ startContainer: image }),
    document: { defaultView: { frameElement: { getBoundingClientRect: () => frame } } }
  } as unknown as Contents;
  assert.equal(imageCfiOnPage([contents], cfi, viewport), true);
  assert.equal(imageCfiOnPage([contents], "epubcfi(/6/22!/4/10/2)", viewport), false);
  // The prior page remains off-screen after the text reflows.
  frame = { left: -640, top: 50 };
  assert.equal(imageCfiOnPage([contents], cfi, viewport), false);
  frame = { left: -960, top: 600 };
  assert.equal(imageCfiOnPage([contents], cfi, viewport), false);
  rectangle = { left: 0, right: 0, top: 0, bottom: 0, width: 0, height: 0 };
  assert.equal(imageCfiOnPage([contents], cfi, viewport), false);
  assert.equal(imageCfiOnPage([], cfi, viewport), false);
});

function chapter(startSeconds: number): Chapter {
  return { id: String(startSeconds), title: "Chapter", trackId: "audio", trackIndex: 0, startSeconds, endSeconds: null, source: "embedded" };
}

it("keeps consecutive illustration chapters on their established spine pages", async () => {
  const sections = ["before.xhtml", "first.xhtml", "second.xhtml", "after.xhtml"].map((href, index) => {
    const image = { nodeType: 1, localName: "svg", childNodes: [], getAttribute: () => "" };
    const body = { nodeType: 1, localName: "body", textContent: index === 0 || index === 3 ? "Prose." : "",
      childNodes: index === 0 || index === 3 ? [{ nodeType: 3, textContent: "Prose." }] : [image],
      querySelector: () => index === 1 || index === 2 ? image : null,
      querySelectorAll: () => index === 1 || index === 2 ? [image] : [] };
    return { href, index, document: { body }, load: async () => undefined, cfiFromElement: () => `${href}-cfi` };
  });
  const book = epubBook({ spine: { get: (key: number | string) => typeof key === "number" ? sections[key] : sections.find(s => s.href === key) }, load: async () => undefined });
  const fragments = [
    { startSeconds: 0, endSeconds: 30, href: "before.xhtml", text: "Prose." },
    { startSeconds: 60, endSeconds: 80, href: "after.xhtml", text: "Prose." }
  ];
  const gaps = await findIllustrationGaps(book, fragments, [chapter(0),
    { ...chapter(30), title: "Illustration: First drawing" },
    { ...chapter(45), title: "Illustration: Second drawing" }, chapter(60)]);
  assert.equal(illustrationGapAt(gaps, 30)?.href, "first.xhtml");
  assert.equal(illustrationGapAt(gaps, 44.9)?.href, "first.xhtml");
  assert.equal(illustrationGapAt(gaps, 45)?.href, "second.xhtml");
  assert.equal(illustrationGapAt(gaps, 59.9)?.href, "second.xhtml");
});

function headingBody() {
  return {
    nodeType: 1, localName: "body",
    childNodes: [{ nodeType: 1, localName: "section", childNodes: [
      { nodeType: 1, localName: "header", childNodes: [{ nodeType: 1, localName: "img", childNodes: [] }] },
      { nodeType: 3, textContent: "Chapter prose inside the same outer container as its heading image." }
    ] }],
    children: [{ matches: () => false, querySelector: () => ({}), textContent: "" }],
    textContent: "",
    querySelector: () => ({})
  };
}

it("uses consecutive description markers to revisit inline figures in order", async () => {
  const heading = { nodeType: 1, localName: "img", childNodes: [], getAttribute: () => "Chapter One" };
  const pictures = ["River", "Mountain"].map(name => ({ nodeType: 1, localName: "img", childNodes: [], getAttribute: () => name }));
  const body = { nodeType: 1, localName: "body", childNodes: [heading,
    { nodeType: 3, textContent: "First sentence. " }, pictures[0],
    { nodeType: 3, textContent: "Middle sentence. " }, pictures[1], { nodeType: 3, textContent: "Last sentence." }],
    querySelectorAll: () => [heading, ...pictures] };
  const section = { href: "one.xhtml", index: 0, document: { body }, load: async () => undefined,
    cfiFromElement: (element: unknown) => `picture-${pictures.indexOf(element as typeof pictures[number])}` };
  const book = epubBook({ spine: { get: () => section }, load: async () => undefined });
  const fragments = [{ startSeconds: 2, endSeconds: 8, href: section.href, text: "First sentence." },
    { startSeconds: 20, endSeconds: 29, href: section.href, text: "Last sentence." }];
  const chapters = [chapter(0), { ...chapter(30), title: "Illustration Description 01" },
    { ...chapter(50), title: "Illustration Description 02" }, chapter(70)];
  const gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.equal(illustrationGapAt(gaps, 35)?.cfi, "picture-0");
  assert.equal(illustrationGapAt(gaps, 55)?.cfi, "picture-1");
  const named = await findIllustrationGaps(book, fragments,
    [chapter(0), { ...chapter(30), title: "Image Description: Mountain" }, chapter(50)]);
  assert.equal(illustrationGapAt(named, 35)?.cfi, "picture-1");
  const uncertain = await findIllustrationGaps(book, fragments,
    [chapter(0), { ...chapter(30), title: "Illustration Description 01" }, chapter(50)]);
  assert.equal(illustrationGapAt(uncertain, 35)?.cfi, undefined);
});

it("targets the named heading image after a decorative flourish", async () => {
  const ornament = { getAttribute: () => "flourish" };
  const heading = { getAttribute: () => "Chapter Seven" };
  const body = { ...headingBody(), querySelectorAll: () => [ornament, heading] };
  const section = { href: "chapter.xhtml", index: 0, document: { body }, load: async () => undefined,
    cfiFromElement: (element: unknown) => element === heading ? "heading-cfi" : "ornament-cfi" };
  const book = epubBook({ spine: { get: () => section }, load: async () => undefined });
  const gaps = await findIllustrationGaps(book, [{ startSeconds: 13, endSeconds: 18, href: section.href, text: "The first sentence." }], [{ ...chapter(0), title: "Dedication" }, { ...chapter(8), title: "Chapter 7 - A New Beginning" }]);
  assert.equal(illustrationGapAt(gaps, 9)?.cfi, "heading-cfi");
  assert.equal(illustrationGapAt(gaps, 9)?.startSeconds, 8);
});

it("follows a chapter's trailing illustration before an unspoken part divider", async () => {
  const picture = { nodeType: 1, localName: "img", childNodes: [] };
  const sections = [
    { href: "before.xhtml", index: 0, load: async () => undefined,
      document: { body: { nodeType: 1, localName: "body", childNodes: [
        { nodeType: 1, localName: "img", childNodes: [] },
        { nodeType: 3, textContent: "The final sentence." }, picture
      ] } },
      cfiFromElement: (element: unknown) => element === picture ? "epubcfi(/6/2!/4/6)" : "wrong-heading"
    },
    { href: "part.xhtml", index: 1, load: async () => undefined, document: { body: headingBody() } },
    { href: "after.xhtml", index: 2, load: async () => undefined, document: { body: headingBody() } }
  ];
  const book = epubBook({
    spine: { get: (key: string | number) => sections.find((section) => section.href === key || section.index === key) },
    load: async () => undefined
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 9, href: "before.xhtml", text: "The final sentence." },
    { startSeconds: 75, endSeconds: 80, href: "after.xhtml", text: "Chapter prose." }
  ];
  const chapters = [{ ...chapter(10), title: "Part One: Illustration: A Study" }, chapter(70)];
  const gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.equal(illustrationGapAt(gaps, 30)?.href, "before.xhtml");
  assert.equal(illustrationGapAt(gaps, 30)?.cfi, "epubcfi(/6/2!/4/6)");
  assert.equal(illustrationGapAt(gaps, 71)?.href, "after.xhtml");
  assert.equal(illustrationGapAt(gaps, 71)?.heading, true);
});

it("shows an image-only spine page during an unmapped narrated interval", async () => {
  const picture = {
    href: "illustration.xhtml",
    index: 1,
    document: { body: { textContent: "", querySelector: () => ({}) } },
    load: async () => undefined
  };
  const sections = [
    { href: "before.xhtml", index: 0 },
    picture,
    { href: "after.xhtml", index: 2, prev: () => picture }
  ];
  const book = epubBook({
    spine: {
      get: (key: string | number) => sections.find((section) => section.href === key || section.index === key)
    },
    load: async () => undefined
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 4, href: "before.xhtml", text: "Before." },
    { startSeconds: 74, endSeconds: 79, href: "after.xhtml", text: "After." }
  ];

  const gaps = await findIllustrationGaps(book, fragments);
  assert.deepEqual(gaps, [{ startSeconds: 9, endSeconds: 74, href: "illustration.xhtml" }]);
  assert.equal(illustrationGapAt(gaps, 8), null);
  assert.equal(illustrationGapAt(gaps, 10)?.href, "illustration.xhtml");
  assert.equal(illustrationGapAt(gaps, 74), null);
});

it("holds a closing illustration through the rest of its audio chapter", async () => {
  const picture = { nodeType: 1, localName: "img", childNodes: [] };
  const body = { nodeType: 1, localName: "body", childNodes: [
    { nodeType: 3, textContent: "The final sentence." }, picture
  ] as unknown[] };
  const section = { href: "chapter.xhtml", index: 0, document: { body }, load: async () => undefined,
    cfiFromElement: () => "closing-picture-cfi" };
  const book = epubBook({ spine: { get: () => section }, load: async () => undefined });
  const fragments = [{ startSeconds: 1, endSeconds: 10, href: section.href, text: "The final sentence." }];
  const chapters = [{ ...chapter(0), endSeconds: 45 }];
  let gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.equal(illustrationGapAt(gaps, 20)?.cfi, "closing-picture-cfi");
  assert.equal(illustrationGapAt(gaps, 44)?.cfi, "closing-picture-cfi");
  assert.equal(illustrationGapAt(gaps, 45), null);
  // A split audio chapter must not jump to the picture while prose remains.
  body.childNodes.push({ nodeType: 3, textContent: "More prose is still ahead." });
  gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.equal(illustrationGapAt(gaps, 20), null);
  // With two pictures there is no evidence for when to turn between them.
  body.childNodes.pop(); body.childNodes.push(picture);
  gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.equal(illustrationGapAt(gaps, 20), null);
});

it("finds a closing description's unique picture earlier in the completed chapter", async () => {
  const text = (textContent: string) => ({ nodeType: 3, textContent });
  const picture = { nodeType: 1, localName: "img", childNodes: [] };
  const body = { nodeType: 1, localName: "body", childNodes: [
    { ...picture }, text("First sentence. "), picture, text("Last sentence.")
  ] as unknown[] };
  const section = { href: "chapter.xhtml", index: 0, document: { body }, load: async () => undefined,
    cfiFromElement: (element: unknown) => element === picture ? "picture-cfi" : "heading-cfi" };
  const book = epubBook({ spine: { get: () => section }, load: async () => undefined });
  const fragments = [
    { startSeconds: 2, endSeconds: 6, href: section.href, text: "First sentence." },
    { startSeconds: 10, endSeconds: 15, href: section.href, text: "Last sentence." }
  ];
  const chapters = [{ ...chapter(0), title: "Chapter 7", endSeconds: 45 }];
  const at = async () => illustrationGapAt(await findIllustrationGaps(book, fragments, chapters), 20);
  assert.equal((await at())?.cfi, "picture-cfi");
  // Short closing silence is not sufficient evidence of an earlier picture.
  chapters[0].endSeconds = 25;
  assert.equal(await at(), null);
  chapters[0].endSeconds = 45;
  body.childNodes.push(text(" More unmapped prose."));
  assert.equal(await at(), null);
  body.childNodes.pop();
  body.childNodes.splice(3, 0, { ...picture });
  assert.equal(await at(), null);
});

it("keeps a split chapter's earlier picture during its closing description without reopening the heading", async () => {
  const text = (textContent: string) => ({ nodeType: 3, textContent });
  const heading = { nodeType: 1, localName: "img", childNodes: [] };
  const picture = { nodeType: 1, localName: "img", childNodes: [] };
  const body = { nodeType: 1, localName: "body", childNodes: [heading, text("First sentence. "), picture, text("Last sentence. Later prose.")] as unknown[] };
  const section = { href: "chapter.xhtml", index: 0, document: { body }, load: async () => undefined,
    cfiFromElement: (element: unknown) => element === picture ? "picture-cfi" : "heading-cfi" };
  const book = epubBook({ spine: { get: () => section }, load: async () => undefined });
  const fragments = [
    { startSeconds: 2, endSeconds: 6, href: section.href, text: "First sentence." },
    { startSeconds: 10, endSeconds: 15, href: section.href, text: "Last sentence." },
    { startSeconds: 40.2, endSeconds: 45, href: section.href, text: "Later prose." }
  ];
  const chapters = [{ ...chapter(0), title: "Chapter 7A" }, { ...chapter(40), title: "Chapter 7B", endSeconds: 50 }];
  let gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.equal(illustrationGapAt(gaps, 25)?.cfi, "picture-cfi");
  assert.equal(illustrationGapAt(gaps, 40.1)?.cfi, "picture-cfi");
  assert.ok(!gaps.some(gap => gap.heading && gap.startSeconds === 40));
  // Two figures inside part A cannot be assigned without stronger evidence.
  body.childNodes.splice(3, 0, { ...picture });
  gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.equal(illustrationGapAt(gaps, 25), null);
});

it("turns between a named part image and illustration within the same document", async () => {
  const part = { getAttribute: (name: string) => name === "alt" ? "Day Five: The travellers" : null };
  const map = { getAttribute: (name: string) => name === "alt" ? "A mountain map. Description: A winding path." : null };
  const sections = [
    { href: "before.xhtml", index: 0 },
    { href: "pictures.xhtml", index: 1, load: async () => undefined,
      document: { body: { textContent: "", querySelector: () => part, querySelectorAll: () => [part, map] } },
      cfiFromElement: (element: unknown) => element === part ? "part-cfi" : "map-cfi"
    },
    { href: "after.xhtml", index: 2 }
  ];
  const book = epubBook({
    spine: { get: (key: string | number) => sections.find((section) => section.href === key || section.index === key) },
    load: async () => undefined,
    loaded: { navigation: Promise.resolve({ toc: [{ href: "pictures.xhtml", label: "Day Five" }] }) }
  });
  const gaps = await findIllustrationGaps(book, [
    { startSeconds: 0, endSeconds: 4, href: "before.xhtml", text: "Before." },
    { startSeconds: 100, endSeconds: 110, href: "after.xhtml", text: "After." }
  ], [
    { ...chapter(10), title: "Day Five" },
    { ...chapter(25), title: "Day Five: Illustration: A mountain map" }, chapter(100)
  ]);
  assert.equal(illustrationGapAt(gaps, 12)?.cfi, "part-cfi");
  assert.equal(illustrationGapAt(gaps, 26)?.cfi, "map-cfi");
  assert.equal(illustrationGapAt(gaps, 99)?.cfi, "map-cfi");
});

it("turns through two narrated picture pages at audiobook chapter markers", async () => {
  const image = (href: string, index: number) => ({
    href, index,
    document: { body: { textContent: "", querySelector: () => ({}) } },
    load: async () => undefined
  });
  const sections = [
    { href: "before.html", index: 0 },
    image("part-title.html", 1),
    image("annotated-map.html", 2),
    { href: "after.html", index: 3 }
  ];
  const book = epubBook({
    spine: { get: (key: string | number) => sections.find((section) => section.href === key || section.index === key) },
    load: async () => undefined
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 4, href: "before.html", text: "Before." },
    { startSeconds: 184, endSeconds: 190, href: "after.html", text: "After." }
  ];
  const gaps = await findIllustrationGaps(book, fragments, [chapter(7), chapter(18), chapter(176)]);
  assert.deepEqual(gaps, [
    { startSeconds: 7, endSeconds: 18, href: "part-title.html" },
    { startSeconds: 18, endSeconds: 184, href: "annotated-map.html" }
  ]);
  assert.equal(illustrationGapAt(gaps, 17)?.href, "part-title.html");
  assert.equal(illustrationGapAt(gaps, 18)?.href, "annotated-map.html");
});

it("follows two named image chapters when forced text timing hides their gaps", async () => {
  const image = (href: string, index: number) => ({
    href, index,
    document: { body: { textContent: "", querySelector: () => ({}) } },
    load: async () => undefined
  });
  const sections = [
    { href: "interlude.html", index: 0 },
    image("part-four.html", 1),
    image("glyphs.html", 2),
    { href: "next-chapter.html", index: 3 }
  ];
  const book = epubBook({
    spine: { get: (key: string | number) => sections.find((section) => section.href === key || section.index === key) },
    load: async () => undefined,
    loaded: { navigation: Promise.resolve({ toc: [
      { href: "part-four.html", label: "Part Four: A Knowledge" },
      { href: "glyphs.html", label: "Alethi Glyphs Page 2" }
    ] }) }
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 9, href: "interlude.html", text: "The Sword." },
    { startSeconds: 15, endSeconds: 25, href: "next-chapter.html", text: "Forced alignment too early." },
    { startSeconds: 70, endSeconds: 80, href: "next-chapter.html", text: "Still in the glyphs audio." }
  ];
  const chapters = [
    { ...chapter(10), title: "Part Four: A Knowledge" },
    { ...chapter(24), title: "Part Four: A Knowledge: Alethi Glyphs Page 2" },
    { ...chapter(224), title: "Chapter 73" }
  ];

  const gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.deepEqual(gaps, [
    { startSeconds: 10, endSeconds: 24, href: "part-four.html" },
    { startSeconds: 24, endSeconds: 224, href: "glyphs.html" }
  ]);
  assert.equal(illustrationGapAt(gaps, 12)?.href, "part-four.html");
  assert.equal(illustrationGapAt(gaps, 30)?.href, "glyphs.html");
});

it("finds a narrated image between mapped snippets inside one EPUB section", async () => {
  const text = (value: string) => ({ nodeType: 3, textContent: value });
  const picture = { nodeType: 1, localName: "img", childNodes: [] };
  const body = {
    nodeType: 1, localName: "body",
    childNodes: [text("THE TEN ESSENCES AND THEIR HISTORICAL ASSOCIATIONS"), picture, text("The preceding list is imperfect.")]
  };
  const section = {
    href: "ars.html", index: 0,
    document: { body },
    load: async () => undefined,
    cfiFromElement: (element: unknown) => element === picture ? "epubcfi(/6/2!/4/2)" : ""
  };
  const book = epubBook({
    spine: { get: (key: string | number) => key === 0 || key === "ars.html" ? section : undefined },
    load: async () => undefined
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 4, href: "ars.html", text: "THE TEN ESSENCES AND THEIR HISTORICAL ASSOCIATIONS" },
    { startSeconds: 204, endSeconds: 210, href: "ars.html", text: "The preceding list is imperfect." }
  ];
  assert.deepEqual(await findIllustrationGaps(book, fragments), [{
    startSeconds: 4, endSeconds: 204, href: "ars.html", cfi: "epubcfi(/6/2!/4/2)"
  }]);
  // A short diagram description still needs its picture, with no arbitrary
  // delay after the preceding prose ends.
  fragments[1].startSeconds = 16;
  fragments[1].endSeconds = 20;
  assert.deepEqual(await findIllustrationGaps(book, fragments), [{
    startSeconds: 4, endSeconds: 16, href: "ars.html", cfi: "epubcfi(/6/2!/4/2)"
  }]);
  body.childNodes = body.childNodes.filter((node) => node !== picture);
  assert.deepEqual(await findIllustrationGaps(book, fragments), []);
});

it("shows an image chapter heading at the audio marker despite an overlapping old fragment", async () => {
  const sections = [
    { href: "old.html", index: 0 },
    { href: "new.html", index: 1, document: { body: headingBody() }, load: async () => undefined }
  ];
  const book = epubBook({
    spine: { get: (key: string | number) => sections.find((section) => section.href === key || section.index === key) },
    load: async () => undefined
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 12, href: "old.html", text: "Old sentence." },
    { startSeconds: 16, endSeconds: 20, href: "new.html", text: "First body sentence." }
  ];
  assert.deepEqual(await findIllustrationGaps(book, fragments, [chapter(10)]), [
    { startSeconds: 10, endSeconds: 16, href: "new.html", heading: true }
  ]);
});

it("turns from a narrated picture to its image chapter heading before the first mapped sentence", async () => {
  const picture = {
    href: "picture.html", index: 1,
    document: { body: { textContent: "", querySelector: () => ({}) } },
    load: async () => undefined
  };
  const sections = [
    { href: "old.html", index: 0 },
    picture,
    { href: "new.html", index: 2, document: { body: headingBody() }, load: async () => undefined }
  ];
  const book = epubBook({
    spine: { get: (key: string | number) => sections.find((section) => section.href === key || section.index === key) },
    load: async () => undefined
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 4, href: "old.html", text: "Old sentence." },
    { startSeconds: 74, endSeconds: 80, href: "new.html", text: "First body sentence." }
  ];
  assert.deepEqual(await findIllustrationGaps(book, fragments, [chapter(7), chapter(69)]), [
    { startSeconds: 7, endSeconds: 69, href: "picture.html" },
    { startSeconds: 69, endSeconds: 74, href: "new.html", heading: true }
  ]);
  assert.deepEqual(await findIllustrationGaps(book, fragments, [chapter(7)]), [
    { startSeconds: 7, endSeconds: 69, href: "picture.html" },
    { startSeconds: 69, endSeconds: 74, href: "new.html", heading: true }
  ]);
});

it("shows a brief image-only part page through the next chapter marker", async () => {
  const sections = [
    { href: "interlude.html", index: 0 },
    {
      href: "part04.html", index: 1,
      document: { body: { textContent: "", querySelector: () => ({}) } },
      load: async () => undefined
    },
    { href: "chapter88.html", index: 2, document: { body: headingBody() }, load: async () => undefined }
  ];
  const book = epubBook({
    spine: { get: (key: string | number) => sections.find((section) => section.href === key || section.index === key) },
    load: async () => undefined
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 4, href: "interlude.html", text: "This was her reward." },
    { startSeconds: 7.85, endSeconds: 10, href: "chapter88.html", text: "EIGHT YEARS AGO" }
  ];
  const gaps = await findIllustrationGaps(book, fragments, [chapter(7.31)]);
  assert.deepEqual(gaps, [
    { startSeconds: 4, endSeconds: 7.85, href: "part04.html", divider: true }
  ]);
  assert.equal(illustrationGapAt(gaps, 7.31)?.href, "part04.html");
  assert.equal(illustrationGapAt(gaps, 7.849)?.href, "part04.html");
  assert.equal(illustrationGapAt(gaps, 7.85), null);
});

it("uses a picture audio chapter when the map wrongly continues highlighting text", async () => {
  const picture = {
    href: "sketchbook.html", index: 1,
    document: { body: { textContent: "", querySelector: () => ({}) } },
    load: async () => undefined
  };
  const sections = [
    { href: "old.html", index: 0 },
    picture,
    { href: "new.html", index: 2, document: { body: headingBody() }, load: async () => undefined }
  ];
  const book = epubBook({
    spine: { get: (key: string | number) => sections.find((section) => section.href === key || section.index === key) },
    load: async () => undefined
  });
  const fragments = [
    { startSeconds: 0, endSeconds: 5, href: "old.html", text: "Before." },
    { startSeconds: 8, endSeconds: 20, href: "new.html", text: "A sentence wrongly timed over the picture." },
    { startSeconds: 25, endSeconds: 70, href: "new.html", text: "Another sentence wrongly timed over the picture." },
    { startSeconds: 71, endSeconds: 80, href: "new.html", text: "After." }
  ];
  const chapters = [
    { ...chapter(10), title: "Shallan's Sketchbook: Honorspren" },
    { ...chapter(60), title: "Chapter 36" }
  ];
  const gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.deepEqual(gaps, [
    { startSeconds: 10, endSeconds: 60, href: "sketchbook.html" },
    { startSeconds: 60, endSeconds: 71, href: "new.html", heading: true }
  ]);
  assert.equal(illustrationGapAt(gaps, 30)?.href, "sketchbook.html");
  assert.equal(illustrationGapAt(gaps, 65)?.href, "new.html");
});

it("ends a separate chapter title picture when its prose starts in the next spine section", async () => {
  const sections = ["title.xhtml", "body.xhtml", "next.xhtml"].map((href, index) => ({
    href, index, load: async () => undefined,
    document: { body: { textContent: index ? "Chapter prose." : "", querySelector: () => index ? null : ({}) } }
  }));
  for (const includeNextEntry of [false, true]) {
    const book = epubBook({
      spine: { get: (key: string | number) => sections.find(section => section.href === key || section.index === key) },
      load: async () => undefined,
      loaded: { navigation: Promise.resolve({ toc: [
        { href: "title.xhtml", label: "Chapter One" },
        ...(includeNextEntry ? [{ href: "next.xhtml", label: "Chapter Two" }] : [])
      ] }) }
    });
    const fragments = [
      { startSeconds: 5, endSeconds: 20, href: "body.xhtml", text: "Opening prose." },
      { startSeconds: 25, endSeconds: 50, href: "body.xhtml", text: "More prose." }
    ];
    const gaps = await findIllustrationGaps(book, fragments,
      [{ ...chapter(0), title: "Chapter One" }, { ...chapter(60), title: "Chapter Two" }]);
    assert.equal(illustrationGapAt(gaps, 1)?.href, "title.xhtml");
    assert.equal(illustrationGapAt(gaps, 5), null);
    assert.equal(illustrationGapAt(gaps, 30), null);
  }
});

/** A streamed book: a figure page between every two prose chapters, and every read counted. */
function streamedBook(chapterCount: number, options: { fail?: (href: string, attempt: number) => boolean; padding?: number } = {}) {
  const reads = new Map<string, number>();
  let active = 0, peak = 0, parses = 0;
  const sections = Array.from({ length: chapterCount * 2 }, (_, index) => ({
    href: index % 2 ? `figure${index}.xhtml` : `chapter${index}.xhtml`, index, cfiFromElement: () => `cfi-${index}`
  }));
  const book = epubBook({
    spine: { get: (key) => typeof key === "number" ? sections[key] : sections.find((section) => section.href === key) },
    load: async () => { throw new Error("chapters are read through readSectionHtml"); },
    readSectionHtml: async ({ href }) => {
      const attempt = (reads.get(href) ?? 0) + 1;
      reads.set(href, attempt);
      active += 1;
      peak = Math.max(peak, active);
      await new Promise((resolve) => setImmediate(resolve));
      active -= 1;
      if (options.fail?.(href, attempt)) throw new Error("EPUB entry request failed with 503");
      return (href.startsWith("figure") ? "<body><img/></body>" : "<body>Prose.</body>") + " ".repeat(options.padding ?? 0);
    },
    parseSectionHtml: () => {
      parses += 1;
      const image = { nodeType: 1, localName: "img", childNodes: [], getAttribute: () => "" };
      return { body: { nodeType: 1, localName: "body", textContent: "", childNodes: [image],
        querySelector: () => image, querySelectorAll: () => [image] } };
    }
  });
  const fragments = Array.from({ length: chapterCount }, (_, index) => ({
    startSeconds: index * 100 + 1, endSeconds: index * 100 + 70, href: `chapter${index * 2}.xhtml`, text: "Prose."
  }));
  const chapters = fragments.map((_, index) => ({ ...chapter(index * 100), title: `Chapter ${index + 1}`, endSeconds: index * 100 + 100 }));
  return { book, fragments, chapters, reads, counts: () => ({ peak, parses, most: Math.max(...reads.values()) }) };
}

it("reads each chapter of a streamed book once, one at a time, and not again after a refresh", async () => {
  const { book, fragments, chapters, reads, counts } = streamedBook(20);
  const gaps = await findIllustrationGaps(book, fragments, chapters);
  assert.equal(gaps.filter((gap) => gap.href.startsWith("figure")).length, 19);
  // The figure page after the last chapter follows no pause, so it stays unread.
  assert.equal(reads.size, 39);
  assert.deepEqual([counts().most, counts().peak], [1, 1]);
  // A library refresh hands over equal chapters in new objects.
  assert.deepEqual(await findIllustrationGaps(book, fragments.map((f) => ({ ...f })), chapters.map((c) => ({ ...c }))), gaps);
  assert.equal(counts().most, 1);
});

it("tries a chapter again after its read fails instead of remembering it as empty", async () => {
  const whole = streamedBook(6);
  const expected = await findIllustrationGaps(whole.book, whole.fragments, whole.chapters);
  const blip = streamedBook(6, { fail: (href, attempt) => href === "figure5.xhtml" && attempt === 1 });
  assert.notDeepEqual(await findIllustrationGaps(blip.book, blip.fragments, blip.chapters), expected);
  assert.deepEqual(await findIllustrationGaps(blip.book, blip.fragments, blip.chapters), expected);
  let offline = true;
  const outage = streamedBook(6, { fail: (href) => offline && Number(/\d+/.exec(href)) > 4 });
  assert.notDeepEqual(await findIllustrationGaps(outage.book, outage.fragments, outage.chapters), expected);
  offline = false;
  assert.deepEqual(await findIllustrationGaps(outage.book, outage.fragments, outage.chapters), expected);
  assert.equal(outage.reads.get("figure1.xhtml"), 1);
});

const settle = async () => { for (let turn = 0; turn < 50; turn += 1) await new Promise((resolve) => setImmediate(resolve)); };

it("shows what it found during an outage at once, and the rest when the connection returns", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const whole = streamedBook(6);
  const expected = await findIllustrationGaps(whole.book, whole.fragments, whole.chapters);
  let offline = true;
  const outage = streamedBook(6, { fail: () => offline });
  const total = () => [...outage.reads.values()].reduce((sum, count) => sum + count, 0);
  const reported: IllustrationGap[][] = [];
  const watch = watchIllustrationGaps(outage.book, outage.fragments, outage.chapters, new AbortController().signal, (gaps) => reported.push(gaps));
  await settle();
  assert.deepEqual(reported, [[]]);
  // Each look during the outage costs one request, not another scan.
  const before = total();
  for (const wait of [1000, 2000]) { t.mock.timers.tick(wait); await settle(); }
  assert.deepEqual([reported.length, total() - before], [1, 2]);
  offline = false;
  t.mock.timers.tick(4000);
  await watch;
  assert.deepEqual(reported, [[], expected]);
});

it("gives up on a chapter that never loads, without giving up the others", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { book, fragments, chapters, reads } = streamedBook(6, { fail: (href) => href === "figure5.xhtml" });
  const reported: IllustrationGap[][] = [];
  const watch = watchIllustrationGaps(book, fragments, chapters, new AbortController().signal, (gaps) => reported.push(gaps));
  for (const wait of [1000, 2000, 4000, 8000, 16_000, 30_000]) { await settle(); t.mock.timers.tick(wait); }
  await watch;
  assert.equal(reported.length, 1);
  assert.equal(reported[0].filter((gap) => gap.href.startsWith("figure")).length, 4);
  assert.equal([...reads].filter(([href, count]) => href !== "figure5.xhtml" && count > 1).length, 0);
});

it("stops looking when the reader closes, and cancels the reads it started", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const controller = new AbortController();
  const { book, fragments, chapters, reads } = streamedBook(6, { fail: () => true });
  const total = () => [...reads.values()].reduce((sum, count) => sum + count, 0);
  const watch = watchIllustrationGaps(book, fragments, chapters, controller.signal, () => undefined);
  await settle();
  const before = total();
  controller.abort();
  await watch;
  t.mock.timers.tick(60_000);
  await settle();
  assert.equal(total(), before);

  // A server that never answers: a new scan sends its own request instead of joining the stuck one.
  let stuck = true;
  const cancelled: boolean[] = [];
  const hung = streamedBook(6);
  const answer = hung.book.readSectionHtml.bind(hung.book);
  hung.book.readSectionHtml = (section, signal) => stuck
    ? new Promise((_, reject) => signal?.addEventListener("abort", () => { cancelled.push(true); reject(signal.reason); }))
    : answer(section, signal);
  const closing = new AbortController();
  const first = findIllustrationGaps(hung.book, hung.fragments, hung.chapters, closing.signal);
  await settle();
  stuck = false;
  closing.abort();
  await assert.rejects(first, { name: "AbortError" });
  assert.equal(cancelled.length, 1);
  assert.equal((await findIllustrationGaps(hung.book, hung.fragments, hung.chapters)).filter((gap) => gap.href.startsWith("figure")).length, 5);
});

it("stops reading when the reader closes", async () => {
  const controller = new AbortController();
  const { book, fragments, chapters, reads } = streamedBook(20);
  const scan = findIllustrationGaps(book, fragments, chapters, controller.signal);
  controller.abort();
  await assert.rejects(scan, { name: "AbortError" });
  assert.equal(reads.size, 1);
});

it("does not keep more illustrated chapters than fit, and finds the same pictures", async () => {
  const small = streamedBook(6);
  const large = streamedBook(6, { padding: 3 * 1024 * 1024 });
  assert.deepEqual(
    await findIllustrationGaps(large.book, large.fragments, large.chapters),
    await findIllustrationGaps(small.book, small.fragments, small.chapters)
  );
  // The six prose chapters need no markup and two figure pages fit. The other
  // three are read again when needed.
  await findIllustrationGaps(large.book, large.fragments, large.chapters);
  assert.equal([...large.reads.values()].filter((count) => count === 1).length, 8);
});
