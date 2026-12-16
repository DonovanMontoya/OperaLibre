// Filled in by the init script in library.spec.ts.
interface PerformanceTimingProbe {
  frames: number[];
  collecting: boolean;
  firstRowsMs?: number;
  clearSearchMs?: number;
  playToClockMs?: number;
}

interface Window {
  __performanceTiming?: PerformanceTimingProbe;
}
