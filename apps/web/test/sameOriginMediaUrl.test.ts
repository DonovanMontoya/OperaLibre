import assert from "node:assert/strict";
import test from "node:test";
import { usesSameOriginMediaCookieFor } from "../src/serverAddress.ts";

test("same-origin browser OperaLibre sessions omit media query tokens so HTTP caches survive sign-ins", () => {
  assert.equal(usesSameOriginMediaCookieFor("", "https://books.example.com", false, "operalibre"), true);
  assert.equal(usesSameOriginMediaCookieFor("https://books.example.com", "https://books.example.com", false, "operalibre"), true);

  // Cross-origin, native shells, Jellyfin, and opaque origins keep `?token=`.
  assert.equal(usesSameOriginMediaCookieFor("https://other.example.com", "https://books.example.com", false, "operalibre"), false);
  assert.equal(usesSameOriginMediaCookieFor("https://books.example.com", "https://books.example.com", true, "operalibre"), false);
  assert.equal(usesSameOriginMediaCookieFor("https://books.example.com", "https://books.example.com", false, "jellyfin"), false);
  assert.equal(usesSameOriginMediaCookieFor("", "null", false, "operalibre"), false);
  assert.equal(usesSameOriginMediaCookieFor("", undefined, false, "operalibre"), false);
});
