import { test } from "node:test";
import assert from "node:assert/strict";
import { writeKoboEpub } from "../src/koboTransfer.ts";

function destination() {
  const chunks: number[] = [];
  const state = { saved: [9], aborted: false };
  return { state, async createWritable() {
    return new WritableStream<Uint8Array>({
      write(chunk) { chunks.push(...chunk); },
      close() { state.saved = chunks; },
      abort() { state.aborted = true; }
    });
  } };
}

function epub() {
  return new Response(new Uint8Array([1,2,3]), { headers: { "Content-Type": "application/epub+zip", "Content-Length": "3" } });
}

test("a Kobo transfer commits the complete response to the chosen file", async () => {
  const file = destination();
  await writeKoboEpub(epub(), file, new AbortController().signal, () => {});
  assert.deepEqual(file.state.saved, [1,2,3]);
});

test("a short transfer or cancellation preserves the previous book on the drive", async () => {
  for (const cancelled of [false, true]) {
    const file = destination();
    const response = epub();
    const abort = new AbortController();
    if (cancelled) abort.abort();
    else response.headers.set("Content-Length", "5");
    await assert.rejects(writeKoboEpub(response, file, abort.signal, () => {}));
    assert.deepEqual(file.state.saved, [9]);
    assert.ok(file.state.aborted);
  }
});
