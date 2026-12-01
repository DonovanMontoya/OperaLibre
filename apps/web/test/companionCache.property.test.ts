import assert from "node:assert/strict";
import test from "node:test";
import { fc, SEED } from "./propertyCheck.ts";
import { optionalCompanionDownload, revalidatedCompanion } from "../src/companionCache.ts";

type Scenario = {
  network: "ok" | "denied" | "missing" | "down";
  cache: "present" | "absent" | "unreadable";
  saveFails: boolean;
  preferCached: boolean;
  // The step during which the reader is closed, if it is.
  cancelDuring: "never" | "before" | "cache" | "fetch" | "save";
};

const scenario: fc.Arbitrary<Scenario> = fc.record({
  network: fc.constantFrom("ok", "denied", "missing", "down"),
  cache: fc.constantFrom("present", "absent", "unreadable"),
  saveFails: fc.boolean(),
  preferCached: fc.boolean(),
  cancelDuring: fc.constantFrom("never", "never", "before", "cache", "fetch", "save")
});

async function run(given: Scenario) {
  const fresh = new ArrayBuffer(8);
  const cached = new ArrayBuffer(4);
  const controller = new AbortController();
  const calls = { fetch: 0, save: 0 };
  const cancelAt = (step: Scenario["cancelDuring"]) => { if (given.cancelDuring === step) controller.abort(); };
  const previous = globalThis.fetch;
  globalThis.fetch = (async () => {
    calls.fetch += 1;
    cancelAt("fetch");
    if (given.network === "down") throw new TypeError("network down");
    const status = given.network === "ok" ? 200 : given.network === "denied" ? 403 : 404;
    return new Response(given.network === "ok" ? fresh : null, { status });
  }) as typeof fetch;
  cancelAt("before");
  try {
    const result = await revalidatedCompanion("https://books.example/api/books/b/companions/c",
      async () => {
        cancelAt("cache");
        if (given.cache === "unreadable") throw new Error("storage unavailable");
        return given.cache === "present" ? cached : null;
      },
      async () => {
        calls.save += 1;
        cancelAt("save");
        if (given.saveFails) throw new Error("quota");
      },
      controller.signal, given.preferCached);
    return { calls, cancelled: controller.signal.aborted, outcome: result === cached ? "cached" : result.byteLength === 8 ? "fresh" : "other" };
  } catch {
    return { calls, cancelled: controller.signal.aborted, outcome: "failed" };
  } finally {
    globalThis.fetch = previous;
  }
}

// 145f61c3, a4d6a43a
test("a companion read returns the downloaded or the fresh copy, and never hides a refusal or a cancellation", async () => {
  await fc.assert(fc.asyncProperty(scenario, async (given) => {
    const { calls, cancelled, outcome } = await run(given);
    assert.notEqual(outcome, "other");
    // Closing the reader is never answered with a document.
    if (cancelled) return assert.equal(outcome, "failed");
    const downloaded = given.cache === "present";
    if (given.preferCached && downloaded) {
      // A downloaded book opens from the device without waiting for the server.
      assert.equal(outcome, "cached");
      assert.equal(calls.fetch, 0);
    } else if (given.network === "ok") {
      // A copy that cannot be stored is still shown.
      assert.equal(outcome, "fresh");
      assert.equal(calls.save, 1);
    } else if (given.network === "down") {
      assert.equal(outcome, downloaded ? "cached" : "failed");
    } else {
      // Revoked access or a removed document is not concealed behind an old copy.
      assert.equal(outcome, "failed");
    }
  }), { seed: SEED, numRuns: 400 });
});

// 145f61c3
test("an optional download may fail quietly, but a cancelled one always reports the cancellation", async () => {
  const given = fc.record({ fails: fc.boolean(), cancelDuring: fc.constantFrom("never", "before", "during") });
  await fc.assert(fc.asyncProperty(given, async ({ fails, cancelDuring }) => {
    const controller = new AbortController();
    if (cancelDuring === "before") controller.abort();
    let ran = false;
    const settled = await optionalCompanionDownload(async () => {
      ran = true;
      if (cancelDuring === "during") controller.abort();
      if (fails) throw new Error("no such picture");
    }, controller.signal).then(() => "finished", () => "cancelled");
    assert.equal(settled, cancelDuring === "never" ? "finished" : "cancelled");
    assert.equal(ran, cancelDuring !== "before");
  }), { seed: SEED, numRuns: 100 });
});
