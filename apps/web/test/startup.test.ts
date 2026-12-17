import assert from "node:assert/strict";
import test from "node:test";
import {
  LAUNCH_INTRO_MS,
  canResolveStartupNavigation,
  canRestoreCachedSession,
  LAUNCH_SETTLE_LIMIT_MS,
  launchCoverHoldMs,
  launchIntroRemainingMs,
  startupWithoutServer,
  libraryOfflineConfirmed,
  libraryReconnectDelayMs,
  shouldAcceptNativeTrackChange,
  shouldRefreshMediaCredential,
  startupDestinationAfterLoad
} from "../src/startup.ts";

test("downloaded books restore from the cached account without a media token", () => {
  assert.equal(canRestoreCachedSession(true, "session-token", true), true);
  assert.equal(canRestoreCachedSession(true, null, true), false);
  assert.equal(canRestoreCachedSession(true, "session-token", false), false);
  // A browser's session is a cookie: the cached account is what it has to go on.
  assert.equal(canRestoreCachedSession(false, null, true), true);
  assert.equal(canRestoreCachedSession(false, "session-token", true), true);
  assert.equal(canRestoreCachedSession(false, null, false), false);
});

test("reconnecting refreshes credentials only for an incomplete server session", () => {
  assert.equal(shouldRefreshMediaCredential(true, "session-token", null, true, false, false), true);
  assert.equal(shouldRefreshMediaCredential(false, "session-token", null, true, false, false), false);
  assert.equal(shouldRefreshMediaCredential(true, "session-token", "media-token", true, false, false), false);
  assert.equal(shouldRefreshMediaCredential(true, null, null, true, false, false), false);
  assert.equal(shouldRefreshMediaCredential(true, "session-token", null, false, false, false), false);
  assert.equal(shouldRefreshMediaCredential(true, "session-token", null, true, true, false), false);
  assert.equal(shouldRefreshMediaCredential(true, "session-token", null, true, false, true), false);
});

test("a cached shelf can open offline without a saved playback session", () => {
  assert.equal(canResolveStartupNavigation(null, null, false, false), true);
});

test("startup waits when a cached shelf may be missing the saved playback book", () => {
  assert.equal(canResolveStartupNavigation(null, "saved-book", false, false), false);
  assert.equal(canResolveStartupNavigation(null, "saved-book", false, true), true);
});

test("a restored or present playback book resolves startup immediately", () => {
  assert.equal(canResolveStartupNavigation("saved-book", "saved-book", true, false), true);
  assert.equal(canResolveStartupNavigation(null, "finished-book", true, false), true);
});

test("paused native queue churn cannot replace restored startup progress", () => {
  assert.equal(shouldAcceptNativeTrackChange(false, false), false);
});

test("live playback and post-startup track changes remain authoritative", () => {
  assert.equal(shouldAcceptNativeTrackChange(false, true), true);
  assert.equal(shouldAcceptNativeTrackChange(true, false), true);
});

test("the first conclusive load picks the launch tab", () => {
  // Reading waits for the restore to reveal; the Shelf reveals at once.
  assert.deepEqual(
    startupDestinationAfterLoad(false, false, "saved-book", "saved-book", true, false),
    { tab: "reading", reveal: false }
  );
  assert.deepEqual(
    startupDestinationAfterLoad(false, false, null, null, false, false),
    { tab: "shelf", reveal: true }
  );
  assert.equal(startupDestinationAfterLoad(false, false, null, "saved-book", false, false), null);
});

test("a live listing that drops the restoring book reveals the Shelf", () => {
  // Cached shelf: in progress, so Reading was chosen and the restore started.
  // Live shelf: finished elsewhere, which cancels that restore before it
  // could reveal the view.
  assert.deepEqual(
    startupDestinationAfterLoad(true, false, null, "finished-book", true, true),
    { tab: "shelf", reveal: true }
  );
});

test("later loads leave a resolved or revealed launch alone", () => {
  assert.equal(startupDestinationAfterLoad(true, false, "saved-book", "saved-book", true, true), null);
  assert.equal(startupDestinationAfterLoad(true, true, null, "finished-book", true, true), null);
  assert.equal(startupDestinationAfterLoad(false, true, "saved-book", "saved-book", true, true), null);
});

test("the launch cover waits out its intro once and never holds a later reveal", () => {
  assert.equal(launchIntroRemainingMs(0, false), LAUNCH_INTRO_MS);
  assert.equal(launchIntroRemainingMs(LAUNCH_INTRO_MS - 200, false), 200);
  // A slow restore, or a cover shown again after signing in.
  assert.equal(launchIntroRemainingMs(LAUNCH_INTRO_MS + 5000, false), 0);
  assert.equal(launchIntroRemainingMs(0, true), 0);
  // The native bar is still moving the page: hold, but never indefinitely.
  assert.equal(launchIntroRemainingMs(LAUNCH_INTRO_MS + 5000, false, false), LAUNCH_SETTLE_LIMIT_MS);
  assert.equal(launchIntroRemainingMs(0, false, false), LAUNCH_INTRO_MS);
  assert.equal(launchIntroRemainingMs(0, true, false), LAUNCH_SETTLE_LIMIT_MS);
});

test("the iOS launch cover lifts once ready and holds only for a moving bar", () => {
  assert.equal(launchCoverHoldMs(), 0);
  // The native bar is still moving the page: hold, but never indefinitely.
  assert.equal(launchCoverHoldMs(false), LAUNCH_SETTLE_LIMIT_MS);
});

test("a launch that misses the server retries before calling itself offline", () => {
  assert.equal(libraryOfflineConfirmed(1, true, 100), false);
  assert.equal(libraryOfflineConfirmed(2, true, 1_200), false);
  assert.equal(libraryOfflineConfirmed(3, true, 3_200), true);
  // Two requests that each waited out the 8s timeout are proof enough.
  assert.equal(libraryOfflineConfirmed(2, true, 17_000), true);
  // A device with no network at all is offline on the first failure.
  assert.equal(libraryOfflineConfirmed(1, false, 0), true);
  assert.deepEqual([1, 2, 3, 4, 5, 6, 20].map(libraryReconnectDelayMs),
    [1_000, 2_000, 4_000, 8_000, 16_000, 30_000, 30_000]);
});

test("a phone with no server opens the device library, but a forgotten Jellyfin connection opens the picker", () => {
  assert.equal(startupWithoutServer(true, false), "local");
  // Both the first render and the auth check that follows it ask this, so the
  // check cannot swap the picker for an empty device library.
  assert.equal(startupWithoutServer(true, true), "server");
  assert.equal(startupWithoutServer(false, false), "server");
  assert.equal(startupWithoutServer(false, true), "server");
});
