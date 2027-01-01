import { type RefObject, useCallback, useEffect, useRef } from "react";
import { classifyPageGesture } from "./readerPagination";
import type { PageTurnDirection, PageTurnDrag } from "./readerPageTurn";
import { HOLD_MS } from "./readerTaps";

export function useEpubOverlayGestures({
  viewerRef,
  beginPageDrag,
  turnPage,
  tapPage,
  doubleClickPage,
  mouseSelects,
  beginSelection,
  extendSelection,
  finishSelection
}: {
  viewerRef: RefObject<HTMLDivElement | null>;
  beginPageDrag: (direction: PageTurnDirection) => PageTurnDrag | null;
  turnPage: (direction: PageTurnDirection) => void;
  tapPage: (clientX: number, clientY: number, mouse: boolean) => void;
  doubleClickPage: (clientX: number, clientY: number) => void;
  /** Dragging a mouse chooses words, as on any web page, instead of turning the page. */
  mouseSelects: boolean;
  /** A finger resting on the page; false when there is nothing under it to select. */
  beginSelection: (clientX: number, clientY: number) => boolean;
  extendSelection: (clientX: number, clientY: number) => void;
  finishSelection: () => void;
}) {
  // A horizontal swipe on the overlay turns the page as well.
  const overlaySwipeRef = useRef<{ x: number; y: number; at: number } | null>(null);
  const overlayDragRef = useRef<{ direction: PageTurnDirection; drag: PageTurnDrag } | null>(null);
  // The finger the overlay's gesture belongs to, until it lifts.
  const overlayPointerRef = useRef<number | null>(null);
  const tapzonesRef = useRef<HTMLDivElement | null>(null);

  // A finger that rests on the page selects the word under it, and from then
  // until it lifts it chooses words instead of turning pages.
  const holdTimerRef = useRef<number | null>(null);
  const selectingRef = useRef(false);
  const mousePressRef = useRef(false);
  const mouseRef = useRef(false);
  const endHold = useCallback(() => {
    if (holdTimerRef.current !== null) window.clearTimeout(holdTimerRef.current);
    holdTimerRef.current = null;
    const selecting = selectingRef.current;
    selectingRef.current = false;
    if (selecting) finishSelection();
    return selecting;
  }, [finishSelection]);

  const beginOverlayGesture = useCallback((clientX: number, clientY: number) => {
    endHold();
    overlaySwipeRef.current = { x: clientX, y: clientY, at: performance.now() };
    holdTimerRef.current = window.setTimeout(() => {
      holdTimerRef.current = null;
      selectingRef.current = beginSelection(clientX, clientY);
    }, HOLD_MS);
  }, [beginSelection, endHold]);

  // A finger that has moved off is not resting, however long it takes to lift.
  const endHoldOnTravel = useCallback((clientX: number, clientY: number) => {
    const start = overlaySwipeRef.current;
    if (start && !selectingRef.current && Math.hypot(clientX - start.x, clientY - start.y) > 12) endHold();
  }, [endHold]);

  // Once the finger is plainly travelling sideways the page lifts and follows
  // it, rather than waiting for the finger to leave before it moves.
  const moveOverlayGesture = useCallback((clientX: number, clientY: number) => {
    if (selectingRef.current) {
      extendSelection(clientX, clientY);
      return;
    }
    const start = overlaySwipeRef.current;
    const width = viewerRef.current?.getBoundingClientRect().width ?? 0;
    if (!start || width <= 0) return;
    const deltaX = clientX - start.x;
    if (mousePressRef.current) {
      if (Math.hypot(deltaX, clientY - start.y) <= 4) return;
      endHold();
      selectingRef.current = beginSelection(start.x, start.y);
      if (selectingRef.current) extendSelection(clientX, clientY);
      else overlaySwipeRef.current = null;
      return;
    }
    endHoldOnTravel(clientX, clientY);
    let dragging = overlayDragRef.current;
    if (!dragging) {
      if (Math.abs(deltaX) <= 12 || Math.abs(deltaX) < Math.abs(clientY - start.y) * 1.15) return;
      const direction = deltaX < 0 ? "next" : "prev";
      const drag = beginPageDrag(direction);
      if (!drag) return;
      dragging = overlayDragRef.current = { direction, drag };
    }
    dragging.drag.move((dragging.direction === "next" ? -deltaX : deltaX) / width);
  }, [beginPageDrag, beginSelection, endHold, endHoldOnTravel, extendSelection, viewerRef]);

  const endOverlayGesture = useCallback(
    (clientX: number, clientY: number) => {
      const start = overlaySwipeRef.current;
      overlaySwipeRef.current = null;
      overlayPointerRef.current = null;
      const dragging = overlayDragRef.current;
      overlayDragRef.current = null;
      if (endHold()) return;
      const stage = viewerRef.current?.getBoundingClientRect();
      if (dragging) {
        // Far enough, or flicked: the page goes over. Otherwise it is put down.
        const travelled = start ? (dragging.direction === "next" ? start.x - clientX : clientX - start.x) : 0;
        const duration = start ? performance.now() - start.at : 0;
        const flicked = travelled >= 18 && travelled / Math.max(duration, 1) >= 0.35;
        dragging.drag.release(!!stage && stage.width > 0 && (flicked || travelled / stage.width >= 0.3));
        return;
      }
      if (!start || !stage || stage.width === 0) {
        return;
      }
      const deltaX = clientX - start.x;
      const deltaY = clientY - start.y;
      const duration = performance.now() - start.at;
      const gesture = classifyPageGesture(deltaX, deltaY, duration);
      if (gesture === "next" || gesture === "prev") {
        turnPage(gesture);
        return;
      }
      if (gesture === "tap") {
        tapPage(clientX, clientY, mouseRef.current);
      }
    },
    [endHold, tapPage, turnPage, viewerRef]
  );

  const handleOverlayPointerDown = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    // A second finger landing on the page leaves the selection to the first.
    if (selectingRef.current || event.button !== 0) return;
    mouseRef.current = event.pointerType === "mouse";
    mousePressRef.current = mouseSelects && mouseRef.current;
    overlayPointerRef.current = event.pointerId;
    beginOverlayGesture(event.clientX, event.clientY);
    // Keep the lift on this layer even if the finger ends over the bars.
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // Capture is a nicety; the gesture still resolves where it lifts.
    }
  }, [beginOverlayGesture, mouseSelects]);

  // Two quick taps of a finger are told from one here; the browser does it for
  // the mouse, at the speed the reader has chosen.
  const handleOverlayDoubleClick = useCallback((event: React.MouseEvent<HTMLDivElement>) => {
    if (mouseRef.current) doubleClickPage(event.clientX, event.clientY);
  }, [doubleClickPage]);

  const handleOverlayPointerMove = useCallback(
    (event: React.PointerEvent<HTMLDivElement>) => {
      if (!selectingRef.current || event.pointerId === overlayPointerRef.current) moveOverlayGesture(event.clientX, event.clientY);
    },
    [moveOverlayGesture]
  );

  const letGoOfPage = useCallback(() => {
    endHold();
    overlayPointerRef.current = null;
    overlaySwipeRef.current = null;
    overlayDragRef.current?.drag.release(false);
    overlayDragRef.current = null;
  }, [endHold]);

  const handleOverlayPointerCancel = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    if (!selectingRef.current || event.pointerId === overlayPointerRef.current) letGoOfPage();
  }, [letGoOfPage]);

  const handleOverlayPointerUp = useCallback(
    (event: React.PointerEvent<HTMLDivElement>) => {
      if (!selectingRef.current || event.pointerId === overlayPointerRef.current) endOverlayGesture(event.clientX, event.clientY);
    },
    [endOverlayGesture]
  );

  // While a turn is animating, the web view hands the finger to the
  // transition's snapshots, addressed to the root element, instead of to the
  // overlay beneath them. Paging quickly must not lose those touches, so a
  // gesture that starts over the overlay then is resolved as one made on it.
  //
  // The same happens to the rest of a drag the overlay has already captured:
  // its lift, or the system's cancel when the app is left or the device is
  // folded, can arrive at the root. A dragged turn holds the page until it is
  // let go, and every tap meanwhile, the reader's bars included, lands on the
  // root and does nothing, so those must still reach the drag.
  useEffect(() => {
    const root = document.documentElement;
    let tracking = false;
    const strayed = (event: PointerEvent) =>
      event.pointerId === overlayPointerRef.current && !tapzonesRef.current?.contains(event.target as Node | null);
    const letGo = () => {
      tracking = false;
      letGoOfPage();
    };
    const handlePointerDown = (event: PointerEvent) => {
      // A new first finger means the last one has lifted, even if the web
      // view never said so: lay its page down rather than hold it.
      if (event.isPrimary && overlayPointerRef.current !== null && event.pointerId !== overlayPointerRef.current) {
        letGo();
      }
      const zone = tapzonesRef.current?.getBoundingClientRect();
      if (event.target !== root || !root.dataset.pageTurn || !zone
        || event.clientX < zone.left || event.clientX > zone.right
        || event.clientY < zone.top || event.clientY > zone.bottom) {
        return;
      }
      tracking = true;
      mouseRef.current = event.pointerType === "mouse";
      overlayPointerRef.current = event.pointerId;
      beginOverlayGesture(event.clientX, event.clientY);
    };
    const handlePointerMove = (event: PointerEvent) => {
      if (!strayed(event)) return;
      // A swipe made over a running turn is resolved where it lifts, so it
      // only has to stop counting as a finger at rest.
      if (tracking) endHoldOnTravel(event.clientX, event.clientY);
      else moveOverlayGesture(event.clientX, event.clientY);
    };
    const handlePointerUp = (event: PointerEvent) => {
      if (!tracking && !strayed(event)) return;
      tracking = false;
      endOverlayGesture(event.clientX, event.clientY);
    };
    const handlePointerCancel = (event: PointerEvent) => {
      if (tracking || strayed(event)) letGo();
    };
    const handleVisibilityChange = () => {
      if (document.visibilityState === "hidden") letGo();
    };
    document.addEventListener("pointerdown", handlePointerDown, true);
    document.addEventListener("pointermove", handlePointerMove, true);
    document.addEventListener("pointerup", handlePointerUp, true);
    document.addEventListener("pointercancel", handlePointerCancel, true);
    document.addEventListener("visibilitychange", handleVisibilityChange);
    return () => {
      document.removeEventListener("pointerdown", handlePointerDown, true);
      document.removeEventListener("pointermove", handlePointerMove, true);
      document.removeEventListener("pointerup", handlePointerUp, true);
      document.removeEventListener("pointercancel", handlePointerCancel, true);
      document.removeEventListener("visibilitychange", handleVisibilityChange);
    };
  }, [beginOverlayGesture, endHoldOnTravel, endOverlayGesture, letGoOfPage, moveOverlayGesture]);
  useEffect(() => () => { endHold(); }, [endHold]);

  return {
    tapzonesRef,
    handleOverlayDoubleClick,
    handleOverlayPointerDown,
    handleOverlayPointerMove,
    handleOverlayPointerUp,
    handleOverlayPointerCancel
  };
}
