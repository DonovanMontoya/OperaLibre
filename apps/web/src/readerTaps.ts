/** How long a still finger rests on the page before it selects the word under it. */
export const HOLD_MS = 450;
/** A second tap this soon, and this near, makes a pair. */
export const DOUBLE_TAP_MS = 300;
/** A mouse click waits this long for the browser to call it half of a double click. */
export const DOUBLE_CLICK_MS = 500;
const DOUBLE_TAP_REACH_PX = 32;

type Tap = { x: number; y: number; at: number };

function isDoubleTap(first: Tap | null, second: Tap): boolean {
  return !!first
    && second.at - first.at <= DOUBLE_TAP_MS
    && Math.hypot(second.x - first.x, second.y - first.y) <= DOUBLE_TAP_REACH_PX;
}

/**
 * Tells one tap from two. A single tap is acted on once the time for a second
 * has passed, or at once when a second would mean nothing there.
 */
export function createTapCounter(clock: () => number = () => performance.now()) {
  let last: Tap | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const reset = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    last = null;
  };
  /** Act unless another tap comes first. */
  const wait = (single: () => void, ms: number) => {
    reset();
    timer = setTimeout(() => {
      reset();
      single();
    }, ms);
  };
  return {
    reset,
    wait,
    tap(x: number, y: number, single: () => void, double: (() => void) | null) {
      const tap = { x, y, at: clock() };
      const paired = isDoubleTap(last, tap);
      // A tap elsewhere replaces one still waiting; only the last one counts.
      reset();
      if (!double) {
        single();
      } else if (paired) {
        double();
      } else {
        wait(single, DOUBLE_TAP_MS);
        last = tap;
      }
    }
  };
}
