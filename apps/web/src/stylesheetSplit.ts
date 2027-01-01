/**
 * The phone apps and the browser share one stylesheet, and a large part of
 * it is written for the phone apps alone: every rule scoped to
 * `html.native-app`, a class that only the Capacitor shells set
 * (markNativePlatform, appearance-boot.js). A browser downloads and parses all
 * of it before its first paint and never matches a single one.
 *
 * So the build ships two copies of the entry stylesheet (vite.config.ts). The
 * page links a trimmed copy without those rules, which for a browser is the
 * same stylesheet. The phone apps link the complete copy from native.html,
 * leaving every rule in its original order. Splitting the rules into a second sheet
 * that adds only the native rules would not do: those are interleaved with
 * the shared rules, and moving them to the end changes which rule wins.
 *
 * Native rules for html, body and #root stay in the trimmed copy too. Those
 * are all a launch paints before the app renders, and appearance-boot.js
 * marks the page as native before that first paint on iOS.
 */

/** The complete stylesheet, beside the entry script in assets/. */
export const NATIVE_STYLESHEET_FILE = "native-app-styles.css";

/** The selector of the rule the trimmed copy starts with, so the phone apps can find it. */
export const TRIMMED_STYLESHEET_MARKER = "#operalibre-trimmed-stylesheet";
const MARKER_RULE = `${TRIMMED_STYLESHEET_MARKER}{--operalibre-stylesheet:trimmed}`;

// Group rules whose contents are rules for the same page. Others, such as
// @keyframes, @font-face, @layer and @scope, are kept whole: emptying a layer
// block would change the order layers are declared in.
const CONDITIONAL_GROUP = /^@(media|supports|container)\b/i;

/** Index just past the string that opens at `start`. */
function skipString(css: string, start: number): number {
  const quote = css[start];
  let index = start + 1;
  while (index < css.length && css[index] !== quote) {
    index += css[index] === "\\" ? 2 : 1;
  }
  return index + 1;
}

/** Index just past the comment that opens at `start`. */
function skipComment(css: string, start: number): number {
  const end = css.indexOf("*/", start + 2);
  return end < 0 ? css.length : end + 2;
}

/**
 * Index of the first `{`, `;` or `}` at nesting depth zero from `start`,
 * ignoring strings, comments, escapes and brackets.
 */
function preludeEnd(css: string, start: number): number {
  let depth = 0;
  let index = start;
  while (index < css.length) {
    const character = css[index];
    if (character === "\\") { index += 2; continue; }
    if (character === "\"" || character === "'") { index = skipString(css, index); continue; }
    if (character === "/" && css[index + 1] === "*") { index = skipComment(css, index); continue; }
    if (character === "(" || character === "[") depth += 1;
    else if (character === ")" || character === "]") depth = Math.max(0, depth - 1);
    else if (depth === 0 && (character === "{" || character === ";" || character === "}")) return index;
    index += 1;
  }
  return css.length;
}

/** Index just past the `}` matching the `{` at `open`. */
function blockEnd(css: string, open: number): number {
  let depth = 0;
  let index = open;
  while (index < css.length) {
    const character = css[index];
    if (character === "\\") { index += 2; continue; }
    if (character === "\"" || character === "'") { index = skipString(css, index); continue; }
    if (character === "/" && css[index + 1] === "*") { index = skipComment(css, index); continue; }
    if (character === "{") depth += 1;
    else if (character === "}") {
      depth -= 1;
      if (depth === 0) return index + 1;
    }
    index += 1;
  }
  return css.length;
}

/** Splits at top-level occurrences of `separator`, outside brackets and strings. */
function splitTopLevel(text: string, isSeparator: (character: string, index: number) => boolean): string[] {
  const parts: string[] = [];
  let depth = 0;
  let current = "";
  for (let index = 0; index < text.length; index += 1) {
    const character = text[index];
    if (character === "\\") { current += text.slice(index, index + 2); index += 1; continue; }
    if (character === "\"" || character === "'") {
      const end = skipString(text, index);
      current += text.slice(index, end);
      index = end - 1;
      continue;
    }
    if (character === "(" || character === "[") depth += 1;
    else if (character === ")" || character === "]") depth = Math.max(0, depth - 1);
    if (depth === 0 && isSeparator(character, index)) {
      parts.push(current);
      current = "";
      continue;
    }
    current += character;
  }
  parts.push(current);
  return parts;
}

/** The compound selectors of one complex selector, combinators dropped. */
function compounds(selector: string): string[] {
  return splitTopLevel(selector.trim(), (character) => /[\s>+~]/.test(character))
    .map((part) => part.trim())
    .filter(Boolean);
}

/** Whether a compound selector itself, outside any `:not()` or `:is()`, needs the class. */
function requiresNativeClass(compound: string): boolean {
  let depth = 0;
  for (let index = 0; index < compound.length; index += 1) {
    const character = compound[index];
    if (character === "\\") { index += 1; continue; }
    if (character === "\"" || character === "'") { index = skipString(compound, index) - 1; continue; }
    if (character === "(" || character === "[") depth += 1;
    else if (character === ")" || character === "]") depth = Math.max(0, depth - 1);
    else if (depth === 0 && compound.startsWith(".native-app", index) && !/[\w-]/.test(compound[index + 11] ?? "")) {
      return true;
    }
  }
  return false;
}

const FIRST_PAINT_SUBJECT = /^(html|body|:root|#root)(?![\w-])/i;

/**
 * Whether a selector list can only ever match in the phone apps, and does not
 * style anything a launch paints before the app renders.
 */
export function selectsOnlyNativeApp(selectorList: string): boolean {
  const selectors = splitTopLevel(selectorList, (character) => character === ",");
  return selectors.every((selector) => {
    const parts = compounds(selector);
    if (!parts.length || !parts.some(requiresNativeClass)) return false;
    return !FIRST_PAINT_SUBJECT.test(parts[parts.length - 1]);
  });
}

function filterRules(css: string): string {
  let output = "";
  let index = 0;
  while (index < css.length) {
    const start = index;
    const end = preludeEnd(css, index);
    if (end >= css.length) {
      output += css.slice(start);
      break;
    }
    if (css[end] !== "{") {
      // A statement such as @import or @layer, or stray text: kept as it is.
      index = end + 1;
      output += css.slice(start, index);
      continue;
    }
    const close = blockEnd(css, end);
    const prelude = css.slice(start, end);
    const trimmed = prelude.trim();
    if (trimmed.startsWith("@")) {
      if (CONDITIONAL_GROUP.test(trimmed)) {
        const body = filterRules(css.slice(end + 1, close - 1));
        // A group left with no rules is dropped with them.
        if (body.replace(/\/\*[\s\S]*?\*\//g, "").trim()) output += `${prelude}{${body}}`;
      } else {
        output += css.slice(start, close);
      }
    } else if (!selectsOnlyNativeApp(trimmed.replace(/\/\*[\s\S]*?\*\//g, ""))) {
      output += css.slice(start, close);
    }
    index = close;
  }
  return output;
}

/** Drops the style rules that can only match in the phone apps. */
export function stripNativeOnlyRules(css: string): string {
  return filterRules(css);
}

/** The trimmed copy, starting with the rule that identifies it. */
export function trimmedStylesheet(css: string): string {
  const stripped = stripNativeOnlyRules(css);
  // @charset and @import must stay first, so the marker goes after them.
  const leading = /^(\s*(@charset[^;]*;|@import[^;]*;))*/i.exec(stripped)?.[0] ?? "";
  return `${leading}${MARKER_RULE}${stripped.slice(leading.length)}`;
}

type StylesheetDocument = Pick<Document, "createElement" | "head" | "styleSheets">;

/** The page's trimmed stylesheet, if this build has one. */
export function findTrimmedStylesheet(doc: Pick<Document, "styleSheets">): Element | null {
  for (const sheet of Array.from(doc.styleSheets)) {
    let rules: CSSRuleList;
    try {
      rules = sheet.cssRules;
    } catch {
      continue;
    }
    // The marker follows any @charset or @import, so look a little past them.
    for (let index = 0; index < Math.min(rules.length, 8); index += 1) {
      if ((rules[index] as CSSStyleRule).selectorText === TRIMMED_STYLESHEET_MARKER) {
        return sheet.ownerNode instanceof Element ? sheet.ownerNode : null;
      }
    }
  }
  return null;
}

/**
 * Swaps the trimmed stylesheet for the complete one, for a production build.
 * Resolves once the complete one applies. The complete one is linked even if
 * the trimmed one cannot be found: with both linked, the complete one comes
 * later and wins every tie, so the page looks as it should, only with some
 * rules parsed twice. For the same reason a slow complete copy stops holding
 * the render back after `timeoutMs`, and the swap happens when it arrives. If
 * it cannot load at all, the trimmed one stays and the app works without its
 * native styling.
 */
export function adoptCompleteStylesheet(doc: StylesheetDocument, href: string, timeoutMs = 3_000): Promise<void> {
  // Capacitor normally opens native.html. Keep the swap for shells that
  // open index.html, and retry if the linked stylesheet failed to load.
  if (Array.from(doc.styleSheets).some(sheet => sheet.href === href)) return Promise.resolve();
  const trimmed = findTrimmedStylesheet(doc);
  return new Promise((resolve) => {
    const link = doc.createElement("link");
    link.rel = "stylesheet";
    link.href = href;
    const timer = window.setTimeout(resolve, timeoutMs);
    link.addEventListener("load", () => {
      trimmed?.remove();
      window.clearTimeout(timer);
      resolve();
    }, { once: true });
    link.addEventListener("error", () => {
      console.warn("The app's complete stylesheet could not be loaded", href);
      window.clearTimeout(timer);
      resolve();
    }, { once: true });
    doc.head.appendChild(link);
  });
}
