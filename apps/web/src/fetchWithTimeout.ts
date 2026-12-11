/**
 * Fetch and read the response under a timeout. Until the headers arrive it is
 * a deadline, so an unreachable server fails fast. After that it is an idle
 * timeout that every arriving piece of the body restarts: a large listing on a
 * weak link keeps loading for as long as bytes keep coming, where one deadline
 * over the whole body would abort it and start again from nothing. The body is
 * still read inside the timeout: a server that sends headers and then stalls
 * would otherwise leave `response.json()` pending forever.
 */
export async function fetchWithTimeout<T>(
  url: string,
  init: RequestInit | undefined,
  read: (response: Response) => Promise<T>,
  timeoutMs: number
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
    restartTimer();
    return await read(withBodyProgress(response, restartTimer));
  } finally {
    window.clearTimeout(timer);
    init?.signal?.removeEventListener("abort", abort);
  }
}

/**
 * The same response, calling `progressed` as each piece of its body is read.
 * A response with no body (204, 304) is returned as it is.
 */
function withBodyProgress(response: Response, progressed: () => void): Response {
  if (!response.body || typeof TransformStream === "undefined" || !(response instanceof Response)) return response;
  const body = response.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, stream) {
      progressed();
      stream.enqueue(chunk);
    }
  }));
  return new Response(body, { status: response.status, statusText: response.statusText, headers: response.headers });
}
