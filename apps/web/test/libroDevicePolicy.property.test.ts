import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { libroCoverURL } from "../src/libroDevicePolicy.ts";

// 2062f373
test("any accepted cover URL is strictly HTTPS without credentials or custom port", () => {
  check(fc.property(fc.oneof(fc.webUrl(), fc.string(), fc.jsonValue()), (raw) => {
    const cover = libroCoverURL(raw);
    if (cover === null) return;
    const url = new URL(cover);
    assert.equal(url.protocol, "https:");
    assert.equal(url.username + url.password + url.port, "");
  }));
});
