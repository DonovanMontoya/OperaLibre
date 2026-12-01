import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { register } from "node:module";
import { compareShelfLabels } from "../src/shelfLabels.ts";

// shelfGroups imports its neighbour without an extension, as the bundler allows.
register(`data:text/javascript,${encodeURIComponent(`
  export async function resolve(specifier, context, nextResolve) {
    if (specifier.startsWith(".") && !specifier.endsWith(".ts")) {
      try { return await nextResolve(specifier + ".ts", context); } catch {}
    }
    return nextResolve(specifier, context);
  }
`)}`, import.meta.url);
const {
  isShelfGroupCollapsed,
  readCollapsedShelfGroups,
  toggleCollapsedShelfGroup,
  writeCollapsedShelfGroups
} = await import("../src/shelfGroups.ts");

const word = fc.stringMatching(/^[A-Za-z]{1,8}$/);
const label = fc.tuple(fc.array(word, { minLength: 1, maxLength: 3 }), fc.option(fc.integer({ min: 1, max: 40 }), { nil: null }));

// Another spelling of the same heading: the shelf files both under one run.
const respelling = fc.record({
  upper: fc.array(fc.boolean(), { minLength: 1, maxLength: 5 }),
  zeros: fc.integer({ min: 0, max: 2 }),
  before: fc.constantFrom("", " ", "\t"),
  after: fc.constantFrom("", " ", "  ")
});

type Respelling = typeof respelling extends fc.Arbitrary<infer T> ? T : never;

function spell([words, volume]: [string[], number | null], how: Respelling) {
  const text = [...words.join(" ")]
    .map((c, index) => (how.upper[index % how.upper.length] ? c.toUpperCase() : c.toLowerCase())).join("");
  return `${how.before}${text}${volume === null ? "" : ` ${"0".repeat(how.zeros)}${volume}`}${how.after}`;
}

const sortMode = fc.constantFrom("series", "tag", "genre");

// d244b2c7
test("a folded shelf heading stays folded under every spelling the shelf treats as the same heading", () => {
  check(fc.property(label, respelling, respelling, sortMode, sortMode, (label, first, second, mode, otherMode) => {
    const folded = spell(label, first);
    const shown = spell(label, second);
    fc.pre(compareShelfLabels(folded, shown) === 0);
    const groups = toggleCollapsedShelfGroup({}, mode, folded);
    assert.ok(isShelfGroupCollapsed(groups, mode, shown));
    // Folding under one sort leaves the same name alone under another.
    if (otherMode !== mode) assert.equal(isShelfGroupCollapsed(groups, otherMode, shown), false);
    // Unfolding through the other spelling leaves nothing behind.
    assert.deepEqual(toggleCollapsedShelfGroup(groups, mode, shown), {});
  }));
});

// d244b2c7
test("folded headings survive storage that is blocked, full or holds something else", () => {
  check(fc.property(
    fc.oneof(fc.jsonValue().map((value) => JSON.stringify(value)), fc.string(), fc.constant(null)),
    fc.dictionary(sortMode, fc.array(word, { minLength: 1, maxLength: 3 }), { noNullPrototype: true }),
    (stored, groups) => {
      const read = readCollapsedShelfGroups({ getItem: () => stored });
      for (const keys of Object.values(read)) {
        assert.ok(Array.isArray(keys) && keys.length > 0 && keys.every((key) => typeof key === "string" && key.length > 0));
      }
      const blocked = () => { throw new Error("storage is unavailable"); };
      assert.deepEqual(readCollapsedShelfGroups({ getItem: blocked }), {});
      writeCollapsedShelfGroups(groups, { setItem: blocked });
      // What was written reads back as it was.
      let saved: string | null = null;
      writeCollapsedShelfGroups(groups, { setItem: (_key: string, value: string) => { saved = value; } });
      assert.deepEqual(readCollapsedShelfGroups({ getItem: () => saved }), groups);
    }
  ));
});
