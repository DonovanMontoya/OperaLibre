/**
 * An HTTP error the server actually answered with, as opposed to a request
 * that never reached it. Lives apart from `api.ts` so modules that only need
 * to recognize the error can do so without importing the whole API module.
 */
export class ApiError extends Error {
  status: number;
  /**
   * Seconds the server asked the client to wait before asking again, from a
   * `Retry-After` header. Only the server sets it: a 503 from a proxy whose
   * upstream is down carries none, so its presence tells "the server is up
   * but not ready" apart from "nothing answered".
   */
  retryAfterSeconds?: number;
  constructor(message: string, status: number, retryAfterSeconds?: number) {
    super(message);
    this.status = status;
    this.retryAfterSeconds = retryAfterSeconds;
  }
}

/**
 * Whether a 404 means the server lacks the route, as an older server does.
 * The server answers "Book not found" for a book it has not listed yet, such
 * as during a startup scan; that says nothing about which features it has.
 */
export function isMissingRoute(error: unknown): boolean {
  return error instanceof ApiError && error.status === 404 && error.message !== "Book not found";
}

/** Whether a refused save can never succeed, so keeping it queued is pointless. */
export function saveWasRejected(error: unknown): boolean {
  return error instanceof ApiError && [400, 409, 413, 422].includes(error.status);
}

/**
 * The server cannot find the book something was saved in: it left the library,
 * its folder is briefly unmounted, or the reader lost access. Only what belongs
 * to that book has to wait.
 */
export function bookUnavailable(error: unknown): boolean {
  return error instanceof ApiError && (error.status === 403 || error.status === 404);
}
