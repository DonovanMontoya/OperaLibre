import type { ColorVision } from "./colorVision.ts";
import { prefersDarkQuery } from "./appearance.ts";

/**
 * The reader's page colours. Besides the three fixed looks, `auto` follows
 * the app: on iOS that is the appearance chosen in Settings (which itself can
 * track the system theme), elsewhere the browser's colour-scheme preference.
 */
export type ReaderTheme = "paper" | "sepia" | "night";
export type ReaderThemeChoice = ReaderTheme | "auto";

export const READER_THEME_STORAGE_KEY = "operalibre.readerTheme";
export const READER_THEME_CHOICES: readonly ReaderThemeChoice[] = ["auto", "paper", "sepia", "night"];

type StorageReader = Pick<Storage, "getItem">;
type StorageWriter = Pick<Storage, "setItem">;

export function readReaderThemeChoice(storage?: StorageReader): ReaderThemeChoice {
  let stored: string | null = null;
  try {
    // Resolve the default inside the try: merely touching window.localStorage
    // throws under Safari's "Block All Cookies" and sandboxed frames.
    stored = (storage ?? window.localStorage).getItem(READER_THEME_STORAGE_KEY);
  } catch {
    stored = null;
  }
  if (stored === "paper" || stored === "sepia" || stored === "night") return stored;
  // An install that never picked a look follows the app's appearance.
  return "auto";
}

export function writeReaderThemeChoice(choice: ReaderThemeChoice, storage?: StorageWriter): void {
  try {
    (storage ?? window.localStorage).setItem(READER_THEME_STORAGE_KEY, choice);
  } catch {
    // Keep the in-memory choice usable when device storage is unavailable.
  }
}

export function resolveReaderTheme(choice: ReaderThemeChoice, prefersDark: boolean): ReaderTheme {
  if (choice === "auto") return prefersDark ? "night" : "paper";
  return choice;
}

type ClassRoot = { classList: Pick<DOMTokenList, "contains"> };

/**
 * Whether the app is showing its dark look. The iOS shell resolves its own
 * appearance setting (light, dark, or system) onto the root's `dark-mode`
 * class, so the reader defers to that there; the web build has no dark
 * chrome and takes the system preference directly.
 */
export function appPrefersDark(root: ClassRoot, systemPrefersDark: boolean): boolean {
  if (root.classList.contains("platform-ios")) {
    return root.classList.contains("dark-mode");
  }
  return systemPrefersDark;
}

export function currentAppPrefersDark(): boolean {
  return appPrefersDark(document.documentElement, prefersDarkQuery()?.matches ?? false);
}

/**
 * Calls back whenever the app's dark look changes: the system theme flips
 * (sunset, Control Center) or the iOS appearance setting re-resolves onto the
 * root class. Returns the unsubscribe.
 */
export function watchAppPrefersDark(onChange: (prefersDark: boolean) => void): () => void {
  const query = prefersDarkQuery();
  const notify = () => onChange(currentAppPrefersDark());
  query?.addEventListener("change", notify);
  const observer = typeof MutationObserver === "function" ? new MutationObserver(notify) : null;
  observer?.observe(document.documentElement, { attributes: true, attributeFilter: ["class"] });
  return () => {
    query?.removeEventListener("change", notify);
    observer?.disconnect();
  };
}

/** Page, ink, and link colours of each look, matching the reader chrome in styles.css. */
export const READER_THEME_COLORS: Record<ReaderTheme, { page: string; ink: string; link: string }> = {
  paper: { page: "#fffdf7", ink: "#241b15", link: "#7c2f2a" },
  sepia: { page: "#f2e5c9", ink: "#3b2b1d", link: "#7d3f26" },
  night: { page: "#171411", ink: "#e7dcc8", link: "#d9b574" }
};

type ThemeOverrides = { override(name: string, value: string, priority?: boolean): void };

export function readerAccent(theme: ReaderTheme, mode: ColorVision): string {
  const night = theme === "night";
  switch (mode) {
    case "default": return READER_THEME_COLORS[theme].link;
    case "red-green": return night ? "#90c9ff" : "#004f87";
    case "blue-yellow": return night ? "#ffb5be" : "#902343";
    case "monochrome": return night ? "#ffffff" : "#242424";
  }
}

export function sentenceHighlightStyle(theme: ReaderTheme, mode: ColorVision, strongerCues: boolean) {
  const night = theme === "night";
  return {
    fill: mode === "default" ? (night ? "#e8b64c" : "#d9a441") : readerAccent(theme, mode),
    "fill-opacity": night ? "0.4" : mode === "default" ? "0.32" : "0.2",
    "mix-blend-mode": night ? "screen" : "multiply",
    ...(strongerCues || mode !== "default" ? {
      stroke: readerAccent(theme, mode),
      "stroke-width": "1.5",
      "stroke-opacity": "1"
    } : {})
  };
}

/** A passage the reader marked: a different colour from the narrated sentence, which is outlined as well when colours are hard to tell apart. */
export function savedHighlightStyle(theme: ReaderTheme, mode: ColorVision): Record<string, string> {
  const night = theme === "night";
  const fill = {
    default: night ? "#4fa3a0" : "#5fb3a8",
    "red-green": night ? "#e0a030" : "#e3a83a",
    "blue-yellow": night ? "#4fa3a0" : "#5fb3a8",
    monochrome: night ? "#8c8c8c" : "#9a9a9a"
  }[mode];
  return { fill, "fill-opacity": night ? "0.42" : "0.38", "mix-blend-mode": night ? "screen" : "multiply" };
}

/**
 * Colours the chapter for `theme` through the custom properties the shared
 * page stylesheet reads. epub.js keeps every stylesheet it has injected, so
 * switching whole themes leaves the earlier ones in place and the last one
 * added wins for good; overriding variables changes the one sheet in place
 * and carries over to chapters opened later.
 */
export function applyReaderThemeColors(themes: ThemeOverrides, theme: ReaderTheme, mode: ColorVision = "default"): void {
  const colors = READER_THEME_COLORS[theme];
  themes.override("--reader-page", colors.page);
  themes.override("--reader-ink", colors.ink);
  themes.override("--reader-link", readerAccent(theme, mode));
}
