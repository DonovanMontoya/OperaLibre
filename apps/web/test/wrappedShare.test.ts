import assert from "node:assert/strict";
import test from "node:test";
import { demoWrapped, type WrappedSummary } from "../src/wrappedModel.ts";
import { SHARE_LOOKS, shareCardForSlide, shareCardsFor, shareMood } from "../src/wrappedShare.ts";

const full = (): WrappedSummary => demoWrapped(
  ["a", "b", "c", "d", "e"].map((id, index) => ({
    id, title: id, author: `Author ${index}`, narrator: `Narrator ${index}`, coverArtUrl: null, genres: ["Fantasy"]
  })),
  2026
);

test("a full year offers every card, and a thin one only what it can back up", () => {
  assert.deepEqual(shareCardsFor(full()), ["year", "minutes", "book", "topBooks", "genre", "persona"]);
  const thin: WrappedSummary = {
    ...full(), topBooks: [], pullBooks: [], genreThemes: [], sessionCount: 1, hourSeconds: Array(24).fill(0)
  };
  assert.deepEqual(shareCardsFor(thin), ["year", "minutes"]);
});

test("sharing from a slide opens on that slide's card", () => {
  const cards = shareCardsFor(full());
  assert.equal(shareCardForSlide("genres", cards), "genre");
  assert.equal(shareCardForSlide("clock", cards), "persona");
  assert.equal(shareCardForSlide("rhythm", cards), "year");
  assert.equal(shareCardForSlide("genres", ["year", "minutes"]), "year");
});

test("share looks have unique non-reserved ids and genre card follows the genre mood", () => {
  const ids = new Set<string>();
  for (const look of SHARE_LOOKS) {
    assert.ok(!ids.has(look.id) && look.id !== "story", look.id);
    ids.add(look.id);
  }
  assert.equal(shareMood("genre", full()), "fantasy");
});
