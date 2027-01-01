import { createContext } from "react";

export const OpenGiftContext = createContext<(() => void) | null>(null);

const listeners = new Set<() => void>();
export function subscribeGiftReceiving(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

/** Receiving book gifts is experimental and off until this device's owner
 * turns it on, either when the first gift link arrives or in Settings. */
const KEY = "operalibre.giftReceiving.v1";

export type GiftReceivingPreference = { enabled(): boolean; set(enabled: boolean): void };

export const deviceGiftReceiving: GiftReceivingPreference = {
  enabled() {
    try { return localStorage.getItem(KEY) === "on"; } catch { return false; }
  },
  set(enabled) {
    try {
      if (enabled) localStorage.setItem(KEY, "on");
      else localStorage.removeItem(KEY);
    } catch { /* The launch boundary can still grant consent for this gift. */ }
    for (const listener of listeners) listener();
  }
};
