import assert from "node:assert/strict";
import test from "node:test";
import { readerHandoff } from "../src/readerHandoff.ts";

test("while the first page is drawn the tab bar stays and the reader is unseen", () => {
  assert.deepEqual(readerHandoff(true, false, false), { tabsVisible: true, tabsLeaving: false, readerHidden: true });
});

test("a drawn page shows the reader rising while the bar, still up, fades with it", () => {
  assert.deepEqual(readerHandoff(true, true, false), { tabsVisible: true, tabsLeaving: true, readerHidden: false });
});

test("once the reader has risen the bar goes", () => {
  assert.deepEqual(readerHandoff(true, true, true), { tabsVisible: false, tabsLeaving: false, readerHidden: false });
});

test("away from the iPad's floating bar nothing is held", () => {
  assert.deepEqual(readerHandoff(false, false, false), { tabsVisible: false, tabsLeaving: false, readerHidden: false });
});
