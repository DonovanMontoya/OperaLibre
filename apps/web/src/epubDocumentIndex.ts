import type { EpubBook, EpubNavItem as NavItem } from "./epub/index.ts";
import { hrefsMatch, normalizeSyncNeedle } from "./readalong";
import type { SyncFragment } from "./types";

export type FlattenedTocItem = NavItem & { depth: number };

export function flattenToc(items: NavItem[], book: EpubBook, depth = 0): FlattenedTocItem[] {
  const navigationPath = book.navigationPath || book.packaging.navPath || book.packaging.ncxPath;
  return items.flatMap((item) => {
    let href = item.href;
    // Contents links are relative to the navigation document; epub.js's
    // display() expects paths relative to the package instead.
    if (href && navigationPath) {
      const target = new URL(href, new URL(book.resolve(navigationPath), "https://epub.invalid/"));
      const path = book.path.relative(target.pathname);
      href = `${book.spine.get(path)?.href ?? path}${target.hash}`;
    }
    return [{ ...item, href, depth }, ...flattenToc(item.subitems ?? [], book, depth + 1)];
  });
}

/** The chapter a passage is in: the last one in the contents that starts before it. */
export function chapterOf(toc: FlattenedTocItem[], book: EpubBook, section: number, range: Range): string | null {
  const doc = range.startContainer.ownerDocument;
  let label: string | null = null;
  for (const item of toc) {
    const index = book.spine.get(item.href)?.index;
    if (index === undefined || index > section) continue;
    if (index === section) {
      const id = anchorId(item.href);
      const start = id ? doc?.getElementById(id) : null;
      if (start && range.comparePoint(start, 0) > -1) continue;
    }
    label = item.label.trim() || label;
  }
  return label;
}

/** The id of the element a contents link points at inside its file. */
export function anchorId(href: string): string | null {
  const id = href.split("#")[1];
  if (!id) return null;
  try {
    return decodeURIComponent(id);
  } catch {
    return id;
  }
}

export type DocumentSearchIndex = {
  doc: Document;
  text: string;
  map: Array<{ node: Text; offset: number }>;
};

export function buildDocumentSearchIndex(doc: Document): DocumentSearchIndex {
  const pieces: string[] = [];
  const map: Array<{ node: Text; offset: number }> = [];
  const walker = doc.createTreeWalker(doc.body, NodeFilter.SHOW_TEXT);
  let lastWasSpace = true;
  let node: Node | null;
  while ((node = walker.nextNode())) {
    const textNode = node as Text;
    const data = textNode.data;
    for (let offset = 0; offset < data.length; offset += 1) {
      const ch = data[offset];
      if (ch === "\u00AD") {
        continue;
      }
      if (/\s/.test(ch)) {
        if (!lastWasSpace) {
          pieces.push(" ");
          map.push({ node: textNode, offset });
          lastWasSpace = true;
        }
      } else {
        for (const lower of ch.toLowerCase()) {
          pieces.push(lower);
          map.push({ node: textNode, offset });
        }
        lastWasSpace = false;
      }
    }
  }
  return { doc, text: pieces.join(""), map };
}

export function findRangeInSearchIndex(index: DocumentSearchIndex, needle: string, fromOffset: number) {
  if (!needle) {
    return null;
  }
  let at = index.text.indexOf(needle, Math.min(fromOffset, index.text.length));
  if (at === -1) {
    at = index.text.indexOf(needle);
  }
  if (at === -1) {
    return null;
  }
  const start = index.map[at];
  const end = index.map[at + needle.length - 1];
  if (!start || !end) {
    return null;
  }
  const range = index.doc.createRange();
  range.setStart(start.node, start.offset);
  range.setEnd(end.node, Math.min(end.offset + 1, end.node.data.length));
  return { range, endOffset: at + needle.length };
}

export type FragmentRange = { index: number; start: number; end: number };

/**
 * Where every fragment of the displayed document sits in its search index,
 * found in order so a repeated sentence lands on its own occurrence. Sorted
 * by position so a tap can be resolved with one scan.
 */
export function locateFragments(index: DocumentSearchIndex, fragments: SyncFragment[], href: string): FragmentRange[] {
  const ranges: FragmentRange[] = [];
  let cursor = 0;
  fragments.forEach((fragment, position) => {
    if (!hrefsMatch(href, fragment.href)) {
      return;
    }
    const needle = normalizeSyncNeedle(fragment.text);
    if (!needle) {
      return;
    }
    let at = index.text.indexOf(needle, cursor);
    if (at === -1) {
      at = index.text.indexOf(needle);
      if (at === -1) {
        return;
      }
    }
    ranges.push({ index: position, start: at, end: at + needle.length });
    cursor = at + needle.length;
  });
  return ranges.sort((a, b) => a.start - b.start);
}

/** The fragment a tap at `position` belongs to: the last one that starts at or before it. */
export function fragmentAtIndexPosition(ranges: FragmentRange[], position: number) {
  let best = -1;
  for (const range of ranges) {
    if (range.start > position) {
      break;
    }
    best = range.index;
  }
  return best;
}

/** The search-index position of a caret inside a text node, or -1. */
export function indexPositionForCaret(index: DocumentSearchIndex, node: Node, offset: number) {
  if (node.nodeType !== Node.TEXT_NODE) {
    // A caret on an element: use its first text node.
    const walker = index.doc.createTreeWalker(node, NodeFilter.SHOW_TEXT);
    const first = walker.nextNode();
    if (!first) {
      return -1;
    }
    node = first;
    offset = 0;
  }
  let last = -1;
  for (let position = 0; position < index.map.length; position += 1) {
    const entry = index.map[position];
    if (entry.node !== node) {
      continue;
    }
    if (entry.offset >= offset) {
      return position;
    }
    last = position;
  }
  return last;
}

/** Whether a point lies on one of the text node's line boxes (with a little slack). */
export function pointOnText(node: Node, x: number, y: number): boolean {
  const doc = node.ownerDocument;
  if (!doc || node.nodeType !== Node.TEXT_NODE) {
    return false;
  }
  const range = doc.createRange();
  range.selectNodeContents(node);
  const slack = 6;
  for (const rect of Array.from(range.getClientRects())) {
    if (x >= rect.left - slack && x <= rect.right + slack && y >= rect.top - slack && y <= rect.bottom + slack) {
      return true;
    }
  }
  return false;
}

/** The text position under a point in the reader document, on any browser. */
export function caretAtPoint(doc: Document, x: number, y: number): { node: Node; offset: number } | null {
  const withCaret = doc as Document & {
    caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
    caretRangeFromPoint?: (x: number, y: number) => Range | null;
  };
  if (typeof withCaret.caretPositionFromPoint === "function") {
    const caret = withCaret.caretPositionFromPoint(x, y);
    return caret ? { node: caret.offsetNode, offset: caret.offset } : null;
  }
  if (typeof withCaret.caretRangeFromPoint === "function") {
    const range = withCaret.caretRangeFromPoint(x, y);
    return range ? { node: range.startContainer, offset: range.startOffset } : null;
  }
  return null;
}
