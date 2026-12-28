import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { cleanCatalogDescription, displayBookDescription, displayPublishedDate } from "../src/bookMetadata.ts";
import { testBook } from "./bookFixture.ts";
import type { Book } from "../src/types.ts";

function book(description: string | null): Book {
  return testBook({ title: "Title", description });
}

// Pieces that markup, escaped markup and doubly escaped markup are made of.
const markupPiece = fc.constantFrom(
  "<", ">", "</", "/>", "&lt;", "&gt;", "&LT;", "&#60;", "&#62;", "&#x3c;", "&#x3E;", "&amp;", "&amp;lt;", "&amp;gt;",
  "&", "lt;", "gt;", "amp;", "#60;", "b", "p", "br", "script", "img src=x", "alert(1)", "words", " ", "\n", "\""
);
const markup = fc.array(markupPiece, { maxLength: 24 }).map((pieces) => pieces.join(""));
const HTML_TAG = /<\/?[a-z][^>]*>/i;

// bdded324
test("a cleaned catalogue description holds no angle bracket, however its markup was escaped or broken", () => {
  check(fc.property(markup, (description) => {
    assert.doesNotMatch(cleanCatalogDescription(description) ?? "", /[<>]/);
  }), 1_000);
});

// 23b53c60, bdded324
test("a shown description never contains an HTML tag", () => {
  check(fc.property(markup, (description) => {
    assert.doesNotMatch(displayBookDescription(book(description)) ?? "", HTML_TAG);
  }), 1_000);
});

const nonBreakingSpace = fc.constantFrom(
  "&nbsp;", "&NBSP;", "&#160;", "&#0160;", "&#xa0;", "&#x00A0;", "&amp;nbsp;", "&amp;amp;#160;"
);
const blank = fc.tuple(
  fc.array(fc.oneof(nonBreakingSpace, fc.constantFrom(" ", "\t", "\n")), { minLength: 1, maxLength: 8 }),
  // Cached metadata sometimes loses the final semicolon.
  fc.constantFrom("", "&nbsp", "&#160", "&amp;nbsp")
).map(([pieces, tail]) => pieces.join("") + tail);

// aacf2e36
test("a description of nothing but spaces and non-breaking spaces is not shown", () => {
  check(fc.property(blank, (description) => {
    assert.equal(displayBookDescription(book(description)), null);
    assert.equal(cleanCatalogDescription(description), null);
  }));
});

const sentence = fc.array(fc.stringMatching(/^[A-Za-z]{1,8}$/), { minLength: 1, maxLength: 5 })
  .map((words) => words.join(" "));
const paragraph = fc.array(sentence, { minLength: 1, maxLength: 3 });
const lineBreak = fc.constantFrom("<br>", "<br/>", "<br />", "<BR>");
const paragraphTag = fc.constantFrom("p", "div", "P");

// 23b53c60
test("paragraphs and line breaks of an HTML description survive as plain text", () => {
  check(fc.property(
    fc.array(paragraph, { minLength: 1, maxLength: 4 }), lineBreak, paragraphTag, fc.boolean(),
    (paragraphs, lineBreak, tag, inline) => {
      const html = paragraphs
        .map((lines) => `<${tag}>${inline ? "<i>" : ""}${lines.join(lineBreak)}${inline ? "</i>" : ""}</${tag}>`)
        .join("");
      const expected = paragraphs.map((lines) => lines.join("\n")).join("\n\n");
      assert.equal(cleanCatalogDescription(html), expected);
      assert.equal(displayBookDescription(book(html)), expected);
    }
  ));
});

const calendarDate = fc.tuple(
  fc.integer({ min: 1000, max: 9999 }), fc.integer({ min: 1, max: 12 }), fc.integer({ min: 1, max: 28 })
).map(([year, month, day]) => `${year}-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`);
const two = (max: number) => fc.integer({ min: 0, max }).map((value) => String(value).padStart(2, "0"));
const timeOfDay = fc.tuple(
  fc.constantFrom("T", " "), two(23), two(59), two(59), fc.constantFrom("", ".000", ".123456"),
  fc.oneof(fc.constantFrom("", "Z"), fc.tuple(fc.constantFrom("+", "-"), two(14), fc.constantFrom(":", "")).map(([sign, hours, colon]) => `${sign}${hours}${colon}00`))
).map(([separator, hours, minutes, seconds, fraction, zone]) => `${separator}${hours}:${minutes}:${seconds}${fraction}${zone}`);

// 23b53c60
test("a published timestamp shows as its calendar date, whatever the time and zone stored with it", () => {
  check(fc.property(calendarDate, timeOfDay, (date, time) => {
    const shown = displayPublishedDate(`${date}${time}`);
    assert.equal(shown, displayPublishedDate(date));
    assert.ok(shown && !shown.includes(time.slice(1)));
  }));
});
