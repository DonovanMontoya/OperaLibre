/**
 * Fetch and read the response under a timeout. The body is read inside the
 * timeout too: a server that sends headers and then stalls would otherwise
 * leave `response.json()` pending forever.
 *
 * "deadline" is one limit over the whole exchange. "idle" is for large bodies:
 * a deadline until the headers arrive, so an unreachable server fails fast,
 * then a timeout that every arriving piece of the body restarts. A large
 * listing on a weak link keeps loading for as long as bytes keep coming, where
 * one deadline would abort it and start again from nothing. Idle reads go
 * through a stream of their own, so the response loses its `url` and the
 * browser's tools may not show its body; small answers keep the deadline.
 */
export type TimeoutMode = "deadline" | "idle";

export async function fetchWithTimeout<T>(
  url: string,
  init: RequestInit | undefined,
  read: (response: Response) => Promise<T>,
  timeoutMs: number,
  mode: TimeoutMode = "deadline"
): Promise<T> {
  const controller = new AbortController();
  let timer = window.setTimeout(() => controller.abort(), timeoutMs);
  const restartTimer = () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => controller.abort(), timeoutMs);
  };
  const abort = () => controller.abort();
  // An already-aborted signal never fires "abort" again.
  if (init?.signal?.aborted) controller.abort();
  init?.signal?.addEventListener("abort", abort, { once: true });
  try {
    const response = await fetch(url, { ...init, signal: controller.signal });
    if (mode !== "idle") return await read(response);
    restartTimer();
    return await read(withBodyProgress(response, restartTimer));
  } finally {
    window.clearTimeout(timer);
    init?.signal?.removeEventListener("abort", abort);
  }
}

/**
 * The same response, calling `progressed` as each piece of its body is read.
 * A response with no body (204, 304) is returned as it is. Chromium still
 * hands those an empty stream, and building a Response with a body and one of
 * those statuses throws, so the status decides, not the stream.
 */
const BODILESS_STATUSES = new Set([101, 103, 204, 205, 304]);

export function withBodyProgress(response: Response, progressed: () => void): Response {
  if (
    !response.body
    || BODILESS_STATUSES.has(response.status)
    || typeof TransformStream === "undefined"
    || !(response instanceof Response)
  ) return response;
  const body = response.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, stream) {
      progressed();
      stream.enqueue(chunk);
    }
  }));
  return new Response(body, { status: response.status, statusText: response.statusText, headers: response.headers });
}
