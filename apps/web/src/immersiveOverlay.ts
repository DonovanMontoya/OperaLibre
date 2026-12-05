// Full-screen web overlays that the native tab bar must not sit on top of.
// UIKit draws the bar above the web view, so a page that covers the screen
// has to ask for it to be hidden while it is open.
import { useEffect, useSyncExternalStore } from "react";

let open = 0;
const listeners = new Set<() => void>();

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function notify() {
  for (const listener of listeners) listener();
}

/** Whether any immersive overlay is open now. */
export function useImmersiveOverlayOpen(): boolean {
  return useSyncExternalStore(subscribe, () => open > 0, () => false);
}

/** Mark the calling component as an immersive overlay while `active`. */
export function useImmersiveOverlay(active: boolean) {
  useEffect(() => {
    if (!active) return;
    open += 1;
    notify();
    return () => {
      open -= 1;
      notify();
    };
  }, [active]);
}

// An overlay with its own sound asks the app to pause the audiobook first,
// rather than playing over it. The app registers how to do that.
let pauseBook: (() => void) | null = null;

export function useBookPauseHandler(handler: () => void) {
  useEffect(() => {
    pauseBook = handler;
    return () => {
      if (pauseBook === handler) pauseBook = null;
    };
  }, [handler]);
}

export function pauseBookForOverlay() {
  pauseBook?.();
}
