import { type RefObject, useCallback, useEffect, useRef } from "react";
import type { EpubContents, EpubRendition } from "./epub/index.ts";
import { rangePassage, rangeTextRects } from "./epub/rangeText.ts";
import { type DocumentSearchIndex, findRangeInSearchIndex } from "./epubDocumentIndex";
import type { Highlight } from "./highlights";
import { normalizeSyncNeedle } from "./readalong";
import { contentsOrigin, currentContents } from "./useReaderSelection";

/** Where the passage is in a chapter whose text has moved since it was marked. */
function findPassage(index: DocumentSearchIndex, text: string): Range | null {
  // Paragraphs can run together in the index, so each end is found by its own line.
  const lines = text.split("\n").map(normalizeSyncNeedle).filter(Boolean);
  if (lines.length === 0) return null;
  const first = findRangeInSearchIndex(index, lines[0], 0);
  if (!first || lines.length === 1) return first?.range ?? null;
  const last = findRangeInSearchIndex(index, lines[lines.length - 1], first.endOffset);
  if (!last || last.endOffset <= first.endOffset) return null;
  first.range.setEnd(last.range.endContainer, last.range.endOffset);
  return first.range;
}

function locate(contents: EpubContents, highlight: Highlight, searchIndex: (doc: Document) => DocumentSearchIndex): Range | null {
  if (!highlight.cfi.startsWith(`epubcfi(${contents.cfiBase}!`)) return null;
  try {
    const range = contents.range(highlight.cfi);
    if (rangePassage(range).startsWith(highlight.text)) return range;
  } catch {
    // The place no longer exists in this file; look for the words instead.
  }
  return findPassage(searchIndex(contents.document), highlight.text);
}

/** Draws saved highlights over the chapter, and tells which one is under a point. */
export function useHighlightMarks({
  renditionRef,
  highlights,
  chapterKey,
  ensureSearchIndex,
  style
}: {
  renditionRef: RefObject<EpubRendition | null>;
  highlights: Highlight[];
  /** Changes when another chapter, or a fresh copy of this one, is on the page. */
  chapterKey: string;
  ensureSearchIndex: (doc: Document) => DocumentSearchIndex;
  /** Kept the same object until the colours change. */
  style: Record<string, string>;
}) {
  const placesRef = useRef<{ contents: EpubContents; list: { highlight: Highlight; range: Range }[] } | null>(null);

  useEffect(() => {
    const rendition = renditionRef.current;
    const contents = currentContents(rendition);
    placesRef.current = null;
    if (!rendition || !contents || !chapterKey) return;
    const marks: { cfi: string; type: string }[] = [];
    const list: { highlight: Highlight; range: Range }[] = [];
    for (const highlight of highlights) {
      const range = locate(contents, highlight, ensureSearchIndex);
      if (!range) continue;
      list.push({ highlight, range });
      const mark = { cfi: contents.cfiFromRange(range), type: `saved-${highlight.id}` };
      marks.push(mark);
      rendition.annotations.highlight(mark.cfi, "reader-saved-highlight", style, mark.type);
    }
    placesRef.current = { contents, list };
    return () => {
      for (const { cfi, type } of marks) rendition.annotations.remove(cfi, type);
    };
  }, [chapterKey, ensureSearchIndex, highlights, renditionRef, style]);

  return useCallback((clientX: number, clientY: number): Highlight | null => {
    const places = placesRef.current;
    const origin = places && contentsOrigin(places.contents);
    if (!places || !origin) return null;
    const x = clientX - origin.left;
    const y = clientY - origin.top;
    return places.list.find(({ range }) => rangeTextRects(range).some((rect) =>
      x >= rect.left - 4 && x <= rect.right + 4 && y >= rect.top - 4 && y <= rect.bottom + 4
    ))?.highlight ?? null;
  }, []);
}
