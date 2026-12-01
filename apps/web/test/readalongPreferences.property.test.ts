import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  readFlatSpreadEnabled, readFollowAggressiveness, readReaderFollowEnabled,
  writeFlatSpreadEnabled, writeFollowAggressiveness, writeReaderFollowEnabled
} from "../src/readalongPreferences.ts";

function storage(initial: Record<string, string> = {}) {
  const values = new Map(Object.entries(initial));
  return {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key)
  };
}

const LEGACY_FOLLOW = "operalibre.readalong.followSync";
const stray = fc.constantFrom("true", "false", "1", "0", "", "yes");
// Whatever earlier builds or other settings left behind on the device.
const leftovers = fc.dictionary(
  fc.constantFrom(LEGACY_FOLLOW, "operalibre.reader.flatSpread", "operalibre.readalong.followAggressiveness"), stray);

// cde06eaf
test("a reader who opted in to Follow before the setting moved is still following", () => {
  check(fc.property(fc.option(stray, { nil: undefined }), (legacy) => {
    const device = storage(legacy === undefined ? {} : { [LEGACY_FOLLOW]: legacy });
    assert.equal(readReaderFollowEnabled(device), legacy === "true");
  }));
});

// cde06eaf, 5f815c20
test("a saved reading choice is read back as saved, whatever else is on the device", () => {
  check(fc.property(leftovers, fc.boolean(), fc.boolean(), fc.constantFrom(0 as const, 1 as const, 2 as const),
    (left, follow, spread, lead) => {
      const device = storage(left);
      writeReaderFollowEnabled(follow, device);
      writeFlatSpreadEnabled(spread, device);
      writeFollowAggressiveness(lead, device);
      assert.equal(readReaderFollowEnabled(device), follow);
      assert.equal(readFlatSpreadEnabled(device), spread);
      assert.equal(readFollowAggressiveness(device), lead);
    }));
});

// 5f815c20
test("a screen laid flat shows two pages until the reader chooses one", () => {
  check(fc.property(fc.dictionary(fc.constantFrom(LEGACY_FOLLOW, "operalibre.readerFollow"), stray), (left) => {
    assert.equal(readFlatSpreadEnabled(storage(left)), true);
  }));
});
