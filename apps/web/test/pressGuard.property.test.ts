import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { installPressGuard } from "../src/pressGuard.ts";

type Box = { left: number; top: number; right: number; bottom: number };

const box: fc.Arbitrary<Box> = fc.tuple(fc.integer({ min: 0, max: 600 }), fc.integer({ min: 0, max: 900 }),
  fc.integer({ min: 24, max: 300 }), fc.integer({ min: 24, max: 120 }))
  .map(([left, top, width, height]) => ({ left, top, right: left + width, bottom: top + height }));
// How far past one edge the finger lifted: negative is still on the control,
// a few pixels is a fingertip rolling over the edge, more is backing out.
const lift = fc.record({ outside: fc.integer({ min: -20, max: 200 }), edge: fc.constantFrom("left", "right", "top", "bottom") });

function control(rect: Box) {
  const button = { closest: () => button, getBoundingClientRect: () => rect, contains: (node: unknown) => node === button };
  return button;
}

function fire(root: EventTarget, type: string, target: unknown, init: Record<string, unknown>, timeStamp: number) {
  const event = new Event(type, { cancelable: true });
  Object.defineProperty(event, "target", { value: target });
  Object.defineProperty(event, "timeStamp", { value: timeStamp });
  Object.assign(event, { pointerId: 1, isPrimary: true, ...init });
  root.dispatchEvent(event);
  return event;
}

function press(rect: Box, point: { x: number; y: number }, pointerType: string, hitArea: unknown = null) {
  const root = new EventTarget();
  installPressGuard(root);
  let clicks = 0;
  root.addEventListener("click", () => { clicks += 1; });
  const button = control(rect);
  const previous = Object.getOwnPropertyDescriptor(globalThis, "document");
  Object.defineProperty(globalThis, "document", { configurable: true, value: { elementFromPoint: () => hitArea === "self" ? button : hitArea } });
  try {
    fire(root, "pointerdown", button, { pointerType, clientX: rect.left + 5, clientY: rect.top + 5 }, 100);
    fire(root, "pointerup", button, { pointerType, clientX: point.x, clientY: point.y }, 180);
    fire(root, "click", button, {}, 190);
  } finally {
    if (previous) Object.defineProperty(globalThis, "document", previous);
    else delete (globalThis as { document?: unknown }).document;
  }
  return clicks === 1;
}

function liftPoint(rect: Box, { outside, edge }: { outside: number; edge: string }) {
  const inside = { x: rect.left + 5, y: rect.top + 5 };
  if (edge === "left") return { x: rect.left - outside, y: inside.y };
  if (edge === "right") return { x: rect.right + outside, y: inside.y };
  if (edge === "top") return { x: inside.x, y: rect.top - outside };
  return { x: inside.x, y: rect.bottom + outside };
}

// 696821cd
test("a touch that lifts clearly off a control never activates it, and one that lifts on it always does", () => {
  check(fc.property(box, lift, fc.constantFrom("touch", "pen"), (rect, where, pointerType) => {
    assert.equal(press(rect, liftPoint(rect, where), pointerType), where.outside <= 12);
  }));
});

// 696821cd
test("a mouse press is never dropped", () => {
  check(fc.property(box, lift, (rect, where) => {
    assert.equal(press(rect, liftPoint(rect, where), "mouse"), true);
  }));
});

// 3cf7dd33
test("a lift outside the box counts only when the control's own hit area is under the finger", () => {
  check(fc.property(box, lift, fc.constantFrom("self", "other", "nothing"), (rect, where, under) => {
    fc.pre(where.outside > 12);
    const other = { closest: () => other };
    const hitArea = under === "self" ? "self" : under === "other" ? other : null;
    assert.equal(press(rect, liftPoint(rect, where), "touch", hitArea), under === "self");
  }));
});
