import { type RefObject, useCallback, useEffect, useRef, useState } from "react";
import type { EpubContents, EpubLocation, EpubRendition } from "./epub/index.ts";
import { rangeTextPieces, rangeTextRects } from "./epub/rangeText.ts";
import { caretAtPoint, pointOnText } from "./epubDocumentIndex";
import { selectionHaptic } from "./native";
import { joinRanges, wordRangeAt } from "./readerSelection";

/** A finger held this long in the page's last corner carries on to the next page. */
const CORNER_TURN_MS = 700;

export type ReaderSelection = {
  range: Range;
  contents: EpubContents;
  /** Drawn by the reader. The browser draws its own where it can select text. */
  drawn: boolean;
  /** The finger is still choosing where it ends. */
  moving: boolean;
};

export type SelectionEdge = "start" | "end";

export function currentContents(rendition: EpubRendition | null): EpubContents | null {
  return rendition?.getContents().find((contents) => contents.document?.body) ?? null;
}

/** Where the chapter's own coordinates begin in the app's window. */
export function contentsOrigin(contents: EpubContents): { left: number; top: number } | null {
  const frame = contents.document.defaultView?.frameElement;
  return frame ? frame.getBoundingClientRect() : null;
}

/** The same words, from the first letter to the last rather than between elements. */
function textRange(range: Range): Range | null {
  const pieces = rangeTextPieces(range).filter((piece) => piece.node.data.slice(piece.start, piece.end).trim());
  const last = pieces[pieces.length - 1];
  if (!last) return null;
  const trimmed = range.cloneRange();
  trimmed.setStart(pieces[0].node, pieces[0].start);
  trimmed.setEnd(last.node, last.end);
  return trimmed;
}

/**
 * Selecting words on the page. In the full-screen reader a layer of the app
 * covers the chapter and takes every touch, so the browser never gets to
 * select anything there; the reader finds the words under the finger itself.
 */
export function useReaderSelection({
  viewerRef,
  renditionRef,
  location,
  relayoutTick
}: {
  viewerRef: RefObject<HTMLDivElement | null>;
  renditionRef: RefObject<EpubRendition | null>;
  location: EpubLocation | null;
  relayoutTick: number;
}) {
  const [selection, setSelection] = useState<ReaderSelection | null>(null);
  const selectionRef = useRef<ReaderSelection | null>(null);
  const anchorRef = useRef<Range | null>(null);
  const grabRef = useRef({ x: 0, y: 0 });
  const cornerTimerRef = useRef<number | null>(null);
  const locationRef = useRef(location);
  locationRef.current = location;

  const show = useCallback((next: ReaderSelection | null) => {
    selectionRef.current = next;
    setSelection(next);
  }, []);
  const leaveCorner = useCallback(() => {
    if (cornerTimerRef.current !== null) window.clearTimeout(cornerTimerRef.current);
    cornerTimerRef.current = null;
  }, []);

  const clear = useCallback(() => {
    const current = selectionRef.current;
    if (!current) return;
    leaveCorner();
    if (!current.drawn) current.contents.document.getSelection()?.removeAllRanges();
    anchorRef.current = null;
    show(null);
  }, [leaveCorner, show]);

  /** The word nearest a point in the window, kept inside the visible page. */
  const wordAt = useCallback((contents: EpubContents, clientX: number, clientY: number, onText: boolean) => {
    const origin = contentsOrigin(contents);
    const stage = viewerRef.current?.getBoundingClientRect();
    if (!origin || !stage) return null;
    const x = Math.min(stage.right - 2, Math.max(stage.left + 2, clientX)) - origin.left;
    const y = Math.min(stage.bottom - 2, Math.max(stage.top + 2, clientY)) - origin.top;
    const caret = caretAtPoint(contents.document, x, y);
    if (!caret || (onText && !pointOnText(caret.node, x, y))) return null;
    return wordRangeAt(caret.node, caret.offset);
  }, [viewerRef]);

  /** Select the word under a held finger. False when there is none there. */
  const begin = useCallback((clientX: number, clientY: number): boolean => {
    const contents = currentContents(renditionRef.current);
    const word = contents && wordAt(contents, clientX, clientY, true);
    if (!contents || !word) return false;
    clear();
    anchorRef.current = word;
    grabRef.current = { x: 0, y: 0 };
    selectionHaptic("start");
    show({ range: word, contents, drawn: true, moving: true });
    return true;
  }, [clear, renditionRef, show, wordAt]);

  const extend = useCallback((clientX: number, clientY: number) => {
    const current = selectionRef.current;
    const anchor = anchorRef.current;
    const stage = viewerRef.current?.getBoundingClientRect();
    if (!current || !anchor || !stage) return;
    const page = locationRef.current?.start.displayed;
    const inCorner = clientX > stage.right - stage.width / 4 && clientY > stage.bottom - 56
      && current.contents.window.getComputedStyle(current.contents.document.documentElement).direction !== "rtl";
    if (!inCorner) leaveCorner();
    else if (cornerTimerRef.current === null && page && page.page < page.total) {
      cornerTimerRef.current = window.setTimeout(() => {
        cornerTimerRef.current = null;
        void renditionRef.current?.next();
      }, CORNER_TURN_MS);
    }
    const word = wordAt(current.contents, clientX - grabRef.current.x, clientY - grabRef.current.y, false);
    if (!word) return;
    const range = joinRanges(anchor, word);
    if (range.compareBoundaryPoints(Range.START_TO_START, current.range) === 0
      && range.compareBoundaryPoints(Range.END_TO_END, current.range) === 0) return;
    selectionHaptic("change");
    show({ ...current, range });
  }, [leaveCorner, renditionRef, show, viewerRef, wordAt]);

  const finish = useCallback(() => {
    leaveCorner();
    const current = selectionRef.current;
    if (!current?.moving) return;
    selectionHaptic("end");
    show({ ...current, moving: false });
  }, [leaveCorner, show]);

  /** Take hold of one end of the selection; the word at the other end stays. */
  const grab = useCallback((edge: SelectionEdge, clientX: number, clientY: number) => {
    const current = selectionRef.current;
    const origin = current && contentsOrigin(current.contents);
    if (!current || !origin) return;
    const { range } = current;
    const rects = rangeTextRects(range);
    const line = edge === "start" ? rects[0] : rects[rects.length - 1];
    if (!line) return;
    const fixed = edge === "start"
      ? wordRangeAt(range.endContainer, range.endOffset - 1)
      : wordRangeAt(range.startContainer, range.startOffset);
    if (!fixed) return;
    anchorRef.current = fixed;
    grabRef.current = {
      x: clientX - origin.left - (edge === "start" ? line.left + 1 : line.right - 1),
      y: clientY - origin.top - (line.top + line.height / 2)
    };
    selectionHaptic("start");
    show({ ...current, moving: true });
  }, [show]);

  /** Follow what the browser itself selects in a chapter it lets the reader touch. */
  const watchDocument = useCallback((contents: EpubContents) => {
    const doc = contents.document;
    let timer: number | undefined;
    doc.addEventListener("selectionchange", () => {
      window.clearTimeout(timer);
      // Waits for the drag to settle, so the bar does not chase the pointer.
      timer = window.setTimeout(() => {
        if (!doc.defaultView || selectionRef.current?.drawn) return;
        const native = doc.getSelection();
        const range = native && native.rangeCount > 0 && !native.isCollapsed ? textRange(native.getRangeAt(0)) : null;
        if (range) show({ range, contents, drawn: false, moving: false });
        else if (selectionRef.current) show(null);
      }, 220);
    });
  }, [show]);

  // Another chapter, or the same one laid out in a new frame, has other nodes.
  useEffect(() => {
    const current = selectionRef.current;
    if (current && currentContents(renditionRef.current) !== current.contents) {
      anchorRef.current = null;
      leaveCorner();
      show(null);
    }
  }, [leaveCorner, location, relayoutTick, renditionRef, show]);
  useEffect(() => leaveCorner, [leaveCorner]);

  return { selection, selectionRef, begin, extend, finish, grab, clear, watchDocument };
}
