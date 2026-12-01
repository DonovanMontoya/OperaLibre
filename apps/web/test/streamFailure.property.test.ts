import assert from "node:assert/strict";
import test from "node:test";
import { fc, SEED } from "./propertyCheck.ts";
import { STREAM_FORMAT_UNSUPPORTED, STREAM_LOAD_FAILED, streamFailureMessage } from "../src/streamFailure.ts";

// 37dff388, fc7f6ce7: a stream the server refused is not an unsupported file,
// and the probe must be the same signed-in request the player made.
test("only a stream the server did send is reported as an unsupported format", async () => {
  const answer = fc.oneof(
    fc.constant(null),
    fc.integer({ min: 200, max: 599 }).filter((status) => status < 300 || status >= 400)
  );
  await fc.assert(fc.asyncProperty(answer, async (status) => {
    const probes: RequestInit[] = [];
    const message = await streamFailureMessage("/api/books/b/tracks/t/stream", (async (_url: string, init: RequestInit) => {
      probes.push(init);
      if (status === null) throw new TypeError("Failed to fetch");
      return { ok: status < 300, status, body: null };
    }) as unknown as typeof fetch);

    assert.equal(probes.length, 1);
    assert.equal(probes[0].credentials, "include");
    if (status === null) assert.equal(message, STREAM_LOAD_FAILED);
    else assert.equal(message === STREAM_FORMAT_UNSUPPORTED, status < 300);
    assert.ok(message.length > 0);
  }), { seed: SEED, numRuns: 300 });
});
