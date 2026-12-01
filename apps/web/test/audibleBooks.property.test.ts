import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { groupAudibleBooks } from "../src/audibleBooks.ts";
import type { LibationBook } from "../src/types.ts";

const asin = fc.constantFrom("B0AAAA0001", "B0AAAA0002", "B0AAAA0003");
const row = fc.record({
  asin: fc.tuple(asin, fc.boolean()).map(([value, lower]) => (lower ? value.toLowerCase() : value)),
  profileId: fc.constantFrom("ana", "ben", "cy", "dee"),
  localBookId: fc.option(fc.constantFrom("local-1", "local-2"), { nil: null })
}).map((entry) => ({
  ...entry, catalogId: `${entry.profileId}:${entry.asin}`, profileName: entry.profileId, title: entry.asin
}) as unknown as LibationBook);

// cced29d4
test("books owned by several Audible accounts show once and keep every owner", () => {
  check(fc.property(fc.array(row, { maxLength: 12 }), (rows) => {
    const grouped = groupAudibleBooks(rows);
    const product = (book: { asin: string }) => book.asin.toUpperCase();
    assert.deepEqual(grouped.map(product), [...new Set(rows.map(product))]);
    for (const book of grouped) {
      const owned = rows.filter((entry) => product(entry) === product(book));
      assert.deepEqual(book.accounts.map((account) => account.profileId), [...new Set(owned.map((entry) => entry.profileId))]);
      // A copy any owner already has on the server marks the book as present.
      assert.equal(book.localBookId, owned.find((entry) => entry.localBookId)?.localBookId ?? null);
    }
  }));
});
