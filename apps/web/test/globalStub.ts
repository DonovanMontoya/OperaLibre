// Node has no `document` or `window`, so tests install a small stand-in for
// the browser global the code under test reads. The stand-in only carries the
// members that code touches, which is why it is an object rather than the DOM
// type; defineProperty takes it without a cast.
export type BrowserGlobal = "document" | "window" | "navigator" | "MediaMetadata" | "MessageChannel";

/** Installs `value` as `globalThis[name]` and returns a function that puts the previous value back. */
export function stubGlobal(name: BrowserGlobal, value: object | undefined): () => void {
  const previous = Object.getOwnPropertyDescriptor(globalThis, name);
  Object.defineProperty(globalThis, name, { value, configurable: true, writable: true, enumerable: true });
  return () => {
    if (previous) Object.defineProperty(globalThis, name, previous);
    else Reflect.deleteProperty(globalThis, name);
  };
}
