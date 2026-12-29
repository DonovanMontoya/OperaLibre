import { mockSourceImports } from "./sourceMocks.mjs";

type Listener = (event: Record<string, unknown>) => void;
export const bridge = {
  calls: [] as string[],
  loads: [] as Array<{ positionSeconds: number }>,
  sleepTimers: [] as number[],
  adoptable: {} as Record<string, unknown> | undefined,
  stopResult: undefined as Promise<Record<string, unknown>> | undefined,
  retainListeners: false,
  listeners: new Map<string, Listener[]>()
};
// Loaded in place of Capacitor by the real nativeAudio module.
export const Capacitor = { isNativePlatform: () => true, getPlatform: () => "ios" };
export function registerPlugin() {
  return new Proxy({}, {
    get(_target, method: string) {
      if (method === "then") return undefined;
      if (method === "addListener") return async (name: string, listener: Listener) => {
        const listeners = bridge.listeners.get(name) ?? [];
        listeners.push(listener);
        bridge.listeners.set(name, listeners);
        return { remove: async () => {
          if (bridge.retainListeners) return;
          const current = bridge.listeners.get(name) ?? [];
          bridge.listeners.set(name, current.filter(entry => entry !== listener));
        } };
      };
      if (method === "load") return async (options: { positionSeconds: number }) => {
        bridge.calls.push(method);
        bridge.loads.push(options);
      };
      if (method === "setSleepTimer") return async (options: { seconds: number }) => {
        bridge.calls.push(method);
        bridge.sleepTimers.push(options.seconds);
      };
      return async () => {
        bridge.calls.push(method);
        if (method === "stop") return bridge.stopResult;
        if (method === "getAdoptableSession") return bridge.adoptable;
        if (method === "getSleepTimer") return { remainingSeconds: 0 };
      };
    }
  });
}

mockSourceImports("nativeAudio.ts", {
  "@capacitor/core": `export { Capacitor, registerPlugin } from ${JSON.stringify(import.meta.url)};`,
  "./carPlay": "export const carPlaybackOwnsEngine = () => false;"
});

export class ControlElement extends EventTarget {
  currentTime = 0;
  muted = false;
  volume = 1;
  playbackRate = 1;
  defaultPlaybackRate = 1;
  pause() {}
}

/**
 * attachNativeAudioPlayer takes the real element type. ControlElement carries
 * only what it reads, so this is the one place it stands in for an <audio>.
 */
export const audioElement = (control: ControlElement) => control as unknown as HTMLAudioElement;

export const emit = (name: string, event: Record<string, unknown>) => {
  for (const listener of bridge.listeners.get(name) ?? []) listener(event);
};
