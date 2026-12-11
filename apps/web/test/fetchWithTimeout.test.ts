import assert from "node:assert/strict";
import test from "node:test";
import { fetchWithTimeout, withBodyProgress } from "../src/fetchWithTimeout.ts";

// A manual clock: timers run only when the test advances it.
function clock() {
  let now = 0;
  let nextId = 0;
  const timers = new Map<number, { at: number; run: () => void }>();
  Object.assign(globalThis, {
    window: {
      setTimeout(run: () => void, delay: number) { timers.set(++nextId, { at: now + delay, run }); return nextId; },
      clearTimeout(id: number) { timers.delete(id); }
    }
  });
  return {
    advance(ms: number) {
      now += ms;
      for (const [id, timer] of [...timers]) {
        if (timer.at > now) continue;
        timers.delete(id);
        timer.run();
      }
    },
    pending: () => timers.size
  };
}

const settle = async () => { for (let i = 0; i < 10; i += 1) await new Promise(resolve => setImmediate(resolve)); };

// Like a real fetch, aborting the request errors a body still being read.
function streamingServer(t: { mock: { method: typeof test.mock.method } }) {
  let send!: (text: string) => void;
  let finish!: () => void;
  let answer!: () => void;
  let signal: AbortSignal | undefined;
  t.mock.method(globalThis, "fetch", (_url: string, init: RequestInit) => new Promise<Response>((resolve, reject) => {
    signal = init.signal ?? undefined;
    const body = new ReadableStream<Uint8Array>({
      start(stream) {
        send = (text) => stream.enqueue(new TextEncoder().encode(text));
        finish = () => stream.close();
        signal?.addEventListener("abort", () => {
          try { stream.error(new DOMException("The operation was aborted.", "AbortError")); } catch { /* closed */ }
        });
      }
    });
    signal?.addEventListener("abort", () => reject(new DOMException("The operation was aborted.", "AbortError")));
    answer = () => resolve(new Response(body, { status: 200, headers: { "Content-Type": "application/json" } }));
  }));
  return {
    answer: () => answer(),
    send: (text: string) => send(text),
    finish: () => finish(),
    aborted: () => signal?.aborted === true
  };
}

test("a body that keeps arriving finishes even when it takes longer than the timeout", async (t) => {
  const time = clock();
  const server = streamingServer(t);
  const result = fetchWithTimeout("/api/books", undefined, response => response.json(), 8_000, "idle");
  await settle();
  time.advance(7_000);
  server.answer();
  await settle();
  const pieces = ["[", "1,", "2,", "3,", "4,", "5", "]"];
  for (const piece of pieces) {
    time.advance(6_000);
    server.send(piece);
    await settle();
  }
  server.finish();
  assert.deepEqual(await result, [1, 2, 3, 4, 5]);
  assert.equal(server.aborted(), false, "42 s in total, never 8 s without a byte");
  assert.equal(time.pending(), 0);
});

test("a body that stops arriving is aborted after the timeout", async (t) => {
  const time = clock();
  const server = streamingServer(t);
  const result = fetchWithTimeout("/api/books", undefined, response => response.json(), 8_000, "idle");
  await settle();
  server.answer();
  await settle();
  server.send("[1,");
  await settle();
  time.advance(7_999);
  assert.equal(server.aborted(), false);
  time.advance(1);
  assert.equal(server.aborted(), true);
  await assert.rejects(result, (error: unknown) => error instanceof DOMException && error.name === "AbortError");
});

test("headers that never arrive still fail at the deadline", async (t) => {
  const time = clock();
  const server = streamingServer(t);
  const result = fetchWithTimeout("/api/books", undefined, response => response.json(), 8_000, "idle");
  await settle();
  time.advance(8_000);
  assert.equal(server.aborted(), true);
  await assert.rejects(result, (error: unknown) => error instanceof DOMException && error.name === "AbortError");
});

test("the caller can still cancel while the body is arriving", async (t) => {
  clock();
  const server = streamingServer(t);
  const caller = new AbortController();
  const result = fetchWithTimeout("/api/books/1/sync", { signal: caller.signal }, response => response.json(), 30_000, "idle");
  await settle();
  server.answer();
  await settle();
  server.send("{");
  await settle();
  caller.abort();
  assert.equal(server.aborted(), true);
  await assert.rejects(result, (error: unknown) => error instanceof DOMException && error.name === "AbortError");
});

test("a response with no body is handed over unchanged", async (t) => {
  clock();
  const notModified = new Response(null, { status: 304, headers: { ETag: "\"v1\"" } });
  t.mock.method(globalThis, "fetch", async () => notModified);
  const seen = await fetchWithTimeout("/api/books", undefined, async response => response, 8_000, "idle");
  assert.equal(seen, notModified);
});

// Chromium gives a 304 an empty stream, and a Response built with a body and
// that status throws. Node's Response cannot be made that way, so stand in.
test("a not-modified answer that carries an empty stream is handed over unchanged", () => {
  const notModified = Object.create(Response.prototype, {
    status: { value: 304 },
    body: { value: new ReadableStream<Uint8Array>({ start: stream => stream.close() }) }
  }) as Response;
  assert.equal(withBodyProgress(notModified, () => undefined), notModified);
});

test("without the idle mode the timeout is one deadline over headers and body", async (t) => {
  const time = clock();
  const server = streamingServer(t);
  const seen: Response[] = [];
  const result = fetchWithTimeout("/api/auth/me", undefined, (response) => {
    seen.push(response);
    return response.json();
  }, 8_000);
  result.catch(() => undefined);
  await settle();
  server.answer();
  await settle();
  server.send("{");
  time.advance(6_000);
  await settle();
  server.send("\"a\":1");
  time.advance(3_000);
  await settle();
  assert.equal(server.aborted(), true);
  await assert.rejects(result);
});
