import { useLayoutEffect, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { SheetPresence } from "./SheetPresence";
import { useModalFocus } from "./useModalFocus";

type ShelfMenuProps = {
  anchor: HTMLButtonElement | null;
  label: string;
  onClose: () => void;
  children: ReactNode;
  popover?: boolean;
};

/**
 * Stays mounted while its trigger is, so a closing menu plays its entrance
 * backwards (see SheetPresence) instead of vanishing in one frame.
 */
export function ShelfMenuLayer({ open, ...menu }: ShelfMenuProps & { open: boolean }) {
  return createPortal(
    <SheetPresence>{open ? <ShelfMenu {...menu} /> : null}</SheetPresence>,
    document.body
  );
}

function ShelfMenu({ anchor, label, onClose, children, popover = false }: ShelfMenuProps) {
  // The dialog spans the scrim as well as the card, so VoiceOver, which keeps
  // to an aria-modal dialog, can still reach "Close menu".
  const layer = useModalFocus<HTMLDivElement>(onClose);
  const panel = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const element = panel.current;
    if (!anchor || !element) return;
    const position = () => {
      const { bottom, right } = anchor.getBoundingClientRect();
      element.style.setProperty("--shelf-menu-top", `${bottom + 8}px`);
      element.style.setProperty("--shelf-menu-end", `${document.documentElement.clientWidth - right}px`);
      if (element.querySelector(".user-menu-account") && document.querySelector(".native-shell.device-ipad")) {
        clearShelfControls(element, anchor.closest(".library-pane"));
      }
    };
    position();
    const observer = new ResizeObserver(position);
    const pane = anchor.closest(".library-pane");
    observer.observe(document.documentElement);
    observer.observe(anchor);
    if (pane) observer.observe(pane);
    window.addEventListener("operalibre:viewportchange", position);
    document.addEventListener("scroll", position, true);
    return () => {
      observer.disconnect();
      window.removeEventListener("operalibre:viewportchange", position);
      document.removeEventListener("scroll", position, true);
    };
  }, [anchor]);

  // The open Duo draws the card's first frame late, after its entrance has
  // all but run, so the card arrived whole. Its entrance waits at the first
  // frame until frames are coming steadily (never longer than a moment).
  useLayoutEffect(() => {
    const element = panel.current;
    const root = document.documentElement;
    if (!element || !root.dataset.foldAxis || root.dataset.foldPosture === "closed") return;
    const animations = element.getAnimations?.() ?? [];
    if (animations.length === 0) return;
    for (const animation of animations) animation.pause();
    const until = performance.now() + 200;
    let last = performance.now();
    let frames = 0;
    let frame = 0;
    const play = () => {
      for (const animation of animations) if (animation.playState === "paused") animation.play();
    };
    const step = (time: number) => {
      const interval = time - last;
      last = time;
      frames += 1;
      if ((frames >= 2 && interval < 25) || performance.now() >= until) play();
      else frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => {
      cancelAnimationFrame(frame);
      play();
    };
  }, []);

  return (
    <div ref={layer} tabIndex={-1} className="user-menu-layer shelf-menu-layer" role="dialog" aria-modal="true" aria-label={label}>
      <button type="button" className="user-menu-scrim" aria-label="Close menu" tabIndex={-1} onClick={onClose} />
      <div ref={panel} className={`shelf-menu-card${popover ? " is-popover" : ""}`}>
        {children}
      </div>
    </div>
  );
}

// How far the iPad's account card may grow to take in a control it would
// otherwise cut. Further than that it would read as a different card.
const CLEAR_GROW_LIMIT = 80;

/**
 * The iPad's account card hangs over the Shelf's header. Where its edge
 * would cut through a control (the sort chip beside Filters, an Up next
 * row's buttons), the card grows a little to cover it whole, so no half a
 * button shows at its edge. Measured on layout boxes, not the entrance's
 * transform.
 */
function clearShelfControls(card: HTMLElement, pane: Element | null) {
  card.style.removeProperty("--shelf-menu-width");
  card.style.removeProperty("min-height");
  if (!pane) return;
  const controls = [...pane.querySelectorAll<HTMLElement>("button, a[href], input, select, .continue-reading-row")]
    .map((control) => control.getBoundingClientRect())
    .filter((rect) => rect.width > 0 && rect.height > 0);
  const top = card.offsetTop;
  const right = card.offsetLeft + card.offsetWidth;
  const startLeft = card.offsetLeft;
  const startBottom = top + card.offsetHeight;
  let left = startLeft;
  let bottom = startBottom;
  // Each edge grows at most the limit in all, so the card keeps its place.
  for (let pass = 0; pass < 4; pass += 1) {
    let moved = false;
    for (const rect of controls) {
      if (rect.right <= left || rect.left >= right || rect.bottom <= top || rect.top >= bottom) continue;
      // A card resting a few points over a row's top edge already reads as
      // lying on it; only a real cut is worth growing for.
      if (rect.bottom > bottom && bottom - rect.top > 16 && rect.bottom + 8 - startBottom <= CLEAR_GROW_LIMIT) {
        bottom = rect.bottom + 8;
        moved = true;
      }
      if (rect.left < left && startLeft - (rect.left - 8) <= CLEAR_GROW_LIMIT) {
        left = rect.left - 8;
        moved = true;
      }
    }
    if (!moved) break;
  }
  if (left < startLeft) card.style.setProperty("--shelf-menu-width", `${right - left}px`);
  if (bottom > startBottom) card.style.setProperty("min-height", `${bottom - top}px`);
}
