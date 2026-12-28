import test from "node:test";
import assert from "node:assert/strict";

test("loading gift import, recovery and staging does not register GiftImport twice", async t => {
  const warn = t.mock.method(console, "warn");
  await import("../src/giftDeviceImport.ts");
  await import("../src/giftNativeRecovery.ts");
  await import("../src/giftNativeStaging.ts");
  const warnings = warn.mock.calls.map(call => String(call.arguments[0]));
  assert.deepEqual(warnings.filter(message => message.includes("GiftImport")), []);
});
