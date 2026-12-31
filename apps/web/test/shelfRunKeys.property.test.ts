import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { nextRunKeys } from "../src/shelfRunKeys.ts";

type Run = { label: string | null; items: Array<{ book: { id: string } }> };

const run = (label: string | null, ...ids: string[]): Run => ({ label, items: ids.map((id) => ({ book: { id } })) });

/** A shelf in order: books beside each other under one heading share a section. */
function shelfOf(books: Array<{ id: string; label: string | null }>) {
  const runs: Run[] = [];
  for (const { id, label } of books) {
    const last = runs.at(-1);
    if (last && label !== null && last.label === label) last.items.push({ book: { id } });
    else runs.push(run(label, id));
  }
  return runs;
}

// Two headings over ten books, so most shelves repeat one.
const shelf = fc.uniqueArray(fc.record({
  id: fc.integer({ min: 0, max: 9 }).map(String),
  label: fc.constantFrom("A", "#", "A", "#", null)
}), { selector: (book) => book.id }).map(shelfOf);

test("a section whose heading and first book stay keeps its key, whatever happens to the rest", () => {
  check(fc.property(fc.array(shelf, { minLength: 2, maxLength: 5 }), (shelves) => {
    let before = new Map<Run, string>();
    for (const runs of shelves) {
      const keys = nextRunKeys(before, runs);
      assert.equal(new Set(keys.values()).size, runs.length, "every section has a key of its own");
      const again = nextRunKeys(before, runs);
      const unchanged = nextRunKeys(keys, runs);
      for (const section of runs) {
        assert.equal(again.get(section), keys.get(section), "asking twice gives the same keys");
        assert.equal(unchanged.get(section), keys.get(section), "an unchanged shelf keeps its keys");
      }
      for (const [old, key] of before) {
        const same = runs.find((next) => next.label === old.label && next.items[0].book.id === old.items[0].book.id);
        if (same) assert.equal(keys.get(same), key);
      }
      before = keys;
    }
  }));
});

test("a heading that comes up twice keeps the section its books are in", () => {
  const first = run("A", "1", "2", "3");
  const middle = run("#", "4");
  const second = run("A", "5", "6", "7");
  const before = nextRunKeys(new Map<Run, string>(), [first, middle, second]);
  const keyOf = (runs: Run[], at: number) => nextRunKeys(before, runs).get(runs[at]);
  const kept = before.get(second);

  assert.equal(keyOf([middle, second], 1), kept, "without the first section");
  assert.equal(keyOf([first, middle, run("A", "6", "7")], 2), kept, "without the second section's first book");
  assert.equal(keyOf([middle, run("A", "6", "7")], 1), kept, "without either");
  assert.equal(keyOf([middle, run("A", "new", "5", "6", "7")], 1), kept, "with a book added at its start");
  const reversed = [run("A", "7", "6", "5"), middle, run("A", "3", "2", "1")];
  assert.equal(keyOf(reversed, 0), kept, "reversed");
  assert.equal(keyOf(reversed, 2), before.get(first), "reversed");
});

/** How often a set was asked while keys were given out, whatever it took in time. */
function lookups(work: () => void) {
  const { has } = Set.prototype;
  let count = 0;
  Set.prototype.has = function (value) {
    count += 1;
    return has.call(this, value);
  };
  try {
    work();
  } finally {
    Set.prototype.has = has;
  }
  return count;
}

test("four times the repeated headings take about four times the work", () => {
  const alternating = (sections: number, name: string) =>
    Array.from({ length: sections }, (_, index) => run(index % 2 ? "#" : "A", `${name}-${index}`));
  const work = (sections: number) => {
    let keys = new Map<Run, string>();
    const opened = lookups(() => { keys = nextRunKeys(keys, alternating(sections, "old")); });
    // None of the books stay, so every section needs a number still free.
    const replaced = lookups(() => { keys = nextRunKeys(keys, alternating(sections, "new")); });
    assert.equal(new Set(keys.values()).size, sections);
    return { opened, replaced };
  };
  const few = work(200);
  const many = work(800);
  assert.ok(few.opened > 0 && few.replaced > 0);
  assert.ok(many.opened < few.opened * 8, `${few.opened} lookups became ${many.opened}`);
  assert.ok(many.replaced < few.replaced * 8, `${few.replaced} lookups became ${many.replaced}`);
});

test("numbers are used again, so they do not grow with every refresh", () => {
  let keys = new Map<Run, string>();
  const seen = new Set<string>();
  for (let refresh = 0; refresh < 50; refresh += 1) {
    keys = nextRunKeys(keys, [run("A", `${refresh}-1`), run("#", `${refresh}-2`), run("A", `${refresh}-3`)]);
    for (const key of keys.values()) seen.add(key);
  }
  assert.ok(seen.size <= 6, [...seen].join(" "));
});
