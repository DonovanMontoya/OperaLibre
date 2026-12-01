import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  bookMatchesShelfReading,
  bookMatchesShelfSearch,
  bookReadingAvailability,
  compareShelfAddedAt,
  shelfSearchWords
} from "../src/shelfFilters.ts";
import type { Book } from "../src/types.ts";

const word = fc.stringMatching(/^[a-z]{3,8}$/);
const phrase = fc.array(word, { minLength: 1, maxLength: 3 });
const mixedCase = (value: string, upper: boolean[]) =>
  [...value].map((c, index) => (upper[index % upper.length] ? c.toUpperCase() : c)).join("");

// The searchable fields of a book, each as the words it holds. Catalogues
// cached by older builds can lack the series, the tags or the genres.
const searchable = fc.record({
  title: phrase,
  author: phrase,
  narrator: fc.option(phrase, { nil: null }),
  series: fc.option(phrase, { nil: undefined }),
  tags: fc.option(fc.array(phrase, { maxLength: 2 }), { nil: undefined }),
  genres: fc.option(fc.array(phrase, { maxLength: 2 }), { nil: undefined })
});

type Searchable = typeof searchable extends fc.Arbitrary<infer T> ? T : never;

function bookFrom(fields: Searchable, upper: boolean[]): Book {
  const text = (words: string[]) => mixedCase(words.join(" "), upper);
  return {
    title: text(fields.title),
    author: text(fields.author),
    narrator: fields.narrator ? text(fields.narrator) : null,
    ...(fields.series === undefined ? {} : { metadata: { series: text(fields.series) } }),
    ...(fields.tags === undefined ? {} : { tags: fields.tags.map((tag) => ({ name: text(tag) })) }),
    ...(fields.genres === undefined ? {} : { genres: fields.genres.map(text) })
  } as unknown as Book;
}

function allWords(fields: Searchable) {
  return [
    ...fields.title, ...fields.author, ...(fields.narrator ?? []), ...(fields.series ?? []),
    ...(fields.tags ?? []).flat(), ...(fields.genres ?? []).flat()
  ];
}

const casing = fc.array(fc.boolean(), { minLength: 1, maxLength: 5 });
const gap = fc.constantFrom(" ", "  ", "\t", " \n ");

// 8aba39eb
test("a search for words from anywhere on a book finds it, in any order, case and spacing", () => {
  check(fc.property(
    searchable, casing, casing, fc.array(fc.nat(), { minLength: 1, maxLength: 4 }), gap, fc.boolean(),
    (fields, bookCase, queryCase, picks, gap, padded) => {
      const words = allWords(fields);
      const query = picks.map((pick) => mixedCase(words[pick % words.length], queryCase)).join(gap);
      const typed = padded ? ` ${query}${gap}` : query;
      const book = bookFrom(fields, bookCase);
      assert.ok(bookMatchesShelfSearch(book, typed), typed);
      assert.ok(bookMatchesShelfSearch(book, shelfSearchWords(typed)), typed);
    }
  ));
});

// 8aba39eb
test("a search word that is nowhere on a book rules it out, whatever else matches", () => {
  check(fc.property(searchable, casing, fc.array(fc.nat(), { maxLength: 3 }), fc.nat(), (fields, bookCase, picks, at) => {
    const words = allWords(fields);
    // No field holds a digit, so this word cannot be part of one.
    const query = picks.map((pick) => words[pick % words.length]);
    query.splice(at % (query.length + 1), 0, "x9");
    assert.equal(bookMatchesShelfSearch(bookFrom(fields, bookCase), query.join(" ")), false);
  }));
});

const readable = fc.record({
  readingFile: fc.option(fc.record({ extension: fc.constantFrom("epub", "EPUB", "Epub", "pdf", "txt") }), { nil: null }),
  syncFile: fc.option(fc.record({ source: fc.constantFrom("sidecar", "generated", "chapters", "external") }), { nil: null })
}) as unknown as fc.Arbitrary<Pick<Book, "readingFile" | "syncFile">>;

// 53eb287a
test("no book is offered as follow-along when sentence following is unavailable", () => {
  check(fc.property(readable, (book) => {
    assert.equal(bookReadingAvailability(book, false), book.readingFile ? "ebook" : "none");
    assert.equal(bookMatchesShelfReading(book, "followAlong", false), false);
    assert.equal(bookMatchesShelfReading(book, "ebook", false), !!book.readingFile);
    // Turning it on can only move a book from ebook to follow-along.
    const available = bookReadingAvailability(book, true);
    assert.ok(available === bookReadingAvailability(book, false) || (available === "followAlong" && !!book.readingFile));
  }));
});

const addedAt = fc.oneof(
  fc.date({ min: new Date("1990-01-01T00:00:00Z"), max: new Date("2100-01-01T00:00:00Z"), noInvalidDate: true })
    .map((date) => date.toISOString()),
  fc.constantFrom(null, undefined, "", "unknown", "0000-00-00", "not a date"),
  fc.string({ maxLength: 6 })
);

// f5b6e6dd
test("sorting by newest is a total order even when a book has no usable added date", () => {
  check(fc.property(fc.array(addedAt, { maxLength: 12 }), (values) => {
    for (const left of values) {
      for (const right of values) {
        const result = compareShelfAddedAt(left, right);
        assert.ok(Number.isFinite(result));
        assert.equal(Math.sign(result) + Math.sign(compareShelfAddedAt(right, left)), 0);
      }
    }
    const time = (value: string | null | undefined) => {
      const parsed = Date.parse(value ?? "");
      return Number.isFinite(parsed) ? parsed : 0;
    };
    const sorted = [...values].sort(compareShelfAddedAt).map(time);
    for (let index = 1; index < sorted.length; index += 1) assert.ok(sorted[index - 1] >= sorted[index]);
  }));
});
