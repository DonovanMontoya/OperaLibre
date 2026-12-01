import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { dropRemovedServerConnection } from "../src/removedServers.ts";

const key = fc.stringMatching(/^operalibre\.[a-z]{3,8}$/);

// 953368e8
test("only a connection to a server kind the app no longer supports is forgotten, and it is forgotten whole", () => {
  check(fc.property(
    fc.dictionary(key, fc.string(), { maxKeys: 6 }),
    fc.array(key, { maxLength: 4 }),
    fc.option(fc.oneof(fc.constantFrom("operalibre", "jellyfin", "audiobookshelf", ""), fc.string()), { nil: null }),
    (saved, connectionKeys, serverType) => {
      const values = new Map(Object.entries(saved));
      values.delete("operalibre.serverType");
      if (serverType !== null) values.set("operalibre.serverType", serverType);
      const before = new Map(values);
      const dropped = dropRemovedServerConnection({
        getItem: (name) => values.get(name) ?? null,
        removeItem: (name) => void values.delete(name)
      }, connectionKeys);

      assert.equal(dropped, serverType !== null && serverType !== "operalibre");
      // It does its work once.
      assert.equal(values.has("operalibre.serverType"), false);
      for (const [name, value] of before) {
        if (name === "operalibre.serverType" || name === "operalibre.jellyfinDeviceId") continue;
        const forgotten = dropped && connectionKeys.includes(name);
        assert.equal(values.get(name), forgotten ? undefined : value, name);
      }
    }
  ));
});
