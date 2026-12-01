import assert from "node:assert/strict";
import test from "node:test";
import { fc, SEED } from "./propertyCheck.ts";
import { bytesSource, readAudioFileTags } from "../src/audioTags.ts";

const encoder = new TextEncoder();

function concat(...parts: Uint8Array[]) {
  const output = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    output.set(part, offset);
    offset += part.length;
  }
  return output;
}

function latin1(value: string) {
  return Uint8Array.from([...value].map((character) => character.charCodeAt(0) & 0xff));
}

function u32(value: number) {
  return Uint8Array.from([(value >>> 24) & 0xff, (value >>> 16) & 0xff, (value >>> 8) & 0xff, value & 0xff]);
}

function box(type: string, ...payload: Uint8Array[]) {
  const body = concat(...payload);
  return concat(u32(body.length + 8), latin1(type), body);
}

function textItem(type: string, value: string) {
  return box(type, box("data", u32(1), u32(0), encoder.encode(value)));
}

function m4b(...items: Uint8Array[]) {
  return concat(
    box("ftyp", latin1("M4B ")),
    box(
      "moov",
      box("mvhd", u32(0), u32(0), u32(0), u32(1_000), u32(1_000), new Uint8Array(80)),
      box("udta", box("meta", u32(0),
        box("hdlr", u32(0), u32(0), latin1("mdir"), latin1("appl"), u32(0), u32(0), Uint8Array.from([0])),
        box("ilst", ...items)))
    )
  );
}

const RUN = { seed: SEED, numRuns: 300 };

const markupPiece = fc.constantFrom(
  "<", ">", "</", "/>", "&lt;", "&gt;", "&LT;", "&amp;", "&amp;lt;", "&amp;gt;", "&", "lt;", "gt;", "amp;",
  "b", "p", "br", "script", "img src=x", "alert(1)", "words", " ", "\n"
);
const markup = fc.array(markupPiece, { maxLength: 24 }).map((pieces) => pieces.join(""));

// bdded324, 9b34b8f1
test("a description read from a file's tags holds no angle bracket, however its markup was escaped or broken", async () => {
  await fc.assert(fc.asyncProperty(markup, async (description) => {
    const tags = await readAudioFileTags(bytesSource(m4b(textItem("©nam", "Title"), textItem("desc", description))));
    assert.ok(tags);
    assert.doesNotMatch(tags.description ?? "", /[<>]/);
  }), RUN);
});

const word = fc.stringMatching(/^[A-Za-z0-9]{1,6}$/);
const titlePiece = fc.oneof(word, fc.constantFrom("<", ">", "<3", "->", "<b>", "</i>"));
const plainTitle = fc.array(titlePiece, { minLength: 1, maxLength: 6 }).map((pieces) => pieces.join(" "));

// 9b34b8f1
test("angle brackets in a title or author are text, not markup to remove", async () => {
  await fc.assert(fc.asyncProperty(plainTitle, plainTitle, fc.boolean(), async (title, author, escaped) => {
    const stored = (value: string) => escaped
      ? value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
      : value;
    const tags = await readAudioFileTags(bytesSource(m4b(textItem("©nam", stored(title)), textItem("©ART", stored(author)))));
    assert.ok(tags);
    assert.equal(tags.title, title);
    assert.equal(tags.author, author);
  }), RUN);
});
