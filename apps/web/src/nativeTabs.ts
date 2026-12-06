import type { AppearanceMode } from "./appearance";
import type { ShelfLayout } from "./shelfSort";

export type NativeTab = "shelf" | "reading" | "games" | "ledger" | "admin" | "settings";
/** A book store group in Settings that another screen can send the listener to. */
export type StoreSettingsTarget = "audible" | "libro";
type NativeTabItem = { id: NativeTab; title: string; symbol: string; badge?: string };
export type NativeTabsState = {
  tabs: NativeTabItem[];
  selected: NativeTab;
  visible: boolean;
  blocked?: boolean;
  /** A menu card that leaves the bar uncovered: the bar stays and dims with
   *  the menu's scrim (`strength`, its alpha) instead of leaving. `at` is when
   *  the scrim started (or, `closing`, began to clear), in epoch ms, so
   *  UIKit can join its fade mid-way. */
  dim?: {
    card: { x: number; y: number; width: number; height: number };
    strength: number;
    at: number;
    closing?: boolean;
  };
  appearance: AppearanceMode;
  /** `#rrggbb` the selected screen shows where the page cannot reach, and
   *  which sets the status bar's polarity. */
  chrome?: string;
  /** `#rrggbb` tint for the floating bar's glass, so it passes for a pane of
   *  the page it floats over. */
  bar?: string;
  /** `#rrggbb` for the selected tab on a light screen, so a light theme's
   *  accent carries into the bar. Dark screens keep the brass. */
  accent?: string;
  /** Change the bar's visibility without holding the last frame over the
   *  page, for a page that fills the screen and does not reflow with it. */
  uncovered?: boolean;
  /** Hide the system status bar while a full-screen surface takes the cover display. */
  statusBarHidden?: boolean;
};

/** The shell publishes each screen's tones as custom properties. Reading them
 *  back keeps the colors in the stylesheet with the rest of the palette. */
export function nativeShellColor(shell: Element | null, name: string): string | undefined {
  if (!shell) return undefined;
  return longHexColor(getComputedStyle(shell).getPropertyValue(name));
}

/** UIKit takes `#rrggbb`, but the minifier shortens tones such as #ffffff and
 *  #000000 to three digits. */
export function longHexColor(value: string): string | undefined {
  const text = value.trim();
  if (/^#[0-9a-f]{6}$/i.test(text)) return text;
  const short = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(text);
  return short ? `#${short[1]}${short[1]}${short[2]}${short[2]}${short[3]}${short[3]}` : undefined;
}

/** A computed `rgb()` or `rgba()` color as `#rrggbb`, with `#rrggbbaa` when
 *  it is translucent. */
export function computedHexColor(value: string): string | undefined {
  const match = /^rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)\s*(?:[,/]\s*([\d.]+)(%?)\s*)?\)$/i.exec(value.trim());
  if (!match) return undefined;
  const hex = (part: number) => Math.round(Math.min(255, Math.max(0, part))).toString(16).padStart(2, "0");
  const alpha = match[4] === undefined ? 1 : Number(match[4]) / (match[5] ? 100 : 1);
  return `#${match.slice(1, 4).map((part) => hex(Number(part))).join("")}${alpha < 1 ? hex(alpha * 255) : ""}`;
}

/** A computed color as `#rrggbb`, or undefined when it is not opaque. */
export function opaqueRgbHex(value: string): string | undefined {
  const color = computedHexColor(value);
  return color?.length === 7 ? color : undefined;
}

// Administration is a destination within Settings, keeping UIKit at five tabs.
export function nativeTabItems(games: boolean, ledger: boolean, alerts: number): NativeTabItem[] {
  return [
    { id: "shelf", title: "Shelf", symbol: "books.vertical", ...(alerts > 0 ? { badge: String(alerts) } : {}) },
    { id: "reading", title: "Listening", symbol: "headphones" },
    ...(games ? [{ id: "games" as const, title: "Games", symbol: "gamecontroller" }] : []),
    ...(ledger ? [{ id: "ledger" as const, title: "Ledger", symbol: "list.bullet.rectangle" }] : []),
    { id: "settings", title: "Settings", symbol: "gearshape" }
  ];
}

/**
 * The tab the listener is on. An iPad wide enough for the spread shows the
 * collection and the player together under either route, so there Shelf means
 * the collection alone and Listening means the spread, whichever route the page
 * was opened through.
 */
export function spreadTab(tab: NativeTab, spread: boolean, layout: ShelfLayout): NativeTab {
  if (!spread || (tab !== "shelf" && tab !== "reading")) return tab;
  return layout === "library" ? "shelf" : "reading";
}

/**
 * Playback and a book's details are set on the player page, which the full
 * collection puts away. Whatever opened them, the spread has to come back.
 */
export function fullShelfMustYield(tab: NativeTab, playerView: string, layout: ShelfLayout): boolean {
  return layout === "library" && (tab === "reading" || playerView !== "now");
}

/**
 * Tapping Shelf while its list is already showing asks for the top of the
 * list. With a book's details open, the tap closes them instead.
 */
export function shelfRetapped(
  tapped: NativeTab,
  tab: NativeTab,
  spread: boolean,
  layout: ShelfLayout,
  playerView: string
): boolean {
  return tapped === "shelf" && spreadTab(tab, spread, layout) === "shelf" && playerView === "now";
}

export function nativeTabSelection(tab: NativeTab, tabs: NativeTabItem[]): NativeTab {
  if (tab === "admin") return "settings";
  return tabs.some((item) => item.id === tab) ? tab : "shelf";
}
