/** Foreground-only work should leave no timer running behind a locked screen. */
export function visibleInterval(tick: () => void, delayMs: number, onReturn?: () => void) {
  let next = Date.now() + delayMs;
  let timer: number | undefined;
  function schedule() {
    timer = window.setTimeout(() => {
      if (document.hidden) return;
      next = Date.now() + delayMs;
      schedule();
      tick();
    }, Math.max(0, next - Date.now()));
  }
  function visibilityChanged() {
    window.clearTimeout(timer);
    if (document.hidden) return;
    // An explicit refresh on return starts a new interval. Other polls
    // keep their deadline and catch up once if it passed while hidden.
    if (onReturn) next = Date.now() + delayMs;
    schedule();
    onReturn?.();
  }
  if (!document.hidden) schedule();
  document.addEventListener("visibilitychange", visibilityChanged);
  return () => {
    window.clearTimeout(timer);
    document.removeEventListener("visibilitychange", visibilityChanged);
  };
}
