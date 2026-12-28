/** When to ask again for a chapter that could not be read, about a minute in all. */
export const RETRY_WAITS_MS = [1000, 2000, 4000, 8000, 16_000, 30_000];

/** Wait, or stop waiting as soon as the signal is aborted. */
export function pause(milliseconds: number, signal: AbortSignal) {
  return new Promise<void>((resolve) => {
    const finish = () => {
      clearTimeout(timer);
      signal.removeEventListener("abort", finish);
      resolve();
    };
    const timer = setTimeout(finish, milliseconds);
    signal.addEventListener("abort", finish);
    if (signal.aborted) finish();
  });
}
