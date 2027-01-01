import { BookOpenText, Copy, Highlighter, NotebookPen, Play, Quote } from "lucide-react";
import { type PointerEvent, type RefObject, useLayoutEffect, useRef, useState } from "react";
import type { DictionaryEntry } from "./bookDictionary";
import { blockOf, rangeTextRects } from "./epub/rangeText.ts";
import { contentsOrigin, type ReaderSelection, type SelectionEdge } from "./useReaderSelection";

type Box = { left: number; top: number; width: number; height: number };
type Geometry = {
  boxes: Box[];
  /** Where each handle's line meets the text; null when that end is on another page. */
  start: { left: number; top: number; height: number } | null;
  end: { left: number; top: number; height: number } | null;
  bar: { left: number; top: number };
};

const BAR_GAP = 14;
/** Room under the last line for its handle. */
const HANDLE_ROOM = 30;
const EDGE = 8;

function measure(selection: ReaderSelection, stage: DOMRect, layer: HTMLElement, bar: HTMLElement | null): Geometry | null {
  const origin = contentsOrigin(selection.contents);
  if (!origin) return null;
  const own = layer.getBoundingClientRect();
  const all = rangeTextRects(selection.range).map((rect) => ({
    left: rect.left + origin.left - own.left,
    top: rect.top + origin.top - own.top,
    width: rect.width,
    height: rect.height
  }));
  const page = { left: stage.left - own.left, right: stage.right - own.left };
  const onPage = (box: Box) => box.left < page.right - 1 && box.left + box.width > page.left + 1;
  const boxes = all.filter(onPage);
  if (boxes.length === 0) return null;
  const block = blockOf(selection.range.startContainer);
  const rtl = !!block && selection.contents.window.getComputedStyle(block).direction === "rtl";
  const first = all[0];
  const last = all[all.length - 1];
  const top = Math.min(...boxes.map((box) => box.top));
  const bottom = Math.max(...boxes.map((box) => box.top + box.height));
  const left = Math.min(...boxes.map((box) => box.left));
  const right = Math.max(...boxes.map((box) => box.left + box.width));
  const barWidth = bar?.offsetWidth ?? 0;
  const barHeight = bar?.offsetHeight ?? 0;
  const above = top - barHeight - BAR_GAP;
  const below = bottom + (selection.drawn ? HANDLE_ROOM : BAR_GAP);
  return {
    boxes,
    start: onPage(first) ? { left: rtl ? first.left + first.width : first.left, top: first.top, height: first.height } : null,
    end: onPage(last) ? { left: rtl ? last.left : last.left + last.width, top: last.top, height: last.height } : null,
    bar: {
      // Beside the page there may be playback buttons, which it must not reach under.
      left: Math.max(EDGE, Math.min(Math.min(own.width - EDGE, page.right) - barWidth, (left + right - barWidth) / 2)),
      top: above >= EDGE ? above : Math.min(below, own.height - barHeight - EDGE)
    }
  };
}

/** The selected words, a handle at each end, and what can be done with them. */
export function EpubSelectionLayer({
  selection,
  viewerRef,
  layoutKey,
  copied,
  definition,
  onDefinition,
  onLookUp,
  onGrab,
  onDrag,
  onRelease,
  onHighlight,
  onNote,
  onQuote,
  onCopy,
  onPlay
}: {
  selection: ReaderSelection;
  viewerRef: RefObject<HTMLDivElement | null>;
  /** Changes whenever the page under the selection moves. */
  layoutKey: string;
  copied: boolean;
  /** What this book means by the selected word. */
  definition: DictionaryEntry | null;
  onDefinition: () => void;
  /** Opens the device's own dictionary, where there is one. */
  onLookUp: (() => void) | null;
  onGrab: (edge: SelectionEdge, clientX: number, clientY: number) => void;
  onDrag: (clientX: number, clientY: number) => void;
  onRelease: () => void;
  onHighlight: () => void;
  onNote: () => void;
  onQuote: () => void;
  onCopy: () => void;
  onPlay: (() => void) | null;
}) {
  const layerRef = useRef<HTMLDivElement | null>(null);
  const barRef = useRef<HTMLDivElement | null>(null);
  const [geometry, setGeometry] = useState<Geometry | null>(null);
  useLayoutEffect(() => {
    const stage = viewerRef.current?.getBoundingClientRect();
    const layer = layerRef.current;
    setGeometry(stage && layer ? measure(selection, stage, layer, barRef.current) : null);
  }, [definition, layoutKey, onLookUp, onPlay, selection, viewerRef]);

  const handle = (edge: SelectionEdge) => {
    const place = geometry?.[edge];
    return selection.drawn && place ? (
      <span
        className={`epub-selection-handle ${edge}`}
        style={{ left: place.left, top: place.top, height: place.height }}
        onPointerDown={(event: PointerEvent<HTMLSpanElement>) => {
          event.preventDefault();
          event.currentTarget.setPointerCapture(event.pointerId);
          onGrab(edge, event.clientX, event.clientY);
        }}
        onPointerMove={(event) => {
          if (event.currentTarget.hasPointerCapture(event.pointerId)) onDrag(event.clientX, event.clientY);
        }}
        onPointerUp={onRelease}
        onPointerCancel={onRelease}
      >
        <i />
      </span>
    ) : null;
  };

  return (
    <div className="epub-selection" ref={layerRef} onContextMenu={(event) => event.preventDefault()}>
      {selection.drawn ? geometry?.boxes.map((box) => (
        <span className="epub-selection-box" aria-hidden="true" key={`${box.left}:${box.top}`} style={box} />
      )) : null}
      {handle("start")}
      {handle("end")}
      <div
        className="epub-selection-bar"
        ref={barRef}
        role="toolbar"
        aria-label="Selected text"
        style={geometry ? geometry.bar : undefined}
        hidden={selection.moving}
        data-placed={geometry ? "" : undefined}
        // Keeps the browser's own selection from collapsing under the press.
        onPointerDown={(event) => event.preventDefault()}
        onMouseDown={(event) => event.preventDefault()}
      >
        {definition ? (
          <button type="button" className="epub-definition" onClick={onDefinition}>
            <strong>{definition.term}</strong>
            <span>{definition.definition || "The book explains this, but it may give the story away."}</span>
          </button>
        ) : null}
        <div className="epub-selection-actions">
          <button type="button" onClick={onHighlight}><Highlighter size={18} /><span>Highlight</span></button>
          <button type="button" onClick={onNote}><NotebookPen size={18} /><span>Note</span></button>
          <button type="button" onClick={onQuote}><Quote size={18} /><span>Quote</span></button>
          <button type="button" onClick={onCopy}><Copy size={18} /><span aria-live="polite">{copied ? "Copied" : "Copy"}</span></button>
          {onLookUp ? <button type="button" onClick={onLookUp}><BookOpenText size={18} /><span>Look up</span></button> : null}
          {onPlay ? <button type="button" onClick={onPlay}><Play size={18} /><span>Play</span></button> : null}
        </div>
      </div>
    </div>
  );
}
