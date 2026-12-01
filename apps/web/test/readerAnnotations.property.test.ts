import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { pruneUntrackedHighlights, removeHighlight, type AnnotationStore, type MarkedView } from "../src/readerAnnotations.ts";

const cfi = fc.integer({ min: 1, max: 6 }).map((step) => `epubcfi(/6/4!/4/${step * 2},/1:0,/1:20)`);
const hash = (range: string, type: string) => encodeURI(range + type);

// epub.js's own store as far as highlights are concerned: `remove` forgets a
// section's entry only while that section's page is on screen.
function store(onScreen: Set<string>) {
  const bySection: Record<string, string[]> = {};
  const annotations: AnnotationStore = {
    remove(range, type) {
      for (const section of onScreen) {
        const at = bySection[section]?.indexOf(hash(range, type)) ?? -1;
        if (at >= 0) bySection[section].splice(at, 1);
      }
    },
    _annotationsBySectionIndex: bySection
  };
  return { annotations, bySection };
}

type Step = { kind: "add" | "remove"; range: string; section: string } | { kind: "relayout" | "render"; section: string };
const section = fc.constantFrom("3", "4", "5");
const step: fc.Arbitrary<Step> = fc.oneof(
  fc.record({ kind: fc.constantFrom("add" as const, "remove" as const), range: cfi, section }),
  fc.record({ kind: fc.constantFrom("relayout" as const, "render" as const), section })
);

// 8013e98d, 32b4a8b4
test("a removed highlight is listed nowhere, however relayouts interleave with it", () => {
  check(fc.property(fc.array(step, { maxLength: 30 }), (steps) => {
    const onScreen = new Set<string>();
    const { annotations, bySection } = store(onScreen);
    const kept = new Map<string, Set<string>>();
    for (const action of steps) {
      if (action.kind === "relayout") onScreen.clear();
      else if (action.kind === "render") onScreen.add(action.section);
      else if (action.kind === "add") {
        // The reader removes a sentence before drawing it again.
        removeHighlight(annotations, action.range);
        kept.forEach((ranges) => ranges.delete(action.range));
        (bySection[action.section] ??= []).push(hash(action.range, "highlight"));
        if (!kept.has(action.section)) kept.set(action.section, new Set());
        kept.get(action.section)!.add(action.range);
      } else {
        removeHighlight(annotations, action.range);
        kept.forEach((ranges) => ranges.delete(action.range));
      }
      for (const [name, entries] of Object.entries(bySection)) {
        const expected = [...(kept.get(name) ?? [])].map((range) => hash(range, "highlight")).sort();
        assert.deepEqual([...entries].sort(), expected);
      }
    }
  }));
});

// 8013e98d
test("removing a highlight leaves other annotations where they were", () => {
  const entries = fc.array(fc.tuple(cfi, fc.constantFrom("highlight", "underline")), { maxLength: 8 });
  check(fc.property(fc.dictionary(section, entries), cfi, (sections, removed) => {
    const bySection = Object.fromEntries(Object.entries(sections)
      .map(([name, list]) => [name, list.map(([range, type]) => hash(range, type))]));
    const expected = Object.fromEntries(Object.entries(bySection)
      .map(([name, list]) => [name, list.filter((entry) => entry !== hash(removed, "highlight"))]));
    removeHighlight({ remove() {}, _annotationsBySectionIndex: bySection }, removed);
    assert.deepEqual(bySection, expected);
  }));
});

const markClass = fc.constantFrom("readalong-active", "readalong-word", "search-hit", undefined);

// 32b4a8b4
test("pruning erases every mark of the class its page no longer tracks, and nothing else", () => {
  const view = fc.array(fc.tuple(markClass, fc.boolean()), { maxLength: 10 });
  check(fc.property(fc.array(fc.option(view, { nil: undefined }), { maxLength: 4 }), (pages) => {
    const drawn = pages.map((marks) => marks?.map(([className, tracked]) => ({ mark: { className }, tracked })));
    const views: MarkedView[] = drawn.map((marks) => marks ? {
      pane: {
        marks: marks.map((entry) => entry.mark),
        removeMark(mark) { this.marks.splice(this.marks.indexOf(mark), 1); }
      },
      highlights: Object.fromEntries(marks.filter((entry) => entry.tracked).map((entry, index) => [`cfi${index}`, { mark: entry.mark }]))
    } : {});
    pruneUntrackedHighlights(views, "readalong-active");
    drawn.forEach((marks, index) => {
      if (!marks) return;
      const expected = marks.filter((entry) => entry.tracked || entry.mark.className !== "readalong-active").map((entry) => entry.mark);
      assert.deepEqual(views[index].pane!.marks, expected);
    });
  }));
});
