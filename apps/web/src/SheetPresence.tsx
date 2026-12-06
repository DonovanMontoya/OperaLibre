import { useEffect, useState, type ReactNode } from "react";

/** Matches the exit keyframes under `.sheet-presence[data-closing]`. */
const SHEET_EXIT_MS = 200;

function sheetsAnimate(): boolean {
  return document.documentElement.classList.contains("native-app")
    && !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

/**
 * Holds a native sheet on screen after it closes, long enough to play its
 * entrance backwards, so a sheet that slid up does not vanish in one frame.
 * The sheet left behind is inert, and a shield over the screen swallows taps
 * until it has gone: a tap on the closing sheet must neither reach its
 * chapter rows nor fall through to the seek bar underneath. A new sheet
 * replaces it at once.
 */
export function SheetPresence({ children }: { children: ReactNode }) {
  const [previous, setPrevious] = useState<ReactNode>(children);
  const [leaving, setLeaving] = useState<ReactNode>(null);
  if (children !== previous) {
    setPrevious(children);
    setLeaving(!children && previous && sheetsAnimate() ? previous : null);
  }

  useEffect(() => {
    if (!leaving) return;
    const timer = window.setTimeout(() => setLeaving(null), SHEET_EXIT_MS);
    return () => window.clearTimeout(timer);
  }, [leaving]);

  const closing = !children && !!leaving;
  return (
    <div className="sheet-presence" data-closing={closing ? "" : undefined}>
      <div className="sheet-presence-content" inert={closing || undefined}>{children || leaving}</div>
      {closing ? <div className="sheet-presence-shield" aria-hidden="true" /> : null}
    </div>
  );
}
