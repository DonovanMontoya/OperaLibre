import { flushSync } from "react-dom";
import type { ShelfLayout } from "./shelfSort";

type ShelfViewTransition = { finished: Promise<unknown> };
type ViewTransitionDocument = Document & {
  startViewTransition?: (update: () => void | Promise<void>) => ShelfViewTransition;
};

let activeShelfTransition: ShelfViewTransition | null = null;

/**
 * Runs a Shelf layout change as one motion: the page being put away turns or
 * slides out of the spread while the other sweeps across it. The direction is
 * published as `data-shelf-transition` for the stylesheet.
 *
 * The change applies immediately, with no motion, when reduced motion is on,
 * when WebKit has no view transitions, or when the spread is not the page on
 * screen, where the animation would play over an unrelated tab change. That
 * includes the full-screen reader: rotating an open Duo changes the spread
 * behind it, and the animated halves would be drawn over the book.
 *
 * On the iPad the Shelf and a spread trade places as a cut, as every other
 * page and tab change there does. Both carry the library, so a slide or blend
 * showed two copies of it, and fading one out before the other came in left
 * empty frames under the tab bar, which UIKit has already switched.
 */
export function runShelfLayoutTransition(
  root: HTMLElement,
  from: ShelfLayout,
  to: ShelfLayout,
  update: () => void
): void {
  const document = root.ownerDocument as ViewTransitionDocument | null;
  const view = document?.defaultView;
  const shouldAnimate = !!document?.startViewTransition
    && !!view
    && root.classList.contains("platform-ios")
    && !view.matchMedia("(prefers-reduced-motion: reduce)").matches
    && !!document.querySelector(".native-shell:is(.tab-shelf, .tab-reading)")
    && !document.querySelector(".epub-reader.immersive")
    && !((from === "library" || to === "library") && document.querySelector(".native-shell.device-ipad"));
  if (!shouldAnimate) {
    update();
    return;
  }

  root.dataset.shelfTransition = `${from}-${to}`;
  // React would otherwise commit after WebKit takes the new snapshot, and the
  // spread would jump to its new layout once the animation had finished.
  const transition = document.startViewTransition(async () => {
    flushSync(update);
    await largeCoverDrawn(document);
  });
  activeShelfTransition = transition;
  const cleanUp = () => {
    // A second change started mid-flight owns the attribute now.
    if (activeShelfTransition !== transition) return;
    activeShelfTransition = null;
    delete root.dataset.shelfTransition;
  };
  void transition.finished.then(cleanUp, cleanUp);
}

let bookRevealTimer: ReturnType<typeof setTimeout> | null = null;

/**
 * Opens a book page beside the open Duo's Shelf, or goes back from one. The
 * Shelf takes its new layout in a single frame, with no transitions of its
 * own, so two layouts are never drawn over each other, and the arriving page
 * eases into place: the book page opening (with the Shelf's rebuilt contents
 * beside it), or the Shelf's contents coming back. `data-book-reveal` (`open`, `back`) is set with the change, so
 * the arriving page is drawn in the new layout's first frame, dimmed and a
 * few points short of its place. Nothing waits for the cover, which arrives
 * in place on the page's own ground.
 *
 * Elsewhere, under reduced motion, or while a posture change is moving the
 * spread, the page appears at once.
 */
export function revealDuoBookPage(update: () => void, back = false, root: HTMLElement = document.documentElement): void {
  const document = root.ownerDocument;
  const view = document?.defaultView;
  const shouldAnimate = !!view
    && root.classList.contains("platform-ios")
    && !!root.dataset.foldAxis
    && root.dataset.foldPosture !== "closed"
    && !root.dataset.foldTransition
    && !view.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (bookRevealTimer !== null) clearTimeout(bookRevealTimer);
  bookRevealTimer = null;
  delete root.dataset.bookReveal;
  if (!shouldAnimate) {
    update();
    return;
  }
  root.dataset.bookReveal = back ? "back" : "open";
  // Committed now, so the eased page is in the new layout's first frame.
  flushSync(update);
  // Kept only as long as the ease, so a later posture or tab change does
  // not match the rules again and replay them.
  bookRevealTimer = setTimeout(() => {
    bookRevealTimer = null;
    delete root.dataset.bookReveal;
  }, 300);
}

let duoTabTimer: ReturnType<typeof setTimeout> | null = null;

/**
 * Marks a tab change on the open Duo. Shelf and Listening lay the left page
 * out differently, so it takes its new layout in one frame, like the page
 * being switched to, and the contents of Listening and Settings ease their
 * last few points in. Called after React commits the tab and before the
 * frame is painted. The Shelf arrives as it is: it draws too slowly for an
 * ease to start with the change, and one held back until it had drawn left
 * it dim after the rail's mini player was already at full strength.
 */
export function markDuoTabArrival(root: HTMLElement = document.documentElement): void {
  const view = root.ownerDocument?.defaultView;
  if (duoTabTimer !== null) clearTimeout(duoTabTimer);
  duoTabTimer = null;
  delete root.dataset.duoTab;
  const applies = !!view
    && root.classList.contains("platform-ios")
    && root.dataset.foldAxis === "vertical"
    && root.dataset.foldPosture !== "closed"
    && !root.dataset.foldTransition
    && !view.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!applies) return;
  root.dataset.duoTab = "arrive";
  // Kept only as long as the ease, so a later posture change does not
  // match the rules again and replay them.
  duoTabTimer = setTimeout(() => {
    duoTabTimer = null;
    delete root.dataset.duoTab;
  }, 300);
}

let phoneStepTimer: ReturnType<typeof setTimeout> | null = null;

/**
 * Opens a book page from an iPhone's Shelf, or goes back from one, with the
 * arriving page sliding its last few points into place. Drawing the book
 * page holds the main thread for longer than the slide, so a transition
 * started with the change was nearly over by its first frame and read as a
 * cut. `data-phone-step` holds the arriving page at its starting offset
 * (`open-hold`, `back-hold`) until frames come steadily again, then runs the
 * slide (`open`, `back`). A book page gives its cover two more frames; art
 * that is slower arrives in place on the page's ground after the slide has
 * begun, which reads better than a page parked off its place. Returns false,
 * without applying the update, where it does not apply: not an iPhone, or
 * reduced motion.
 */
export function revealPhoneBookPage(update: () => void, back = false, root: HTMLElement = document.documentElement): boolean {
  const document = root.ownerDocument;
  const view = document?.defaultView;
  const applies = !!view
    && root.classList.contains("platform-ios")
    && !root.classList.contains("side-rail")
    && !root.dataset.foldAxis
    && !root.dataset.foldPosture
    && !document.querySelector(".native-shell.device-ipad")
    && !view.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!applies) return false;
  if (phoneStepTimer !== null) clearTimeout(phoneStepTimer);
  phoneStepTimer = null;
  const hold = back ? "back-hold" : "open-hold";
  root.dataset.phoneStep = hold;
  update();
  const until = performance.now() + 150;
  let frames = 0;
  let last = performance.now();
  const step = (time: number) => {
    const interval = time - last;
    last = time;
    frames += 1;
    // A later open or back owns the attribute now.
    if (root.dataset.phoneStep !== hold) return;
    const settling = frames < 2 || interval >= 25 || (!back && frames < 4 && coverWaiting(document));
    if (settling && performance.now() < until) {
      view.requestAnimationFrame(step);
      return;
    }
    root.dataset.phoneStep = back ? "back" : "open";
    phoneStepTimer = setTimeout(() => {
      phoneStepTimer = null;
      delete root.dataset.phoneStep;
    }, 300);
  };
  view.requestAnimationFrame(step);
  return true;
}

let activePhoneSheet: ShelfViewTransition | null = null;

/**
 * Opens a book page from an iPhone's Shelf, or goes back from one, as a push:
 * the page slides in whole from the trailing edge over the Shelf, which dims
 * and gives way a little toward the leading edge, and Back is the same
 * motion reversed. Nothing is changed in place where it can be seen, so no
 * part of the page arrives ahead of the rest. The mini player stays above
 * both, beside the tab bar. `data-phone-sheet` (`open`, `back`) names the
 * direction for the stylesheet, `--phone-sheet-reach` how far below the
 * page's box the sheet runs to the screen's foot, and the
 * `--phone-sheet-ground` properties the body's ground for the page
 * (ipadSheetGround).
 *
 * Opening, the change waits for the page's cover, with the Shelf held on
 * screen, so the page never slides in with an empty frame. Returns false,
 * without applying the update, where it does not apply: not an iPhone,
 * reduced motion, or no view transitions.
 */
export function slidePhoneBookPage(update: () => void, back = false, root: HTMLElement = document.documentElement): boolean {
  const document = root.ownerDocument as ViewTransitionDocument | null;
  const view = document?.defaultView;
  const applies = !!document?.startViewTransition
    && !!view
    && root.classList.contains("platform-ios")
    && !root.classList.contains("side-rail")
    && !root.dataset.foldAxis
    && !root.dataset.foldPosture
    && !document.querySelector(".native-shell.device-ipad")
    && !view.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!applies) return false;
  // Measured where the page is laid out: before the change going back,
  // after it opening.
  const measure = () => {
    const page = document.querySelector(".native-shell.library-book-open > .player-pane")?.getBoundingClientRect() ?? null;
    const body = view.getComputedStyle(document.body);
    const ground = ipadSheetGround(body.backgroundImage, view.innerWidth, view.innerHeight, page);
    root.style.setProperty("--phone-sheet-reach", `${phoneSheetReach(view.innerHeight, page)}px`);
    root.style.setProperty("--phone-sheet-ground", body.backgroundColor);
    root.style.setProperty("--phone-sheet-ground-image", body.backgroundImage);
    root.style.setProperty("--phone-sheet-ground-size", ground.size);
    root.style.setProperty("--phone-sheet-ground-position", ground.position);
  };
  if (phoneStepTimer !== null) clearTimeout(phoneStepTimer);
  phoneStepTimer = null;
  delete root.dataset.phoneStep;
  root.dataset.phoneSheet = back ? "back" : "open";
  if (back) measure();
  const transition = document.startViewTransition(async () => {
    flushSync(update);
    if (back) return;
    measure();
    await largeCoverDrawn(document);
  });
  activePhoneSheet = transition;
  const cleanUp = () => {
    // A second change started mid-flight owns the attribute now.
    if (activePhoneSheet !== transition) return;
    activePhoneSheet = null;
    delete root.dataset.phoneSheet;
    for (const name of ["reach", "ground", "ground-image", "ground-size", "ground-position"]) {
      root.style.removeProperty(`--phone-sheet-${name}`);
    }
  };
  void transition.finished.then(cleanUp, cleanUp);
  return true;
}

/** How far the iPhone's page sheet runs below the page's box to the screen's foot. */
export function phoneSheetReach(viewHeight: number, page: { bottom: number } | null) {
  return Math.max(0, viewHeight - (page?.bottom ?? viewHeight));
}

let ipadStepTimer: ReturnType<typeof setTimeout> | null = null;

/**
 * Opens a book page on the iPad beside the Shelf's column, or goes back from
 * one to the full Shelf where it cannot slide (slideIpadBookPage). The
 * layout changes in one frame, as every other iPad change does; then only
 * what arrives moves: the book page's contents, or the full Shelf's, ease
 * their last few points into place. The Shelf column beside a book page
 * never moves. As on the iPhone
 * (revealPhoneBookPage), `data-ipad-step` holds the arriving contents at
 * their starting offset (`open-hold`, `back-hold`) until frames come
 * steadily again and a book page's cover is drawn, then runs the slide
 * (`open`, `back`). Returns false, without applying the update, where it
 * does not apply: not the iPad, or reduced motion.
 */
export function revealIpadBookPage(update: () => void, back = false, root: HTMLElement = document.documentElement): boolean {
  const document = root.ownerDocument;
  const view = document?.defaultView;
  const applies = !!view
    && root.classList.contains("platform-ios")
    && !!document.querySelector(".native-shell.device-ipad")
    && !view.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!applies) return false;
  if (ipadStepTimer !== null) clearTimeout(ipadStepTimer);
  ipadStepTimer = null;
  const hold = back ? "back-hold" : "open-hold";
  root.dataset.ipadStep = hold;
  update();
  const until = performance.now() + 150;
  let frames = 0;
  let last = performance.now();
  const step = (time: number) => {
    const interval = time - last;
    last = time;
    frames += 1;
    // A later open or back owns the attribute now.
    if (root.dataset.ipadStep !== hold) return;
    const settling = frames < 2 || interval >= 25 || (!back && coverWaiting(document));
    if (settling && performance.now() < until) {
      view.requestAnimationFrame(step);
      return;
    }
    root.dataset.ipadStep = back ? "back" : "open";
    ipadStepTimer = setTimeout(() => {
      ipadStepTimer = null;
      delete root.dataset.ipadStep;
    }, 300);
  };
  view.requestAnimationFrame(step);
  return true;
}

let activeIpadSheet: ShelfViewTransition | null = null;

// Past the screen's edge as well, so a sheet's shadow starts off screen.
const IPAD_SHEET_SHADOW_ROOM = 48;

/**
 * How far each of the iPad's two sheets travels (slideIpadBookPage): the
 * Shelf's column from off the leading edge, and the book page from off the
 * trailing edge. The page's Now Playing bar travels as far as the page, so it
 * moves with it.
 */
export function ipadSheetTravel(viewWidth: number, column: { right: number } | null, page: { left: number } | null) {
  return {
    column: Math.max(0, column?.right ?? 0) + IPAD_SHEET_SHADOW_ROOM,
    page: Math.max(0, viewWidth - (page?.left ?? viewWidth)) + IPAD_SHEET_SHADOW_ROOM
  };
}

/**
 * Where the body's ground falls on the iPad's page sheet. The body's
 * background is fixed to the screen, so its gradients span the screen and
 * its tiles start at the screen's corner; on the sheet they are sized to the
 * screen and shifted by the page's own place, so the sheet matches the body
 * where it lands. Images that tile keep their own size.
 */
export function ipadSheetGround(image: string, viewWidth: number, viewHeight: number, page: { left: number; top: number } | null) {
  const layers: string[] = [];
  let depth = 0;
  let start = 0;
  for (let index = 0; index <= image.length; index++) {
    const char = image[index];
    if (char === "(") depth++;
    else if (char === ")") depth--;
    else if (index === image.length || (char === "," && depth === 0)) {
      layers.push(image.slice(start, index).trim());
      start = index + 1;
    }
  }
  return {
    size: layers.map((layer) => layer.startsWith("url(") || layer === "none" ? "auto" : `${viewWidth}px ${viewHeight}px`).join(", "),
    position: `${-(page?.left ?? 0)}px ${-(page?.top ?? 0)}px`
  };
}

/**
 * Opens a book page from the iPad's full Shelf, or goes back from one to it.
 * The two screens lay the Shelf out differently (a wide grid, or a column
 * beside the page), so neither is changed into the other where it can be
 * seen: the page slides in whole from the trailing edge while the column
 * slides in from the leading edge, until together they cover the full Shelf,
 * which stays as it was underneath. Going back, the full Shelf is laid out
 * under them from the first frame and they leave to their edges.
 * `data-ipad-sheet` (`open`, `back`) names the direction for the stylesheet,
 * `--ipad-sheet-column-travel` and `--ipad-sheet-page-travel` how far each
 * sheet moves, and the `--ipad-sheet-ground` properties the body's ground
 * for the page's sheet (ipadSheetGround).
 *
 * The update runs without waiting for the cover: frames held while WebKit
 * waits on the update drew the page half-built. Returns false, without
 * applying the update, where it does not apply: not the iPad, reduced
 * motion, or no view transitions.
 */
export function slideIpadBookPage(update: () => void, back = false, root: HTMLElement = document.documentElement): boolean {
  const document = root.ownerDocument as ViewTransitionDocument | null;
  const view = document?.defaultView;
  const applies = !!document?.startViewTransition
    && !!view
    && root.classList.contains("platform-ios")
    && !!document.querySelector(".native-shell.device-ipad")
    && !view.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!applies) return false;
  // Measured where the spread is laid out: before the change going back,
  // after it opening.
  const measure = () => {
    const rect = (selector: string) => document.querySelector(selector)?.getBoundingClientRect() ?? null;
    const page = rect(".native-shell.device-ipad > .player-pane");
    const travel = ipadSheetTravel(view.innerWidth, rect(".native-shell.device-ipad > .library-pane"), page);
    root.style.setProperty("--ipad-sheet-column-travel", `${travel.column}px`);
    root.style.setProperty("--ipad-sheet-page-travel", `${travel.page}px`);
    // Where the page is see-through, the body shows once the sheets land.
    const body = view.getComputedStyle(document.body);
    const ground = ipadSheetGround(body.backgroundImage, view.innerWidth, view.innerHeight, page);
    root.style.setProperty("--ipad-sheet-ground", body.backgroundColor);
    root.style.setProperty("--ipad-sheet-ground-image", body.backgroundImage);
    root.style.setProperty("--ipad-sheet-ground-size", ground.size);
    root.style.setProperty("--ipad-sheet-ground-position", ground.position);
  };
  root.dataset.ipadSheet = back ? "back" : "open";
  if (back) measure();
  const transition = document.startViewTransition(() => {
    flushSync(update);
    if (!back) measure();
  });
  activeIpadSheet = transition;
  const cleanUp = () => {
    // A second change started mid-flight owns the attribute now.
    if (activeIpadSheet !== transition) return;
    activeIpadSheet = null;
    delete root.dataset.ipadSheet;
    root.style.removeProperty("--ipad-sheet-column-travel");
    root.style.removeProperty("--ipad-sheet-page-travel");
    for (const name of ["ground", "ground-image", "ground-size", "ground-position"]) {
      root.style.removeProperty(`--ipad-sheet-${name}`);
    }
  };
  void transition.finished.then(cleanUp, cleanUp);
  return true;
}

let activeDuoSheet: ShelfViewTransition | null = null;

/**
 * Goes back from a book page beside the open Duo's Shelf. Easing the Shelf's
 * own right-leaf parts in read as a cut, because the page went in one frame.
 * Instead, as on the iPad (slideIpadBookPage), the Shelf is laid out under the
 * page from the first frame and the page leaves whole toward the rail, with
 * the book's highlight in the list fading on the same curve. `data-duo-sheet`
 * names the change for the stylesheet, `--duo-sheet-travel` how far the page
 * moves, and the `--duo-sheet-ground` properties the body's ground for the
 * page (ipadSheetGround). Returns false, without applying the update, where
 * it does not apply: not the unfolded Duo, a posture change in flight,
 * reduced motion, or no view transitions.
 */
export function slideDuoBookPageAway(update: () => void, root: HTMLElement = document.documentElement): boolean {
  const document = root.ownerDocument as ViewTransitionDocument | null;
  const view = document?.defaultView;
  const applies = !!document?.startViewTransition
    && !!view
    && root.classList.contains("platform-ios")
    && root.dataset.foldAxis === "vertical"
    && root.dataset.foldPosture !== "closed"
    && !root.dataset.foldTransition
    && !view.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!applies) return false;
  const page = document.querySelector(".native-shell.tab-shelf.library-book-open > .player-pane")?.getBoundingClientRect() ?? null;
  if (!page) return false;
  const body = view.getComputedStyle(document.body);
  const ground = ipadSheetGround(body.backgroundImage, view.innerWidth, view.innerHeight, page);
  root.style.setProperty("--duo-sheet-travel", `${ipadSheetTravel(view.innerWidth, null, page).page}px`);
  root.style.setProperty("--duo-sheet-ground", body.backgroundColor);
  root.style.setProperty("--duo-sheet-ground-image", body.backgroundImage);
  root.style.setProperty("--duo-sheet-ground-size", ground.size);
  root.style.setProperty("--duo-sheet-ground-position", ground.position);
  root.dataset.duoSheet = "back";
  const transition = document.startViewTransition(() => flushSync(update));
  activeDuoSheet = transition;
  const cleanUp = () => {
    // A second change started mid-flight owns the attribute now.
    if (activeDuoSheet !== transition) return;
    activeDuoSheet = null;
    delete root.dataset.duoSheet;
    for (const name of ["travel", "ground", "ground-image", "ground-size", "ground-position"]) {
      root.style.removeProperty(`--duo-sheet-${name}`);
    }
  };
  void transition.finished.then(cleanUp, cleanUp);
  return true;
}

function coverWaiting(document: Pick<Document, "querySelector">) {
  return !!document.querySelector(
    ".native-shell .player-pane .large-cover:is(.cover-art-pending, .cover-art-frame:not(.is-loaded))"
  );
}

// The book page that opens with the spread finds its cover a moment later.
// Captured before then, the arriving page carries an empty frame that fills
// in once the motion has ended. A slow cover is not worth holding the screen
// for: after a moment the spread moves anyway.
function largeCoverDrawn(document: Pick<Document, "querySelector">): Promise<void> {
  const until = performance.now() + 250;
  return new Promise((resolve) => {
    const check = () => {
      if (!coverWaiting(document) || performance.now() >= until) resolve();
      // Frames are held while the transition waits, so poll on timers.
      else setTimeout(check, 16);
    };
    check();
  });
}
