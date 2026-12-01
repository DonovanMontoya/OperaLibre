/** The picker commits a replacement only when its writable stream closes.
 * A failed or cancelled pipe aborts it, preserving any previous copy. */
export async function writeKoboEpub(
  response: Response,
  file: { createWritable(): Promise<WritableStream<Uint8Array>> },
  signal: AbortSignal,
  progress: (percent: number | null) => void
) {
  if (!response.ok) {
    const error: unknown = await response.json().catch(() => null);
    const message = typeof error === "object" && error !== null && "message" in error && typeof error.message === "string"
      ? error.message : "Could not download this book.";
    throw new Error(message);
  }
  if (!response.body || response.headers.get("Content-Type")?.split(";")[0] !== "application/epub+zip") {
    throw new Error("The server did not return a read-along EPUB.");
  }
  const size = response.headers.has("Content-Encoding") ? 0 : Number(response.headers.get("Content-Length"));
  let bytes = 0;
  let percent: number | null = null;
  progress(null);
  const meter = new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, controller) {
      bytes += chunk.byteLength;
      const next = size > 0 ? Math.min(99, Math.floor(100 * bytes / size)) : null;
      if (next !== percent) { percent = next; progress(next); }
      controller.enqueue(chunk);
    },
    flush() {
      if (!bytes || (size > 0 && bytes !== size)) throw new Error("The download ended before the EPUB was complete. Try again.");
    }
  });
  const destination = await file.createWritable();
  await response.body.pipeThrough(meter).pipeTo(destination, { signal });
}
