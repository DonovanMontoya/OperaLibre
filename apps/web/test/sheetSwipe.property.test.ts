import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { shouldDismissSheet } from "../src/sheetSwipe.ts";

const velocity = fc.integer({ min: 0, max: 3000 }).map((value) => value / 1000);
const height = fc.integer({ min: 80, max: 1200 });
// How far the sheet was dragged, as a share of its own height.
const share = fc.integer({ min: -300, max: 1500 }).map((value) => value / 1000);

// 3cf7dd33
test("a sheet closes when dragged a third of the way down and stays for a twitch or an upward drag", () => {
  check(fc.property(share, velocity, height, (dragged, speed, sheet) => {
    const moved = sheet * dragged;
    if (dragged >= 0.3) assert.equal(shouldDismissSheet(moved, speed, sheet), true);
    if (moved < 24) assert.equal(shouldDismissSheet(moved, speed, sheet), false);
  }));
});
