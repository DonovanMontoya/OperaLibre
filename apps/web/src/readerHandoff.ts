import { useEffect, useState } from "react";

/**
 * Opening the full-screen reader under the iPad's floating tab bar. The
 * player stays on screen, with the tab bar, while the reader lays out unseen
 * over it; once the book's first page is drawn the reader rises over the
 * whole screen as the bar fades, and the bar is taken away once it has risen.
 * Give a cached page a few frames to appear. Slower loads continue under
 * the reader's own controls so the listener can close it straight away.
 */
export const READER_HANDOFF_CAP_MS = 80;
/** How long the reader takes to rise (`reader-arrive` in styles.css). */
export const READER_RISE_MS = 200;

export type ReaderHandoff = {
  /** The tab bar stays up. */
  tabsVisible: boolean;
  /** The bar is fading out with the rising reader. */
  tabsLeaving: boolean;
  /** The reader is laid out but not yet shown. */
  readerHidden: boolean;
};

/**
 * `pageShown`: the first page is drawn, or the wait ran out. Until then the
 * bar stays and the reader is unseen. From then the reader rises over the
 * player while the bar, still in place, fades with it; taken away at once,
 * the bar left a beat before the reader reached it. `risen`: the rise is
 * over, and the bar goes.
 */
export function readerHandoff(handingOff: boolean, pageShown: boolean, risen: boolean): ReaderHandoff {
  if (!handingOff) return { tabsVisible: false, tabsLeaving: false, readerHidden: false };
  const rising = pageShown && !risen;
  return { tabsVisible: !pageShown || rising, tabsLeaving: rising, readerHidden: !pageShown };
}

let pageDrawn = false;
const listeners = new Set<() => void>();

/** The reader mounted: its page is not drawn yet. */
export function readerPageReset(): void {
  pageDrawn = false;
}

/** The reader's first page is drawn (or it failed and shows why). */
export function readerPageDrawn(): void {
  pageDrawn = true;
  for (const listener of listeners) listener();
}

/** True once the reader's first page is drawn or the wait has run out. */
export function useReaderPageShown(waiting: boolean): boolean {
  const [shown, setShown] = useState(false);
  // Each wait starts unshown in the render that begins it, so a page drawn
  // for the last reader never lets the next one skip its hand-off.
  const [wasWaiting, setWasWaiting] = useState(waiting);
  if (waiting !== wasWaiting) {
    setWasWaiting(waiting);
    if (waiting) setShown(false);
  }
  useEffect(() => {
    if (!waiting) {
      // The last reader's page must not count for the next one, which can
      // begin waiting a commit before it mounts and resets this itself.
      pageDrawn = false;
      setShown(false);
      return;
    }
    const check = () => {
      if (pageDrawn) setShown(true);
    };
    listeners.add(check);
    check();
    const timer = window.setTimeout(() => setShown(true), READER_HANDOFF_CAP_MS);
    return () => {
      listeners.delete(check);
      window.clearTimeout(timer);
    };
  }, [waiting]);
  return waiting && shown;
}
