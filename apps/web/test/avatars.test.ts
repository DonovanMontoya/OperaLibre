import assert from "node:assert/strict";
import test from "node:test";
import { AVATARS } from "../src/avatars.ts";

test("every picture has a unique slug matching the server format", () => {
  const ids = AVATARS.map((avatar) => avatar.id);
  assert.equal(new Set(ids).size, ids.length);
  for (const id of ids) assert.match(id, /^[a-z0-9-]{1,32}$/);
});
