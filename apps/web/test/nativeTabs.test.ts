import assert from "node:assert/strict";
import { startTransition } from "react";
import test from "node:test";
import * as nativeTabs from "../src/nativeTabs.ts";
import type { NativeTab } from "../src/nativeTabs.ts";
import * as shelfOnScreen from "../src/shelfOnScreen.ts";
import type { ShelfLayout } from "../src/shelfSort.ts";
import { loadHook } from "./hookHarness.ts";

type PlayerView = "now" | "details" | "chapters";
const { computedHexColor, nativeTabItems, fullShelfMustYield, longHexColor, nativeTabSelection, opaqueRgbHex, spreadTab } = nativeTabs;

test("minified screen tones still reach UIKit as six-digit hex", () => {
  assert.equal(longHexColor(" #f1e7d0 "), "#f1e7d0");
  assert.equal(longHexColor("#fff"), "#ffffff");
  assert.equal(longHexColor("#000"), "#000000");
  assert.equal(longHexColor("rgb(0, 0, 0)"), undefined);
  assert.equal(longHexColor(""), undefined);
});

test("a page's computed ground reaches UIKit only when it is opaque", () => {
  assert.equal(opaqueRgbHex("rgb(241, 231, 208)"), "#f1e7d0");
  assert.equal(opaqueRgbHex("rgba(23, 18, 15, 1)"), "#17120f");
  assert.equal(opaqueRgbHex("rgb(0 0 0)"), "#000000");
  assert.equal(opaqueRgbHex("rgba(0, 0, 0, 0)"), undefined);
  assert.equal(opaqueRgbHex("rgba(241, 231, 208, 0.5)"), undefined);
  assert.equal(opaqueRgbHex("transparent"), undefined);
  // The launch word's ink is translucent and keeps its alpha.
  assert.equal(computedHexColor("rgba(26, 20, 16, 0.3)"), "#1a14104d");
  assert.equal(computedHexColor("rgb(243 234 216 / 30%)"), "#f3ead84d");
});

test("native tabs keep Administration inside Settings and never need More", () => {
  for (const games of [false, true]) {
    for (const ledger of [false, true]) {
      const tabs = nativeTabItems(games, ledger, 0);
      assert.ok(tabs.length <= 5);
      assert.equal(tabs.some((tab) => tab.id === "admin"), false);
      assert.equal(tabs.at(-1)?.id, "settings");
      assert.equal(nativeTabSelection("admin", tabs), "settings");
      assert.equal(nativeTabSelection("games", tabs), games ? "games" : "shelf");
      assert.equal(nativeTabSelection("ledger", tabs), ledger ? "ledger" : "shelf");
    }
  }
  assert.deepEqual(nativeTabItems(true, true, 0).map((tab) => tab.id),
    ["shelf", "reading", "games", "ledger", "settings"]);
});

test("Shelf carries connection alerts and clears the badge after recovery", () => {
  assert.equal(nativeTabItems(false, false, 3)[0].badge, "3");
  assert.equal(nativeTabItems(false, false, 0)[0].badge, undefined);
});

test("on the iPad spread, Shelf is the collection alone and Reading is the spread", () => {
  // A book opened from the collection uses the shelf route but shows beside it.
  assert.equal(spreadTab("shelf", true, "split"), "reading");
  assert.equal(spreadTab("shelf", true, "player"), "reading");
  assert.equal(spreadTab("reading", true, "library"), "shelf");
  assert.equal(spreadTab("shelf", true, "library"), "shelf");
  assert.equal(spreadTab("games", true, "library"), "games");
});

test("without the spread, each route is its own tab", () => {
  assert.equal(spreadTab("shelf", false, "split"), "shelf");
  assert.equal(spreadTab("reading", false, "split"), "reading");
});

test("the full shelf gives way to anything shown on the player page", () => {
  // Playing from the shelf and opening a companion set the route without going through the tab bar.
  assert.equal(fullShelfMustYield("reading", "now", "library"), true);
  assert.equal(fullShelfMustYield("shelf", "details", "library"), true);
  assert.equal(fullShelfMustYield("shelf", "now", "library"), false);
  assert.equal(fullShelfMustYield("reading", "now", "split"), false);
  assert.equal(fullShelfMustYield("reading", "now", "player"), false);
});

test("tapping Shelf scrolls the library pane to the top only when its list is already showing", () => {
  const cases: Array<{ name: string; tapped: NativeTab; tab: NativeTab; spread: boolean; layout: ShelfLayout; view: PlayerView; scrolls: boolean }> = [
    { name: "list showing", tapped: "shelf", tab: "shelf", spread: false, layout: "split", view: "now", scrolls: true },
    // The first tap closes an open book; arriving from another tab keeps the place.
    { name: "book open", tapped: "shelf", tab: "shelf", spread: false, layout: "split", view: "details", scrolls: false },
    { name: "from Reading", tapped: "shelf", tab: "reading", spread: false, layout: "split", view: "now", scrolls: false },
    { name: "other tab", tapped: "settings", tab: "shelf", spread: false, layout: "split", view: "now", scrolls: false },
    // On the iPad spread, Shelf is showing only as the collection alone.
    { name: "spread collection", tapped: "shelf", tab: "reading", spread: true, layout: "library", view: "now", scrolls: true },
    { name: "spread with player", tapped: "shelf", tab: "shelf", spread: true, layout: "split", view: "now", scrolls: false }
  ];
  for (const { name, tapped, tab, spread, layout, view, scrolls } of cases) {
    const scrolled: unknown[] = [];
    const libraryPaneRef = { current: { scrollTo: (options: unknown) => scrolled.push(options) } };
    const { openNativeTab } = loadHook("usePlayerNavigation", {
      "react": { startTransition, useRef: (value: unknown) => ({ current: value }), useState: (value: unknown) => [value, () => {}], useLayoutEffect: () => {} },
      "react-dom": { flushSync: (update: () => void) => update() },
      "./native": { haptic: () => {} },
      "./nativeNavigation": { isLeftEdgeBackSwipe: () => false },
      "./nativeTabs": nativeTabs,
      "./shelfOnScreen": shelfOnScreen,
      "./gamePreferences": { writeGamesEnabled: () => {} },
      "./shelfTransition": { revealDuoBookPage: (update: () => void) => update(), revealIpadBookPage: () => false, revealPhoneBookPage: () => false, slideDuoBookPageAway: () => false, slideIpadBookPage: () => false, slidePhoneBookPage: () => false }
    })({
      changeShelfLayout: (_next: string, _animate: boolean, update?: () => void) => update?.(),
      gamesEnabled: true,
      libraryPaneRef,
      librarySource: "local",
      native: true,
      nativePlayerView: view,
      nativeTab: tab,
      playerPaneRef: { current: null },
      setNativePlayerView: () => {},
      setNativeTab: () => {},
      setSelectedBookId: () => {},
      shelfLayout: layout,
      shelfSpread: spread
    });
    openNativeTab(tapped);
    assert.deepEqual(scrolled, scrolls ? [{ top: 0, behavior: "smooth" }] : [], name);
  }
});

test("Back from a book page restores the list only after the details trip that left it, and returns to the tab it was opened from", () => {
  // Refs persist and the layout effect reruns on changed dependencies, as in React.
  const refs: { current: unknown }[] = [];
  let slot = 0;
  let lastDeps: unknown[] | null = null;
  const usePlayerNavigation = loadHook("usePlayerNavigation", {
    "react": {
      useRef: (value: unknown) => refs[slot++] ??= { current: value },
      useState: (value: unknown) => {
        const state = refs[slot++] ??= { current: value };
        return [state.current, (next: unknown) => { state.current = next; }];
      },
      useLayoutEffect: (effect: () => void, deps: unknown[]) => {
        if (lastDeps && deps.every((dep, index) => dep === lastDeps![index])) return;
        lastDeps = deps;
        effect();
      }
    },
    "react-dom": { flushSync: (update: () => void) => update() },
    "./native": { haptic: () => {} },
    "./nativeNavigation": { isLeftEdgeBackSwipe: () => false },
    "./nativeTabs": nativeTabs,
    "./shelfOnScreen": shelfOnScreen,
    "./gamePreferences": { writeGamesEnabled: () => {} },
    "./shelfTransition": { revealDuoBookPage: (update: () => void) => update(), revealIpadBookPage: () => false, revealPhoneBookPage: () => false, slideDuoBookPageAway: () => false, slideIpadBookPage: () => false, slidePhoneBookPage: () => false }
  });
  const shelf = { scrollTop: 0, scrollTo: () => {} };
  const libraryPaneRef = { current: shelf };
  let tab: NativeTab = "shelf";
  let view: PlayerView = "now";
  const render = () => {
    slot = 0;
    return usePlayerNavigation({
      books: [],
      changeShelfLayout: (_next: string, _animate: boolean, update?: () => void) => update?.(),
      gamesEnabled: true,
      libraryPaneRef,
      librarySource: "local",
      native: true,
      nativePlayerView: view,
      nativeTab: tab,
      playbackBook: null,
      playerPaneRef: { current: null },
      setChaptersOpen: () => {},
      setNativePlayerView: (next: PlayerView) => { view = next; },
      setNativeTab: (next: NativeTab) => { tab = next; },
      setSelectedBookId: () => {},
      setShowChapterJumpTop: () => {},
      shelfLayout: "split",
      shelfSpread: false
    });
  };

  shelf.scrollTop = 900;
  render().openBookDetails("first");
  render();
  // The details layout can clamp the hidden shelf's position.
  shelf.scrollTop = 0;
  render().returnToLibrary();
  render();
  assert.equal(shelf.scrollTop, 900);

  // Leaving details for Listening ends that trip; a details page opened later
  // from Listening goes back to Listening, with the list where it was left.
  render().openBookDetails("first");
  render();
  render().openNativeTab("reading");
  render();
  shelf.scrollTop = 120;
  render().openBookDetails("second");
  render();
  assert.equal(render().bookPageFromListening, true);
  shelf.scrollTop = 0;
  render().returnToLibrary();
  render();
  assert.equal(tab, "reading");
  assert.equal(view, "now");
  assert.equal(shelf.scrollTop, 120);

  // A page opened from the Shelf afterwards goes back to the Shelf.
  render().openNativeTab("shelf");
  render();
  render().openBookDetails("first");
  render();
  assert.equal(render().bookPageFromListening, false);
  render().returnToLibrary();
  render();
  assert.equal(tab, "shelf");
});

test("Back to Library on the iPad spread gives back the whole Shelf, not the browsed book as a player", () => {
  const usePlayerNavigation = loadHook("usePlayerNavigation", {
    "react": { useRef: (value: unknown) => ({ current: value }), useState: (value: unknown) => [value, () => {}], useLayoutEffect: () => {} },
    "react-dom": { flushSync: (update: () => void) => update() },
    "./native": { haptic: () => {} },
    "./nativeNavigation": { isLeftEdgeBackSwipe: () => false },
    "./nativeTabs": nativeTabs,
    "./shelfOnScreen": shelfOnScreen,
    "./gamePreferences": { writeGamesEnabled: () => {} },
    "./shelfTransition": { revealDuoBookPage: (update: () => void) => update(), revealIpadBookPage: () => false, revealPhoneBookPage: () => false, slideDuoBookPageAway: () => false, slideIpadBookPage: () => false, slidePhoneBookPage: () => false }
  });
  let layout = "split";
  let tab: NativeTab = "shelf";
  let view: PlayerView = "details";
  usePlayerNavigation({
    books: [],
    changeShelfLayout: (next: string, _animate: boolean, update?: () => void) => { layout = next; update?.(); },
    gamesEnabled: true,
    libraryPaneRef: { current: null },
    librarySource: "local",
    native: true,
    nativePlayerView: view,
    nativeTab: tab,
    playbackBook: null,
    playerPaneRef: { current: null },
    setChaptersOpen: () => {},
    setNativePlayerView: (next: PlayerView) => { view = next; },
    setNativeTab: (next: NativeTab) => { tab = next; },
    setSelectedBookId: () => {},
    setShowChapterJumpTop: () => {},
    shelfLayout: "split",
    shelfSpread: true
  }).returnToLibrary();
  assert.equal(layout, "library");
  assert.equal(tab, "shelf");
  assert.equal(view, "now");
  assert.equal(nativeTabs.spreadTab(tab as nativeTabs.NativeTab, true, layout as "library"), "shelf");
});
