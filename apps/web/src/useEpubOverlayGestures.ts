import { type RefObject, useCallback, useEffect, useRef } from "react";
import { classifyPageGesture } from "./readerPagination";
import type { PageTurnDirection, PageTurnDrag } from "./readerPageTurn";

export function useEpubOverlayGestures({
  viewerRef,
  beginPageDrag,
  turnPage,
  handleOverlayTap
}: {
  viewerRef: RefObject<HTMLDivElement | null>;
  beginPageDrag: (direction: PageTurnDirection) => PageTurnDrag | null;
  turnPage: (direction: PageTurnDirection) => void;
  handleOverlayTap: (stageX: number, clientX: number, clientY: number) => void;
}) {
  // A horizontal swipe on the overlay turns the page as well.
  const overlaySwipeRef = useRef<{ x: number; y: number; at: number } | null>(null);
  const overlayDragRef = useRef<{ direction: PageTurnDirection; drag: PageTurnDrag } | null>(null);
  // The finger the overlay's gesture belongs to, until it lifts.
  const overlayPointerRef = useRef<number | null>(null);
  const tapzonesRef = useRef<HTMLDivElement | null>(null);

  const beginOverlayGesture = useCallback((clientX: number, clientY: number) => {
    overlaySwipeRef.current = { x: clientX, y: clientY, at: performance.now() };
  }, []);

  // Once the finger is plainly travelling sideways the page lifts and follows
  // it, rather than waiting for the finger to leave before it moves.
  const moveOverlayGesture = useCallback((clientX: number, clientY: number) => {
    const start = overlaySwipeRef.current;
    const width = viewerRef.current?.getBoundingClientRect().width ?? 0;
    if (!start || width <= 0) return;
    const deltaX = clientX - start.x;
    let dragging = overlayDragRef.current;
    if (!dragging) {
      if (Math.abs(deltaX) <= 12 || Math.abs(deltaX) < Math.abs(clientY - start.y) * 1.15) return;
      const direction = deltaX < 0 ? "next" : "prev";
      const drag = beginPageDrag(direction);
      if (!drag) return;
      dragging = overlayDragRef.current = { direction, drag };
    }
    dragging.drag.move((dragging.direction === "next" ? -deltaX : deltaX) / width);
  }, [beginPageDrag, viewerRef]);

  const endOverlayGesture = useCallback(
    (clientX: number, clientY: number) => {
      const start = overlaySwipeRef.current;
      overlaySwipeRef.current = null;
      overlayPointerRef.current = null;
      const dragging = overlayDragRef.current;
      overlayDragRef.current = null;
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
        handleOverlayTap(clientX - stage.left, clientX, clientY);
        return;
      }
    },
    [handleOverlayTap, turnPage, viewerRef]
  );

  const handleOverlayPointerDown = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    overlayPointerRef.current = event.pointerId;
    beginOverlayGesture(event.clientX, event.clientY);
    // Keep the lift on this layer even if the finger ends over the bars.
    try {
      event.currentTarget.setPointerCapture(event.pointerId);
    } catch {
      // Capture is a nicety; the gesture still resolves where it lifts.
    }
  }, [beginOverlayGesture]);

  const handleOverlayPointerMove = useCallback(
    (event: React.PointerEvent<HTMLDivElement>) => moveOverlayGesture(event.clientX, event.clientY),
    [moveOverlayGesture]
  );

  const handleOverlayPointerCancel = useCallback(() => {
    overlayPointerRef.current = null;
    overlaySwipeRef.current = null;
    overlayDragRef.current?.drag.release(false);
    overlayDragRef.current = null;
  }, []);

  const handleOverlayPointerUp = useCallback(
    (event: React.PointerEvent<HTMLDivElement>) => endOverlayGesture(event.clientX, event.clientY),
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
      handleOverlayPointerCancel();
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
      overlayPointerRef.current = event.pointerId;
      beginOverlayGesture(event.clientX, event.clientY);
    };
    const handlePointerMove = (event: PointerEvent) => {
      if (!tracking && strayed(event)) moveOverlayGesture(event.clientX, event.clientY);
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
  }, [beginOverlayGesture, endOverlayGesture, handleOverlayPointerCancel, moveOverlayGesture]);

  return {
    tapzonesRef,
    handleOverlayPointerDown,
    handleOverlayPointerMove,
    handleOverlayPointerUp,
    handleOverlayPointerCancel
  };
}
