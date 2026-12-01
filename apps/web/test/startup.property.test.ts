import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { libraryOfflineConfirmed, libraryReconnectDelayMs, startupDestinationAfterLoad } from "../src/startup.ts";

// 82b15096
test("the library keeps checking back: each retry waits at least as long as the last, and never over half a minute", () => {
  check(fc.property(fc.integer({ min: -5, max: 5_000 }), (failures) => {
    const delay = libraryReconnectDelayMs(failures);
    assert.ok(delay >= 1_000 && delay <= 30_000);
    assert.ok(libraryReconnectDelayMs(failures + 1) >= delay);
  }));
});

// 82b15096
test("once the library counts as offline, more failures or more waiting never bring it back", () => {
  check(fc.property(
    fc.nat(10), fc.nat(10), fc.boolean(), fc.nat(30_000), fc.nat(30_000),
    (failures, moreFailures, online, failingForMs, longer) => {
      if (!online) assert.ok(libraryOfflineConfirmed(failures, false, failingForMs));
      if (libraryOfflineConfirmed(failures, online, failingForMs)) {
        assert.ok(libraryOfflineConfirmed(failures + moreFailures, online, failingForMs + longer));
      }
      // A first failure moments after launch is the network still waking.
      if (online && failures <= 1 && failingForMs < 5_000) {
        assert.equal(libraryOfflineConfirmed(failures, online, failingForMs), false);
      }
    }
  ));
});

const bookId = fc.option(fc.constantFrom("book-a", "book-b"), { nil: null });

// 9ace0b38
test("a launch whose catalogue is settled with nothing to restore always reveals the Shelf", () => {
  check(fc.property(
    fc.boolean(), fc.boolean(), bookId, bookId, fc.boolean(), fc.boolean(),
    (resolved, viewReady, restored, preferred, preferredPresent, definitive) => {
      const destination = startupDestinationAfterLoad(resolved, viewReady, restored, preferred, preferredPresent, definitive);
      if (viewReady) return assert.equal(destination, null);
      // Only the playback restore reveals the Reading tab, and only for a book it has.
      if (destination?.tab === "reading") assert.ok(restored && !destination.reveal);
      if (destination?.tab === "shelf") assert.ok(!restored && destination.reveal);
      if (!restored && (resolved || definitive)) assert.deepEqual(destination, { tab: "shelf", reveal: true });
    }
  ));
});
