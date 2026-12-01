import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { browserApiBase } from "../src/serverAddress.ts";

const scheme = fc.constantFrom("http", "https");
const host = fc.constantFrom("localhost", "127.0.0.1", "192.168.1.20", "nas.local", "books.example.com");
// The scheme's own default ports are the ones URL hides, so they are drawn as
// often as every other port together.
const port = fc.oneof(fc.constantFrom(80, 443), fc.integer({ min: 1, max: 65_535 }));

// facd4038, 0b99c935
test("a dev server on the configured port is reached through the Vite proxy, whatever the port", () => {
  check(fc.property(scheme, host, port, (scheme, host, port) => {
    const browserOrigin = `${scheme}://${host}:5173`;
    assert.equal(browserApiBase(`${scheme}://${host}:${port}`, browserOrigin, String(port)), browserOrigin);
  }));
});

// 84b89268, facd4038
test("addresses saved under either default port keep using the proxy when another port is configured", () => {
  check(fc.property(
    scheme, host, fc.constantFrom(4920, 4000), fc.option(port, { nil: undefined }),
    (scheme, host, savedPort, configuredPort) => {
      const browserOrigin = `${scheme}://${host}:5173`;
      const configured = configuredPort === undefined ? "" : String(configuredPort);
      assert.equal(browserApiBase(`${scheme}://${host}:${savedPort}`, browserOrigin, configured), browserOrigin);
    }
  ));
});
