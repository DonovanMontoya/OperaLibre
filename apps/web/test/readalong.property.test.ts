import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  anchorAfterRelocation, companionOpenUrl, findActiveFragmentIndex, parseReadalongLabel, shouldTurnToIllustration
} from "../src/readalong.ts";
import type { SyncFragment } from "../src/types.ts";

// Whole milliseconds: fast-check's doubles crowd towards zero, and a narration
// clock has to land anywhere in the book.
const millis = (min: number, max: number) => fc.integer({ min: min * 1000, max: max * 1000 }).map((value) => value / 1000);
const seconds = millis(0, 900);
const lead = fc.constantFrom(0, 0.15, 0.5);

// Sentences in narration order, with pauses of any length between them.
const fragments: fc.Arbitrary<SyncFragment[]> = fc
  .array(fc.tuple(millis(0, 120), millis(1, 30)),
    { minLength: 1, maxLength: 12 })
  .map((steps) => {
    let clock = 0;
    return steps.map(([pause, length], index) => {
      const startSeconds = clock + pause;
      clock = startSeconds + length;
      return { startSeconds, endSeconds: clock, href: "chapter.xhtml", text: `sentence ${index}` };
    });
  });

// f88fa416
test("no sentence is highlighted while the narration is inside a recovery gap", () => {
  const gap = fc.tuple(seconds, millis(1, 600), fc.integer({ min: 0, max: 999 }));
  check(fc.property(fragments, gap, lead, (map, [startSeconds, length, within], leadSeconds) => {
    const endSeconds = startSeconds + length;
    const at = startSeconds + (length * within) / 1000;
    assert.equal(findActiveFragmentIndex(map, at, leadSeconds, [{ startSeconds, endSeconds }]), -1);
  }));
});

// c3d7caea
test("a sentence is not held through a long stretch nothing is mapped to", () => {
  check(fc.property(fragments, seconds, lead, (map, at, leadSeconds) => {
    const index = findActiveFragmentIndex(map, at, leadSeconds);
    if (index < 0) return;
    assert.ok(map[index].startSeconds <= at + leadSeconds);
    // Only a short pause may keep the sentence that preceded it.
    assert.ok(at + leadSeconds < map[index].endSeconds + leadSeconds + 5 + 1e-9,
      `sentence ${index} ended at ${map[index].endSeconds} but is active at ${at}`);
  }));
});

// Reader places modelled as numbers: a page covers start..end.
const compare = (a: string, b: string) => Number(a) - Number(b);
const place = fc.integer({ min: 0, max: 10_000 }).map(String);
const page = fc.tuple(fc.integer({ min: 0, max: 10_000 }), fc.integer({ min: 0, max: 200 }))
  .map(([start, length]) => ({ start: String(start), end: String(start + length) }));

// a5198cca
test("pages passed through while restoring never replace the remembered place", () => {
  check(fc.property(place, fc.array(page, { minLength: 1, maxLength: 8 }), (remembered, passed) => {
    let anchor: string | null = remembered;
    for (const shown of passed) {
      const update = anchorAfterRelocation(anchor, shown, compare, true);
      anchor = update.anchor;
      assert.equal(anchor, remembered);
      const onPage = compare(remembered, shown.start) >= 0 && compare(remembered, shown.end) <= 0;
      assert.equal(update.arrived, onPage);
    }
  }));
});

// a5198cca
test("a remembered place still on the page is kept, and a page turn moves it", () => {
  check(fc.property(place, page, fc.boolean(), (remembered, shown, restoring) => {
    const onPage = compare(remembered, shown.start) >= 0 && compare(remembered, shown.end) <= 0;
    const update = anchorAfterRelocation(remembered, shown, compare, restoring);
    if (onPage) assert.deepEqual(update, { anchor: remembered, arrived: true });
    else if (!restoring) assert.deepEqual(update, { anchor: shown.start, arrived: true });
  }));
});

const appOrigin = fc.constantFrom("capacitor://localhost", "https://localhost", "http://localhost:5197");
const pathPart = fc.stringMatching(/^[A-Za-z0-9 ._~%-]{1,12}$/);
const path = fc.array(pathPart, { minLength: 1, maxLength: 4 }).map((parts) => parts.map(encodeURIComponent).join("/"));

// 11738a13
test("the apps never offer a companion stored on the device as a page to open", () => {
  const local = fc.tuple(appOrigin, path, fc.constantFrom("absolute", "relative", "blob", "capacitor-file"));
  check(fc.property(local, ([app, file, shape]) => {
    const url = shape === "absolute" ? `${app}/${file}`
      : shape === "relative" ? `/${file}`
      : shape === "blob" ? `blob:${app}/${file}`
      : `https://files.example/_capacitor_file_/${file}`;
    assert.equal(companionOpenUrl(url, true, `${app}/index.html`), undefined);
  }));
});

// 11738a13
test("a companion on the server keeps its Open link, and browsers keep every link", () => {
  const server = fc.constantFrom("https://books.example", "http://192.168.1.20:4920", "https://nas.tailnet.ts.net/operalibre");
  check(fc.property(appOrigin, server, path, fc.boolean(), (app, origin, file, native) => {
    const url = `${origin}/api/books/b/companions/${file}`;
    assert.equal(companionOpenUrl(url, native, `${app}/index.html`), url);
    assert.equal(companionOpenUrl(`${app}/${file}`, false, `${app}/index.html`), `${app}/${file}`);
  }));
});

const href = fc.constantFrom("OEBPS/ch1.xhtml", "OEBPS/ch2.xhtml", "text/part0007.html");

// 6f935a3d
test("a picture that is not on the page is turned to unless its heading page is already showing", () => {
  check(fc.property(href, href, fc.option(fc.integer({ min: 1, max: 40 }), { nil: undefined }), fc.boolean(), fc.boolean(),
    (gapHref, currentHref, currentPage, heading, hasCfi) => {
      const gap = { href: gapHref, heading, ...(hasCfi ? { cfi: "epubcfi(/6/2!/4/2)" } : {}) };
      assert.equal(shouldTurnToIllustration(gap, currentHref, currentPage, true), false);
      const turn = shouldTurnToIllustration(gap, currentHref, currentPage, false);
      if (gapHref !== currentHref) assert.equal(turn, true);
      // An open section does not mean the heading picture on its first page is in view.
      if (heading && currentPage !== 1) assert.equal(turn, true);
      if (heading && gapHref === currentHref && currentPage === 1) assert.equal(turn, false);
    }));
});

const titleWord = fc.constantFrom("The", "Long", "Road", "Home", "Winter", "Storm", "Letters", "Arrival", "Harbor");
const title = fc.array(titleWord, { minLength: 1, maxLength: 4 }).map((words) => words.join(" "));

// 91686c38
test("a bare number before a chapter title reads the same as a spelled-out chapter label", () => {
  check(fc.property(fc.integer({ min: 1, max: 400 }), title, fc.constantFrom(" ", "  ", ". ", ": ", " - "),
    (number, name, separator) => {
      const labelled = parseReadalongLabel(`Chapter ${number}: ${name}`);
      assert.equal(labelled.number, number);
      assert.deepEqual(parseReadalongLabel(`${number}${separator}${name}`), labelled);
      assert.deepEqual(parseReadalongLabel(String(number)), { number, series: "", key: "" });
    }));
});
