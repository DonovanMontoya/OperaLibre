import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { withCloudflareGiftRelay } from "../src/giftIceConfiguration.ts";

const printable = fc.string({ unit: fc.integer({ min: 0x21, max: 0x7e }).map(code => String.fromCharCode(code)), minLength: 1, maxLength: 64 });
const base: fc.Arbitrary<RTCConfiguration | undefined> = fc.option(fc.record({
  iceServers: fc.array(fc.constantFrom<RTCIceServer>({ urls: ["stun:stun.example.org:3478"] }, { urls: ["turn:turn.example.org:3478?transport=udp"], username: "u", credential: "c" }), { maxLength: 3 }),
  iceTransportPolicy: fc.constantFrom<RTCIceTransportPolicy>("all", "relay")
}), { nil: undefined });
const hasRelay = (server: RTCIceServer) => [server.urls].flat().some(url => /^turns?:/.test(url));

// fb58a3b0: a gift whose sender issued relay credentials must reach the recipient with a relay to use.
test("issued relay credentials always give the recipient a relay, on top of the sender's own servers", () => {
  check(fc.property(base, printable, printable, (configuration, username, credential) => {
    const result = withCloudflareGiftRelay(configuration, { username, credential })!;
    const servers = result.iceServers!;
    assert.deepEqual(servers.slice(0, -1), configuration?.iceServers ?? []);
    assert.equal(result.iceTransportPolicy, configuration?.iceTransportPolicy);
    const relay = servers[servers.length - 1];
    assert.ok(hasRelay(relay));
    assert.deepEqual([relay.username, relay.credential], [username, credential]);
  }));
});

// fb58a3b0: only a bare username and credential pair is taken from the preview.
test("relay credentials with spaces, control characters or extra fields are refused, and none leaves the gift unchanged", () => {
  const unprintable = fc.tuple(fc.string({ maxLength: 8 }), fc.constantFrom(" ", "\n", "\0", "\u007f", "é"), fc.string({ maxLength: 8 })).map(parts => parts.join(""));
  const invalid = fc.oneof(
    fc.record({ username: unprintable, credential: printable }),
    fc.record({ username: printable, credential: unprintable }),
    fc.record({ username: printable, credential: printable, urls: fc.array(fc.string(), { maxLength: 2 }) }),
    fc.record({ username: printable }),
    fc.constantFrom<unknown>(null, "", [], {}, { username: "", credential: "c" }, { username: 1, credential: 2 })
  );
  check(fc.property(base, invalid, (configuration, relay) => {
    assert.throws(() => withCloudflareGiftRelay(configuration, relay));
    assert.equal(withCloudflareGiftRelay(configuration, undefined), configuration);
  }));
});
