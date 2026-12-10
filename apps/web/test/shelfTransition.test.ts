import assert from "node:assert/strict";
import test from "node:test";
import { ipadSheetGround, ipadSheetTravel, markDuoTabArrival, revealDuoBookPage, revealIpadBookPage, revealPhoneBookPage, runShelfLayoutTransition, slideDuoBookPageAway, slideIpadBookPage, slidePhoneBookPage, phoneSheetReach } from "../src/shelfTransition.ts";

type Finish = () => void;

function fakeRoot(options: { viewTransitions?: boolean; reducedMotion?: boolean; spreadOnScreen?: boolean; readerOpen?: boolean; ipad?: boolean; coverWaiting?: () => boolean } = {}) {
  const { viewTransitions = true, reducedMotion = false, spreadOnScreen = true, readerOpen = false, ipad = false, coverWaiting = () => false } = options;
  const finishers: Finish[] = [];
  const updates: Promise<void>[] = [];
  const style = new Map<string, string>();
  const layout: { column: { right: number } | null; page: { left: number } | null } = { column: null, page: null };
  const pane = (rect: object | null) => rect && { getBoundingClientRect: () => rect };
  const root = {
    dataset: {} as Record<string, string>,
    style: {
      setProperty: (name: string, value: string) => void style.set(name, value),
      removeProperty: (name: string) => void style.delete(name)
    },
    classList: { contains: (name: string) => name === "platform-ios" },
    ownerDocument: {
      defaultView: {
        innerWidth: 1180,
        innerHeight: 400,
        matchMedia: () => ({ matches: reducedMotion }),
        getComputedStyle: () => ({ backgroundColor: "rgb(23, 18, 15)", backgroundImage: "none" })
      },
      body: {},
      querySelector: (selector: string) =>
        selector.endsWith("> .library-pane") ? pane(layout.column)
          : selector.endsWith("> .player-pane") ? pane(layout.page)
          : (selector.includes("epub-reader") ? readerOpen
          : selector.includes("device-ipad") ? ipad
          : selector.includes("large-cover") ? coverWaiting()
          : spreadOnScreen) ? {} : null,
      startViewTransition: viewTransitions
        ? (update: () => void | Promise<void>) => {
            updates.push(Promise.resolve(update()));
            return { finished: new Promise<void>((resolve) => finishers.push(resolve)) };
          }
        : undefined
    }
  };
  return { root: root as unknown as HTMLElement, dataset: root.dataset, finishers, updates, style, layout };
}

test("names the direction for the stylesheet until the transition finishes", async () => {
  const { root, dataset, finishers } = fakeRoot();
  let applied = false;
  runShelfLayoutTransition(root, "split", "library", () => {
    applied = true;
  });
  assert.equal(applied, true);
  assert.equal(dataset.shelfTransition, "split-library");
  finishers[0]();
  await Promise.resolve();
  assert.equal(dataset.shelfTransition, undefined);
});

test("a change made mid-flight keeps its own direction when the first one ends", async () => {
  const { root, dataset, finishers } = fakeRoot();
  runShelfLayoutTransition(root, "split", "library", () => {});
  runShelfLayoutTransition(root, "library", "split", () => {});
  finishers[0]();
  await Promise.resolve();
  assert.equal(dataset.shelfTransition, "library-split");
  finishers[1]();
  await Promise.resolve();
  assert.equal(dataset.shelfTransition, undefined);
});

for (const [name, options] of [
  ["reduced motion is on", { reducedMotion: true }],
  ["view transitions are unavailable", { viewTransitions: false }],
  ["the spread is not on screen", { spreadOnScreen: false }],
  ["the full-screen reader covers the spread", { readerOpen: true }]
] as const) {
  test(`applies the change without motion when ${name}`, () => {
    const { root, dataset } = fakeRoot(options);
    let applied = false;
    runShelfLayoutTransition(root, "library", "split", () => {
      applied = true;
    });
    assert.equal(applied, true);
    assert.equal(dataset.shelfTransition, undefined);
  });
}

function duoRoot(fold: Record<string, string>, options: Parameters<typeof fakeRoot>[0] = {}) {
  const fake = fakeRoot(options);
  Object.assign(fake.dataset, fold);
  return fake;
}

test("an open Duo draws the book page with its new layout, easing in, then lets go", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { root, dataset, finishers } = duoRoot({ foldAxis: "vertical", foldPosture: "flat" }, { coverWaiting: () => true });
  let revealDuringUpdate: string | undefined;
  revealDuoBookPage(() => {
    revealDuringUpdate = dataset.bookReveal;
  }, false, root);
  // The Shelf's transitions are already held off, and the ease named, when
  // the layout changes; a cover still on its way holds nothing back.
  assert.equal(revealDuringUpdate, "open");
  assert.equal(finishers.length, 0);
  t.mock.timers.tick(320);
  assert.equal(dataset.bookReveal, undefined);
});

test("going back on the open Duo eases the Shelf's contents in the same way", () => {
  const { root, dataset } = duoRoot({ foldAxis: "vertical", foldPosture: "half-open" });
  let revealDuringUpdate: string | undefined;
  revealDuoBookPage(() => {
    revealDuringUpdate = dataset.bookReveal;
  }, true, root);
  assert.equal(revealDuringUpdate, "back");
});

test("on the open Duo a later open or back keeps its ease to the end", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { root, dataset } = duoRoot({ foldAxis: "vertical", foldPosture: "flat" });
  revealDuoBookPage(() => {}, false, root);
  t.mock.timers.tick(200);
  revealDuoBookPage(() => {}, true, root);
  // Past the first open's end, short of the second's.
  t.mock.timers.tick(200);
  assert.equal(dataset.bookReveal, "back");
  t.mock.timers.tick(100);
  assert.equal(dataset.bookReveal, undefined);
});

for (const [name, fold, options] of [
  ["the Duo is closed", { foldPosture: "closed" }, {}],
  ["the device does not fold", {}, {}],
  ["a posture change is already moving the spread", { foldAxis: "vertical", foldPosture: "flat", foldTransition: "view" }, {}],
  ["reduced motion is on", { foldAxis: "vertical", foldPosture: "flat" }, { reducedMotion: true }]
] as const) {
  test(`opens a book page without motion when ${name}`, () => {
    const { root, dataset } = duoRoot({ ...fold }, options);
    let applied = false;
    revealDuoBookPage(() => {
      applied = true;
    }, false, root);
    assert.equal(applied, true);
    assert.equal(dataset.bookReveal, undefined);
  });
}

for (const [from, to] of [["library", "split"], ["split", "library"], ["player", "library"]] as const) {
  test(`on the iPad the Shelf and a spread trade places at once (${from} to ${to})`, () => {
    const { root, dataset, finishers } = fakeRoot({ ipad: true });
    let applied = false;
    runShelfLayoutTransition(root, from, to, () => {
      applied = true;
    });
    assert.equal(applied, true);
    assert.equal(finishers.length, 0);
    assert.equal(dataset.shelfTransition, undefined);
  });
}

test("on the iPad hiding the shelf keeps its motion", () => {
  const { root, dataset, finishers } = fakeRoot({ ipad: true });
  runShelfLayoutTransition(root, "split", "player", () => {});
  assert.equal(dataset.shelfTransition, "split-player");
  assert.equal(finishers.length, 1);
});

function phoneRoot(options: Parameters<typeof fakeRoot>[0] = {}) {
  const fake = fakeRoot(options);
  const frames: FrameRequestCallback[] = [];
  const view = (fake.root.ownerDocument as unknown as { defaultView: Record<string, unknown> }).defaultView;
  view.requestAnimationFrame = (callback: FrameRequestCallback) => frames.push(callback);
  let time = performance.now();
  const frame = (interval = 16) => {
    time += interval;
    for (const callback of frames.splice(0)) callback(time);
  };
  return { ...fake, frame };
}

test("an iPhone book page is drawn at its starting offset and slides once frames come steadily", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { root, dataset, frame } = phoneRoot();
  let stepDuringUpdate: string | undefined;
  assert.equal(revealPhoneBookPage(() => {
    stepDuringUpdate = dataset.phoneStep;
  }, false, root), true);
  assert.equal(stepDuringUpdate, "open-hold");
  // The frame that drew the page came late; the slide waits for a steady one.
  frame(160);
  assert.equal(dataset.phoneStep, "open-hold");
  frame();
  assert.equal(dataset.phoneStep, "open");
  t.mock.timers.tick(320);
  assert.equal(dataset.phoneStep, undefined);
});

test("an iPhone book page gives its cover two frames, then slides without it; going back does not wait", () => {
  const opening = phoneRoot({ coverWaiting: () => true });
  revealPhoneBookPage(() => {}, false, opening.root);
  opening.frame();
  opening.frame();
  opening.frame();
  assert.equal(opening.dataset.phoneStep, "open-hold");
  opening.frame();
  assert.equal(opening.dataset.phoneStep, "open");

  const back = phoneRoot({ coverWaiting: () => true });
  revealPhoneBookPage(() => {}, true, back.root);
  back.frame();
  back.frame();
  assert.equal(back.dataset.phoneStep, "back");
});

test("a later open or back takes over from one still waiting", () => {
  const { root, dataset, frame } = phoneRoot();
  revealPhoneBookPage(() => {}, false, root);
  revealPhoneBookPage(() => {}, true, root);
  frame();
  frame();
  assert.equal(dataset.phoneStep, "back");
});

for (const [name, setup] of [
  ["on the iPad", () => phoneRoot({ ipad: true })],
  ["on the Duo", () => {
    const fake = phoneRoot();
    fake.dataset.foldAxis = "vertical";
    return fake;
  }],
  ["under reduced motion", () => phoneRoot({ reducedMotion: true })]
] as const) {
  test(`an iPhone page slide leaves the change to others ${name}`, () => {
    const { root, dataset } = setup();
    let applied = false;
    assert.equal(revealPhoneBookPage(() => {
      applied = true;
    }, false, root), false);
    assert.equal(applied, false);
    assert.equal(dataset.phoneStep, undefined);
  });
}

test("an iPad book page is drawn at its starting offset and slides once its cover is drawn", () => {
  let waiting = true;
  const { root, dataset, frame } = phoneRoot({ ipad: true, coverWaiting: () => waiting });
  let stepDuringUpdate: string | undefined;
  assert.equal(revealIpadBookPage(() => {
    stepDuringUpdate = dataset.ipadStep;
  }, false, root), true);
  assert.equal(stepDuringUpdate, "open-hold");
  frame();
  frame();
  assert.equal(dataset.ipadStep, "open-hold");
  waiting = false;
  frame();
  assert.equal(dataset.ipadStep, "open");
});

test("going back to the iPad's whole Shelf eases the Shelf in without waiting for a cover", () => {
  const { root, dataset, frame } = phoneRoot({ ipad: true, coverWaiting: () => true });
  revealIpadBookPage(() => {}, true, root);
  frame();
  frame();
  assert.equal(dataset.ipadStep, "back");
});

for (const [name, setup] of [
  ["on an iPhone", () => phoneRoot()],
  ["under reduced motion", () => phoneRoot({ ipad: true, reducedMotion: true })]
] as const) {
  test(`the iPad page slide leaves the change to others ${name}`, () => {
    const { root, dataset } = setup();
    let applied = false;
    assert.equal(revealIpadBookPage(() => {
      applied = true;
    }, false, root), false);
    assert.equal(applied, false);
    assert.equal(dataset.ipadStep, undefined);
  });
}

function duoTabRoot(fold: Record<string, string>, options: Parameters<typeof fakeRoot>[0] = {}) {
  const fake = phoneRoot(options);
  Object.assign(fake.dataset, fold);
  return fake;
}

test("a tab change on the open Duo eases the arriving page in from the first frame", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { root, dataset } = duoTabRoot({ foldAxis: "vertical", foldPosture: "flat" });
  markDuoTabArrival(root);
  assert.equal(dataset.duoTab, "arrive");
  t.mock.timers.tick(320);
  assert.equal(dataset.duoTab, undefined);
});

test("a later tab change on the open Duo keeps the mark for its own ease", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { root, dataset } = duoTabRoot({ foldAxis: "vertical", foldPosture: "flat" });
  markDuoTabArrival(root);
  t.mock.timers.tick(200);
  markDuoTabArrival(root);
  t.mock.timers.tick(200);
  assert.equal(dataset.duoTab, "arrive");
  t.mock.timers.tick(100);
  assert.equal(dataset.duoTab, undefined);
});

for (const [name, fold, options] of [
  ["the Duo is closed", { foldAxis: "vertical", foldPosture: "closed" }, {}],
  ["the open Duo is held upright", { foldAxis: "horizontal", foldPosture: "flat" }, {}],
  ["the device does not fold", {}, {}],
  ["a posture change is already moving the spread", { foldAxis: "vertical", foldPosture: "flat", foldTransition: "view" }, {}],
  ["reduced motion is on", { foldAxis: "vertical", foldPosture: "flat" }, { reducedMotion: true }]
] as const) {
  test(`a tab change does not ease when ${name}`, () => {
    const { root, dataset } = duoTabRoot({ ...fold }, options);
    markDuoTabArrival(root);
    assert.equal(dataset.duoTab, undefined);
  });
}

test("on the iPad a book page slides over the full Shelf, named until the slide ends", async () => {
  const { root, dataset, finishers } = fakeRoot({ ipad: true });
  let applied = false;
  assert.equal(slideIpadBookPage(() => {
    applied = true;
  }, false, root), true);
  assert.equal(applied, true);
  assert.equal(dataset.ipadSheet, "open");
  slideIpadBookPage(() => {}, true, root);
  finishers[0]();
  await Promise.resolve();
  assert.equal(dataset.ipadSheet, "back");
  finishers[1]();
  await Promise.resolve();
  assert.equal(dataset.ipadSheet, undefined);
});

test("each iPad sheet starts past its own edge, shadow and all, and the page's bar travels as far as the page", () => {
  // Landscape: the column is 0-354 and the page 354-1180.
  const travel = ipadSheetTravel(1180, { right: 354 }, { left: 354 });
  assert.ok(travel.column > 354);
  assert.ok(travel.page > 1180 - 354);
  assert.equal(travel.column - 354, travel.page - (1180 - 354));
  // A narrower column and wider page, as in portrait.
  const portrait = ipadSheetTravel(820, { right: 300 }, { left: 300 });
  assert.equal(portrait.page - portrait.column, 520 - 300);
});

test("the body's ground on the iPad's page sheet spans the screen as the body's does, with its tiles at their own size", () => {
  const wash = "radial-gradient(at 20% 0%, rgba(184, 137, 58, 0.18), rgba(0, 0, 0, 0) 50%), radial-gradient(at 100% 100%, rgba(139, 46, 31, 0.12), rgba(0, 0, 0, 0) 55%), url(\"data:image/svg+xml;utf8,<svg width='180' height='180'></svg>\")";
  assert.deepEqual(ipadSheetGround(wash, 1180, 820, { left: 354, top: 0 }), {
    size: "1180px 820px, 1180px 820px, auto",
    position: "-354px 0px"
  });
  assert.deepEqual(ipadSheetGround("none", 820, 1180, null), { size: "auto", position: "0px 0px" });
});

test("the iPad's sheets are measured where the spread is laid out, carry the body's ground, and let go when the slide ends", async () => {
  const { root, finishers, style, layout } = fakeRoot({ ipad: true });
  layout.column = { right: 354 };
  layout.page = { left: 354 };
  // Opening, the spread exists only after the change.
  slideIpadBookPage(() => {
    layout.column = { right: 300 };
    layout.page = { left: 300 };
  }, false, root);
  const open = ipadSheetTravel(1180, { right: 300 }, { left: 300 });
  assert.equal(style.get("--ipad-sheet-column-travel"), `${open.column}px`);
  assert.equal(style.get("--ipad-sheet-page-travel"), `${open.page}px`);
  // The page's sheet carries the body's ground, placed where the page lands.
  assert.equal(style.get("--ipad-sheet-ground"), "rgb(23, 18, 15)");
  assert.equal(style.get("--ipad-sheet-ground-image"), "none");
  assert.equal(style.get("--ipad-sheet-ground-position"), "-300px 0px");
  finishers[0]();
  await Promise.resolve();
  assert.equal(style.size, 0);
  // Going back, it is measured before the change takes it away.
  slideIpadBookPage(() => {
    layout.column = null;
    layout.page = null;
  }, true, root);
  assert.equal(style.get("--ipad-sheet-page-travel"), `${ipadSheetTravel(1180, null, { left: 300 }).page}px`);
  finishers[1]();
  await Promise.resolve();
  assert.equal(style.size, 0);
});

test("an iPhone book page is pushed over the Shelf, measured where it is laid out, and lets go when the slide ends", async () => {
  const { root, dataset, finishers, style, layout } = fakeRoot();
  let sheetDuringUpdate: string | undefined;
  // Opening, the page exists only after the change.
  assert.equal(slidePhoneBookPage(() => {
    sheetDuringUpdate = dataset.phoneSheet;
    layout.page = { left: 0, top: 0, bottom: 260 } as { left: number };
  }, false, root), true);
  assert.equal(sheetDuringUpdate, "open");
  assert.equal(style.get("--phone-sheet-ground"), "rgb(23, 18, 15)");
  assert.equal(style.get("--phone-sheet-ground-position"), "0px 0px");
  assert.equal(style.get("--phone-sheet-reach"), "140px");
  finishers[0]();
  await Promise.resolve();
  assert.equal(dataset.phoneSheet, undefined);
  assert.equal(style.size, 0);
  // Going back, it is measured before the change takes it away.
  slidePhoneBookPage(() => {
    layout.page = null;
  }, true, root);
  assert.equal(dataset.phoneSheet, "back");
  assert.equal(style.get("--phone-sheet-reach"), "140px");
  finishers[1]();
  await Promise.resolve();
  assert.equal(style.size, 0);
});

test("the iPhone's page sheet runs from the page's foot to the screen's, and no further", () => {
  assert.equal(phoneSheetReach(402, { bottom: 260 }), 142);
  assert.equal(phoneSheetReach(874, { bottom: 874 }), 0);
  assert.equal(phoneSheetReach(874, { bottom: 900 }), 0);
  assert.equal(phoneSheetReach(874, null), 0);
});

test("an iPhone push waits for the page's cover, for a moment at most; going back does not wait", async () => {
  let waiting = true;
  const opening = fakeRoot({ coverWaiting: () => waiting });
  slidePhoneBookPage(() => {}, false, opening.root);
  let ready = false;
  void opening.updates[0].then(() => { ready = true; });
  await new Promise((resolve) => setTimeout(resolve, 40));
  assert.equal(ready, false);
  waiting = false;
  await new Promise((resolve) => setTimeout(resolve, 40));
  assert.equal(ready, true);

  const slow = fakeRoot({ coverWaiting: () => true });
  slidePhoneBookPage(() => {}, false, slow.root);
  const started = performance.now();
  await slow.updates[0];
  assert.ok(performance.now() - started < 400);

  const back = fakeRoot({ coverWaiting: () => true });
  slidePhoneBookPage(() => {}, true, back.root);
  let backReady = false;
  void back.updates[0].then(() => { backReady = true; });
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(backReady, true);
});

test("a later iPhone push keeps its direction when the first one ends", async () => {
  const { root, dataset, finishers } = fakeRoot();
  slidePhoneBookPage(() => {}, false, root);
  slidePhoneBookPage(() => {}, true, root);
  finishers[0]();
  await Promise.resolve();
  assert.equal(dataset.phoneSheet, "back");
});

for (const [name, setup] of [
  ["on the iPad", () => fakeRoot({ ipad: true })],
  ["on the Duo", () => {
    const fake = fakeRoot();
    fake.dataset.foldAxis = "vertical";
    return fake;
  }],
  ["under reduced motion", () => fakeRoot({ reducedMotion: true })],
  ["without view transitions", () => fakeRoot({ viewTransitions: false })]
] as const) {
  test(`an iPhone push leaves the change to the caller ${name}`, () => {
    const { root, dataset } = setup();
    let applied = false;
    assert.equal(slidePhoneBookPage(() => {
      applied = true;
    }, false, root), false);
    assert.equal(applied, false);
    assert.equal(dataset.phoneSheet, undefined);
  });
}

for (const [name, options] of [
  ["not on the iPad", { ipad: false }],
  ["under reduced motion", { ipad: true, reducedMotion: true }],
  ["without view transitions", { ipad: true, viewTransitions: false }]
] as const) {
  test(`a book page does not slide ${name}, and leaves the change to the caller`, () => {
    const { root, dataset } = fakeRoot(options);
    let applied = false;
    assert.equal(slideIpadBookPage(() => {
      applied = true;
    }, false, root), false);
    assert.equal(applied, false);
    assert.equal(dataset.ipadSheet, undefined);
  });
}

test("back on the unfolded Duo lays the Shelf out under the page, which leaves toward the rail, then lets go", async () => {
  const { root, dataset, finishers, style, layout } = duoRoot({ foldAxis: "vertical", foldPosture: "flat" });
  layout.page = { left: 520 };
  let sheetDuringUpdate: string | undefined;
  assert.equal(slideDuoBookPageAway(() => {
    sheetDuringUpdate = dataset.duoSheet;
    layout.page = null;
  }, root), true);
  // Measured before the change takes the page away.
  assert.equal(sheetDuringUpdate, "back");
  assert.equal(style.get("--duo-sheet-travel"), `${ipadSheetTravel(1180, null, { left: 520 }).page}px`);
  assert.equal(style.get("--duo-sheet-ground-position"), "-520px 0px");
  finishers[0]();
  await Promise.resolve();
  assert.equal(dataset.duoSheet, undefined);
  assert.equal(style.size, 0);
});

for (const [name, fold, options] of [
  ["on the cover screen", { foldAxis: "vertical", foldPosture: "closed" }, {}],
  ["held upright", { foldAxis: "horizontal", foldPosture: "flat" }, {}],
  ["while the posture is changing", { foldAxis: "vertical", foldPosture: "flat", foldTransition: "view" }, {}],
  ["under reduced motion", { foldAxis: "vertical", foldPosture: "flat" }, { reducedMotion: true }],
  ["without view transitions", { foldAxis: "vertical", foldPosture: "flat" }, { viewTransitions: false }]
] as const) {
  test(`a Duo book page does not slide away ${name}, and leaves the change to the caller`, () => {
    const { root, dataset, layout } = duoRoot(fold, options);
    layout.page = { left: 520 };
    let applied = false;
    assert.equal(slideDuoBookPageAway(() => {
      applied = true;
    }, root), false);
    assert.equal(applied, false);
    assert.equal(dataset.duoSheet, undefined);
  });
}
