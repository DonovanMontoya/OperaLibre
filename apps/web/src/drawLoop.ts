export type DrawLoop = {
  /** Draw on the next frame. Call it whenever something on screen may have changed. */
  wake(): void;
  stop(): void;
};

/**
 * A frame loop that rests. `draw` paints one frame and says whether the next
 * one could look different; once it says no, nothing runs until `wake`.
 */
export function createDrawLoop(draw: (now: number) => boolean): DrawLoop {
  let frame = 0;
  let stopped = false;
  const step = (now: number) => {
    frame = 0;
    if (draw(now)) wake();
  };
  const wake = () => {
    if (!frame && !stopped) frame = window.requestAnimationFrame(step);
  };
  return {
    wake,
    stop() {
      stopped = true;
      window.cancelAnimationFrame(frame);
      frame = 0;
    }
  };
}
