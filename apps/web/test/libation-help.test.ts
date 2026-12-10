import assert from "node:assert/strict";
import test from "node:test";
import { libationHelp, validAudibleResponse } from "../src/libationHelp.ts";

test("import failure help does not echo server filesystem paths", () => {
  const help = libationHelp("Cannot find settings files at /private/example");
  assert.doesNotMatch(help, /\/private\/example/);
});

test("sign-in accepts marketplace URLs and rejects control characters and lookalike hosts", () => {
  for (const suffix of ["com", "co.uk", "ca", "de", "fr", "com.au", "co.jp", "in", "es"]) {
    assert.equal(validAudibleResponse(`https://www.amazon.${suffix}/ap/maplanding?code=fixture`), true);
  }
  for (const value of ["http://www.amazon.com/ap/maplanding", "https://amazon.com.example.test/", "https://example.test/", "javascript:alert(1)", "https://www.amazon.com/ap/maplanding\nscan"]) {
    assert.equal(validAudibleResponse(value), false, value);
  }
});
