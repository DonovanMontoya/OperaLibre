import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { isBookPosture, isFlatSidePosture, resolveFoldLayoutState, usesFoldLayout, type DeviceFoldState } from "../src/deviceFold.ts";

const posture = fc.constantFrom("closed", "half-open", "flat", "unknown") as fc.Arbitrary<DeviceFoldState["posture"]>;
const axis = fc.constantFrom("vertical", "horizontal") as fc.Arbitrary<"vertical" | "horizontal">;
const angle = fc.option(fc.integer({ min: 0, max: 1800 }).map((value) => value / 10), { nil: undefined });
const fold = (active: fc.Arbitrary<boolean>) => fc.record({
  x: fc.integer({ min: 0, max: 1200 }), y: fc.integer({ min: 0, max: 1200 }),
  width: fc.integer({ min: 0, max: 60 }), height: fc.integer({ min: 0, max: 1200 }), axis, active
});
const state = (active: fc.Arbitrary<boolean> = fc.boolean()): fc.Arbitrary<DeviceFoldState> =>
  fc.record({ posture, angle, fold: fc.option(fold(active), { nil: undefined }) }, { requiredKeys: ["posture"] });

// 4f3e8733
test("an active crease keeps the layout split whatever posture and angle the hinge reports", () => {
  const creased = fc.record({ posture, angle, fold: fold(fc.constant(true)) }, { requiredKeys: ["posture", "fold"] });
  check(fc.property(creased, state(), (reported, previous) => {
    const layout = resolveFoldLayoutState(reported, previous);
    assert.equal(usesFoldLayout(layout), true);
    // The stylesheet reads the posture too, so a delayed "closed" must not reach it.
    assert.equal(layout.posture, "half-open");
    assert.deepEqual(layout.fold, reported.fold);
  }));
});

// 2af0e463
test("an inactive hinge that has nearly shut is already laid out as the cover", () => {
  const closing = fc.record({
    posture: fc.constant("half-open" as const),
    angle: fc.integer({ min: 0, max: 700 }).map((value) => value / 10),
    fold: fc.option(fold(fc.constant(false)), { nil: undefined })
  }, { requiredKeys: ["posture", "angle"] });
  check(fc.property(closing, state(), (reported, previous) => {
    const layout = resolveFoldLayoutState(reported, previous);
    assert.equal(layout.posture, "closed");
    assert.equal(usesFoldLayout(layout), false);
  }));
});

// 2964717f, 27f06a27, 5f815c20
test("a screen opened flat on its side is a book when creased and a flat spread when not, never both", () => {
  const sideways = fc.record({
    posture: fc.constantFrom("flat" as const, "half-open" as const),
    angle,
    fold: fold(fc.boolean()).map((value) => ({ ...value, axis: "vertical" as const }))
  }, { requiredKeys: ["posture", "fold"] });
  check(fc.property(sideways, (reported) => {
    assert.notEqual(isBookPosture(reported), isFlatSidePosture(reported));
    assert.equal(isBookPosture(reported), reported.posture === "half-open" || reported.fold!.active);
  }));
});

// 27f06a27, 5f815c20
test("only a vertical fold gives the reader two pages", () => {
  check(fc.property(state(), (reported) => {
    if (reported.fold?.axis === "vertical") return;
    assert.equal(isBookPosture(reported), false);
    assert.equal(isFlatSidePosture(reported), false);
  }));
});
