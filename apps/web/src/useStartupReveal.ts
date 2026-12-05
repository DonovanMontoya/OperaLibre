import { useCallback, useEffect, useRef, useState } from "react";

export function useStartupReveal({
  native
}: {
  native: boolean;
}) {
  // Authentication can be restored synchronously, but the native destination
  // and playback position depend on cached state. Keep the launch surface
  // visible until both are coherent so neither the default Shelf nor the
  // first track at 0:00 flashes on the way to a restored session.
  const [startupViewReady, setStartupViewReady] = useState(!native);
  const startupViewReadyRef = useRef(!native);
  const startupProgressAppliedRef = useRef(false);
  const startupRevealFrameRef = useRef<number | null>(null);
  const scheduleStartupReveal = useCallback(() => {
    if (!native || startupViewReadyRef.current || startupRevealFrameRef.current !== null) return;
    startupRevealFrameRef.current = window.requestAnimationFrame(() => {
      startupRevealFrameRef.current = window.requestAnimationFrame(() => {
        startupRevealFrameRef.current = null;
        startupViewReadyRef.current = true;
        setStartupViewReady(true);
      });
    });
  }, [native]);
  useEffect(() => () => {
    if (startupRevealFrameRef.current !== null) {
      window.cancelAnimationFrame(startupRevealFrameRef.current);
      startupRevealFrameRef.current = null;
    }
  }, []);

  return {
    scheduleStartupReveal,
    setStartupViewReady,
    startupProgressAppliedRef,
    startupViewReady,
    startupViewReadyRef
  };
}
