import { type RefObject, useCallback, useEffect, useRef, useState } from "react";
import type { EpubContents, EpubLocation, EpubRendition } from "./epub/index.ts";
import {
  caretAtPoint,
  type DocumentSearchIndex,
  fragmentAtIndexPosition,
  type FragmentRange,
  indexPositionForCaret,
  locateFragments,
  pointOnText
} from "./epubDocumentIndex";
import type { Highlight } from "./highlights";
import type { PageTurnDirection } from "./readerPageTurn";
import { classifyPageGesture, pageTurnAtEdge } from "./readerPagination";
import { createTapCounter, DOUBLE_CLICK_MS } from "./readerTaps";
import type { SyncFragment } from "./types";
import { contentsOrigin, currentContents, type ReaderSelection } from "./useReaderSelection";

/**
 * WebKit runs no listeners in the chapter's scriptless frame, so there the app
 * has to catch every touch and click over the page itself.
 */
export function chapterHearsPointer(): boolean {
  return !navigator.vendor.startsWith("Apple");
}

/** Finds the narrated sentence at a place in the chapter. */
export function useSentenceLookup({
  renditionRef,
  locationRef,
  syncFragmentsRef,
  ensureSearchIndex
}: {
  renditionRef: RefObject<EpubRendition | null>;
  locationRef: RefObject<EpubLocation | null>;
  syncFragmentsRef: RefObject<SyncFragment[] | null>;
  ensureSearchIndex: (doc: Document) => DocumentSearchIndex;
}) {
  const locatedRef = useRef<{
    index: DocumentSearchIndex;
    fragments: SyncFragment[];
    href: string;
    ranges: FragmentRange[];
  } | null>(null);

  const sentenceAtText = useCallback((doc: Document, node: Node, offset: number): SyncFragment | null => {
    const fragments = syncFragmentsRef.current;
    if (!fragments?.length) return null;
    const index = ensureSearchIndex(doc);
    const position = indexPositionForCaret(index, node, offset);
    if (position < 0) return null;
    const href = locationRef.current?.start?.href ?? "";
    let located = locatedRef.current;
    if (!located || located.index !== index || located.fragments !== fragments || located.href !== href) {
      located = locatedRef.current = { index, fragments, href, ranges: locateFragments(index, fragments, href) };
    }
    const found = fragmentAtIndexPosition(located.ranges, position);
    return found < 0 ? null : fragments[found];
  }, [ensureSearchIndex, locationRef, syncFragmentsRef]);

  const sentenceAtPoint = useCallback((clientX: number, clientY: number): SyncFragment | null => {
    const contents = currentContents(renditionRef.current);
    const origin = contents && contentsOrigin(contents);
    if (!contents || !origin) return null;
    const x = clientX - origin.left;
    const y = clientY - origin.top;
    const caret = caretAtPoint(contents.document, x, y);
    // Caret lookup snaps to the nearest text; a tap in a margin must not
    // read as a tap on the closest sentence.
    if (!caret || !pointOnText(caret.node, x, y)) return null;
    return sentenceAtText(contents.document, caret.node, caret.offset);
  }, [renditionRef, sentenceAtText]);

  return { sentenceAtText, sentenceAtPoint };
}

/**
 * What a tap on the page does. One tap opens the highlight under it, or shows
 * and hides the bars; two on a sentence play from there; one in the outer
 * margin turns the page, as in a paper book. A link is followed first of all.
 */
export function useReaderTaps({
  viewerRef,
  fullscreenRef,
  selectionRef,
  renditionRef,
  clearSelection,
  followLink,
  highlightAt,
  openHighlight,
  sentenceAtPoint,
  playSentence,
  toggleBars,
  turnPage
}: {
  viewerRef: RefObject<HTMLDivElement | null>;
  fullscreenRef: RefObject<boolean>;
  selectionRef: RefObject<ReaderSelection | null>;
  renditionRef: RefObject<EpubRendition | null>;
  clearSelection: () => void;
  /** False when the link leads out of the book. */
  followLink: (link: Element) => boolean;
  highlightAt: (clientX: number, clientY: number) => Highlight | null;
  openHighlight: (highlight: Highlight) => void;
  sentenceAtPoint: (clientX: number, clientY: number) => SyncFragment | null;
  playSentence: (sentence: SyncFragment) => void;
  toggleBars: () => void;
  turnPage: (direction: PageTurnDirection) => void;
}) {
  const [taps] = useState(createTapCounter);
  useEffect(() => taps.reset, [taps]);

  /** The margin a point in the window is in, where a tap turns the page. */
  const edgeAt = useCallback((clientX: number): PageTurnDirection | null => {
    const stage = viewerRef.current?.getBoundingClientRect();
    if (!fullscreenRef.current || !stage || stage.width <= 0) return null;
    // The app-layer catcher can extend into the stage wrapper's safe-area
    // padding. Clamp that space to the page edge: otherwise a tap just past
    // the iframe is rejected as an edge turn, then translated into the
    // EPUB's next hidden column and mistaken for a tap on a sentence.
    return pageTurnAtEdge(Math.max(0, Math.min(stage.width, clientX - stage.left)), stage.width);
  }, [fullscreenRef, viewerRef]);

  /** A tap, or a click of the mouse, at a point in the app's window. */
  const tapPage = useCallback((clientX: number, clientY: number, mouse: boolean) => {
    const contents = currentContents(renditionRef.current);
    const origin = contents && contentsOrigin(contents);
    const link = origin && contents.document.elementFromPoint(clientX - origin.left, clientY - origin.top)?.closest("a, area");
    if (link && followLink(link)) {
      taps.reset();
      return;
    }
    if (selectionRef.current?.drawn) {
      taps.reset();
      clearSelection();
      return;
    }
    const edge = edgeAt(clientX);
    if (edge) {
      taps.reset();
      turnPage(edge);
      return;
    }
    const sentence = sentenceAtPoint(clientX, clientY);
    const single = () => {
      const highlight = highlightAt(clientX, clientY);
      if (highlight) openHighlight(highlight);
      else if (fullscreenRef.current) toggleBars();
    };
    if (sentence && mouse) taps.wait(single, DOUBLE_CLICK_MS);
    else taps.tap(clientX, clientY, single, sentence ? () => playSentence(sentence) : null);
  }, [clearSelection, edgeAt, followLink, fullscreenRef, highlightAt, openHighlight, playSentence, renditionRef, selectionRef, sentenceAtPoint, taps, toggleBars, turnPage]);

  /** What the browser calls a double click, however slow the reader has set it. False when no sentence is there. */
  const doubleClickPage = useCallback((clientX: number, clientY: number): boolean => {
    const sentence = edgeAt(clientX) ? null : sentenceAtPoint(clientX, clientY);
    if (!sentence) return false;
    taps.reset();
    playSentence(sentence);
    return true;
  }, [edgeAt, playSentence, sentenceAtPoint, taps]);

  /** Listen for taps, swipes and arrow keys made on the chapter itself. */
  const attachToDocument = useCallback((contents: EpubContents) => {
    const doc = contents.document;
    let touchStart: { x: number; y: number; at: number } | null = null;
    // When a tap was handled on touchend, the click iOS may still send for it
    // must not be handled again.
    let lastTouchTap = Number.NEGATIVE_INFINITY;
    const tapAt = (clientX: number, clientY: number, mouse: boolean) => {
      const origin = contentsOrigin(contents);
      if (origin) tapPage(origin.left + clientX, origin.top + clientY, mouse);
    };
    const onControl = (target: EventTarget | null) =>
      !!(target as Element | null)?.closest?.("a, button, input, textarea, select, svg");
    const hasSelection = () => doc.getSelection()?.isCollapsed === false;

    doc.addEventListener("click", (event) => {
      if (performance.now() - lastTouchTap < 700 || onControl(event.target)) return;
      if (event.detail === 2) {
        // The browser has selected the word as well, but the pair asks to play from it.
        const origin = contentsOrigin(contents);
        if (origin && doubleClickPage(origin.left + event.clientX, origin.top + event.clientY)) {
          doc.getSelection()?.removeAllRanges();
          return;
        }
      }
      // The end of a drag across the words, which is a selection.
      if (!hasSelection()) tapAt(event.clientX, event.clientY, true);
    });
    doc.addEventListener("touchstart", (event) => {
      const touch = event.touches[0];
      touchStart = touch ? { x: touch.clientX, y: touch.clientY, at: performance.now() } : null;
    }, { passive: true });
    // A paginated chapter is one wide, column-laid-out document. iOS lets a
    // finger drag it sideways (and the page behind it) even with overflow
    // hidden, which tears the page mid-column whenever the reader isn't
    // actively snapping back to the narration. Pages turn by swipe or tap.
    doc.addEventListener("touchmove", (event) => event.preventDefault(), { passive: false });
    doc.addEventListener("touchend", (event) => {
      const start = touchStart;
      const touch = event.changedTouches[0];
      touchStart = null;
      // The finger was choosing words, or is putting a selection away.
      if (!start || !touch || hasSelection()) return;
      const gesture = classifyPageGesture(touch.clientX - start.x, touch.clientY - start.y, performance.now() - start.at);
      // iOS withholds the click for a touch whose move was cancelled (the
      // scroll lock above), and a finger rarely lands perfectly still, so a
      // tap is recognised here rather than waited for as a click.
      if (gesture === "tap") {
        if (onControl(event.target)) return;
        lastTouchTap = performance.now();
        tapAt(touch.clientX, touch.clientY, false);
      } else if (gesture) {
        turnPage(gesture);
      }
    });
    doc.addEventListener("keydown", (event) => {
      if (event.key === "Escape") clearSelection();
      if (event.shiftKey) return; // Extends the selection.
      if (event.key === "ArrowRight" || event.key === "PageDown") {
        event.preventDefault();
        turnPage("next");
      } else if (event.key === "ArrowLeft" || event.key === "PageUp") {
        event.preventDefault();
        turnPage("prev");
      }
    });
  }, [clearSelection, doubleClickPage, tapPage, turnPage]);

  return { tapPage, doubleClickPage, attachToDocument };
}
