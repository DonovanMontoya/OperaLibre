// Browsers, Safari above all, only let audio start inside the tap that asked
// for it. The Wrapped story is loaded lazily, after that tap has ended, so the
// button that opens it unlocks a context here first and the story takes it.
// Kept apart from the soundtrack so the main bundle carries only this.

// One context serves every showing for the life of the page. It is suspended,
// never closed, between showings: a closed context cannot be reused, and a new
// one made outside a tap may stay silent on iOS.
let shared: AudioContext | null = null;
let releaseTimer: number | undefined;

function contextClass(): typeof AudioContext | undefined {
  return window.AudioContext ?? (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
}

function ensureContext(): AudioContext | null {
  if (shared && shared.state !== "closed") return shared;
  const Context = contextClass();
  if (!Context) return null;
  try {
    shared = new Context({ latencyHint: "interactive" });
  } catch {
    shared = null;
  }
  return shared;
}

/** Call from the click handler that opens Wrapped. */
export function unlockWrappedAudio() {
  const context = ensureContext();
  if (!context) return;
  try {
    // A silent blip inside the gesture is what Safari counts as consent.
    const blip = context.createBuffer(1, 1, context.sampleRate);
    const source = context.createBufferSource();
    source.buffer = blip;
    source.connect(context.destination);
    source.start();
    void context.resume();
  } catch {
    // The story still plays; the music may wait for the next tap.
  }
}

/** The shared context, unlocked if a tap got to it first. */
export function takeWrappedAudioContext(): AudioContext | null {
  window.clearTimeout(releaseTimer);
  return ensureContext();
}

/** Done with the context: suspend it once the fade-out has finished. */
export function releaseWrappedAudioContext(afterMs: number) {
  window.clearTimeout(releaseTimer);
  releaseTimer = window.setTimeout(() => void shared?.suspend().catch(() => undefined), afterMs);
}
