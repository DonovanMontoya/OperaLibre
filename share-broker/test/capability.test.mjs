import test from "node:test";
import assert from "node:assert/strict";
import broker from "../dist-test/index.js";

test("public broker stays disabled", async () => {
  const response = await broker.fetch(new Request("https://broker/rooms/test", { method: "POST", body: "{}" }), {});
  assert.equal(response.status, 503);
});
