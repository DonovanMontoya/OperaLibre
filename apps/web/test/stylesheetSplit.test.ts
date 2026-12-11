import assert from "node:assert/strict";
import test from "node:test";
import {
  TRIMMED_STYLESHEET_MARKER,
  adoptCompleteStylesheet,
  findTrimmedStylesheet,
  selectsOnlyNativeApp,
  stripNativeOnlyRules,
  trimmedStylesheet
} from "../src/stylesheetSplit.ts";

test("only selectors that need the native class on the page are native-only", () => {
  assert.equal(selectsOnlyNativeApp("html.native-app .shelf"), true);
  assert.equal(selectsOnlyNativeApp("html.native-app.platform-ios:not(.dark-mode) .library-pane .x"), true);
  assert.equal(selectsOnlyNativeApp(".native-app .shelf>.row"), true);
  assert.equal(selectsOnlyNativeApp("html[data-fold-axis=\"vertical\"].native-app .x"), true);
  // Every selector of the list has to be native-only.
  assert.equal(selectsOnlyNativeApp("html.native-app .x, .x"), false);
  // Negated, nested in :is(), or a longer class name: the web can match these.
  assert.equal(selectsOnlyNativeApp("html:not(.native-app) .x"), false);
  assert.equal(selectsOnlyNativeApp("html:is(.native-app, .preview) .x"), false);
  assert.equal(selectsOnlyNativeApp("html.native-app-preview .x"), false);
  assert.equal(selectsOnlyNativeApp("[class~=\".native-app\"] .x"), false);
  assert.equal(selectsOnlyNativeApp(".shelf"), false);
  // What a launch paints before the app renders stays in both copies.
  assert.equal(selectsOnlyNativeApp("html.native-app"), false);
  assert.equal(selectsOnlyNativeApp("html.native-app.dark-mode body"), false);
  assert.equal(selectsOnlyNativeApp("html.native-app body::before"), false);
  assert.equal(selectsOnlyNativeApp("html.native-app #root"), false);
});

test("the trimmed copy keeps every other rule in its original order", () => {
  const css = [
    "@charset \"UTF-8\";",
    ":root{--a:1}",
    "html.native-app .tabs{height:54px}",
    ".tabs{height:40px}",
    "@media (max-width:600px){html.native-app .tabs{height:60px}.tabs{height:30px}}",
    "@media (min-width:900px){html.native-app .rail{width:80px}}",
    "@supports (display:grid){@media (hover:hover){html.native-app .x{color:red}}}",
    "@keyframes spin{from{transform:rotate(0)}to{transform:rotate(1turn)}}",
    "@layer shell{html.native-app .y{color:blue}}",
    "html.native-app .z{content:\"}{\";background:url(data:image/svg+xml;utf8,<svg/>)}",
    ".after{color:green}",
    "html.native-app.dark-mode body{background:#000}"
  ].join("");
  assert.equal(stripNativeOnlyRules(css), [
    "@charset \"UTF-8\";",
    ":root{--a:1}",
    ".tabs{height:40px}",
    "@media (max-width:600px){.tabs{height:30px}}",
    "@keyframes spin{from{transform:rotate(0)}to{transform:rotate(1turn)}}",
    "@layer shell{html.native-app .y{color:blue}}",
    ".after{color:green}",
    "html.native-app.dark-mode body{background:#000}"
  ].join(""));
});

test("nested rules go with their native-only parent", () => {
  assert.equal(stripNativeOnlyRules("html.native-app .a{color:red;&:hover{color:blue}}.b{&:hover{color:red}}"),
    ".b{&:hover{color:red}}");
});

test("the marker follows @charset and @import and stripping is stable", () => {
  const css = "@charset \"UTF-8\";@import url(a.css);.x{color:red}html.native-app .y{color:blue}";
  const trimmed = trimmedStylesheet(css);
  assert.ok(trimmed.startsWith(`@charset "UTF-8";@import url(a.css);${TRIMMED_STYLESHEET_MARKER}{`));
  assert.equal(stripNativeOnlyRules(stripNativeOnlyRules(css)), stripNativeOnlyRules(css));
});

class FakeLink extends EventTarget {
  rel = "";
  href = "";
  removed = false;
  remove() { this.removed = true; }
}
// Node has no Element; the lookup only needs `ownerNode instanceof Element`.
Reflect.set(globalThis, "Element", FakeLink);
Reflect.set(globalThis, "window", { setTimeout, clearTimeout });

function page(withMarker = true) {
  const trimmed = new FakeLink();
  const appended: FakeLink[] = [];
  const sheet = (ownerNode: FakeLink, selectors: string[]) => ({ ownerNode, cssRules: selectors.map(selectorText => ({ selectorText })) });
  const doc = {
    styleSheets: [
      sheet(new FakeLink(), ["@font-face"]),
      sheet(trimmed, withMarker ? [TRIMMED_STYLESHEET_MARKER, ".x"] : [".x"])
    ],
    head: { appendChild: (link: FakeLink) => { appended.push(link); return link; } },
    createElement: () => new FakeLink()
  } as unknown as Document;
  return { doc, trimmed, appended };
}

test("the phone apps swap the trimmed copy for the complete one before rendering", async () => {
  const { doc, trimmed, appended } = page();
  assert.equal(findTrimmedStylesheet(doc), trimmed);
  const ready = adoptCompleteStylesheet(doc, "capacitor://localhost/assets/native-app-styles.css");
  assert.equal(appended.length, 1);
  assert.equal(appended[0]!.rel, "stylesheet");
  assert.equal(trimmed.removed, false, "kept until the complete copy applies");
  appended[0]!.dispatchEvent(new Event("load"));
  await ready;
  assert.equal(trimmed.removed, true);
});

test("a complete copy that fails to load leaves the trimmed one in place", async () => {
  const { doc, trimmed, appended } = page();
  const warn = console.warn;
  console.warn = () => {};
  try {
    const ready = adoptCompleteStylesheet(doc, "missing.css");
    appended[0]!.dispatchEvent(new Event("error"));
    await ready;
  } finally {
    console.warn = warn;
  }
  assert.equal(trimmed.removed, false);
});

test("a slow complete copy stops holding the render back and still swaps in later", async () => {
  const { doc, trimmed, appended } = page();
  await adoptCompleteStylesheet(doc, "slow.css", 5);
  assert.equal(trimmed.removed, false);
  appended[0]!.dispatchEvent(new Event("load"));
  assert.equal(trimmed.removed, true);
});

test("the complete copy is linked even when the trimmed one cannot be found", async () => {
  const { doc, trimmed, appended } = page(false);
  const ready = adoptCompleteStylesheet(doc, "native-app-styles.css");
  assert.equal(appended.length, 1, "both linked is still the original cascade");
  appended[0]!.dispatchEvent(new Event("load"));
  await ready;
  assert.equal(trimmed.removed, false);
});
