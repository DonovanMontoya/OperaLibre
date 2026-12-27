import { useSyncExternalStore } from "react";

/**
 * The owner's quick start switch, as the server last reported it. Off until a
 * server says otherwise, so an older or unreachable server never turns it on.
 */
let allowed = false;
const listeners = new Set<() => void>();

export function setQuickStartAllowed(next: boolean) {
  if (next === allowed) return;
  allowed = next;
  for (const listener of listeners) listener();
}

export function useQuickStartAllowed(): boolean {
  return useSyncExternalStore(
    (listener) => { listeners.add(listener); return () => { listeners.delete(listener); }; },
    () => allowed
  );
}
