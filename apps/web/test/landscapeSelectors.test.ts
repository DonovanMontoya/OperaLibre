import assert from "node:assert/strict";
import { test } from "node:test";
import { readStylesheet } from "./readStyles.ts";

// The iOS app still deploys to iOS 15.0, whose WebKit drops any rule using
// :has() (added in 15.4). Landscape layouts that depend on which game is open
// or whether a book is under way must key off classes the app sets instead.
const styles = readStylesheet(new URL("../src/styles.css", import.meta.url));

test("the landscape book wall hides runtime by row state, not :has()", () => {
  assert.doesNotMatch(styles, /:has\(\s*\.book-progress/);
  assert.match(styles, /\.book-row\.in-progress \.book-runtime-tag/);
});
