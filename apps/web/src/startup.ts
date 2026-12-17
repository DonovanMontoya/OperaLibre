// The launch intro's run time (every native app but the iOS one) and the
// cover's fade; styles.css times its keyframes against the same values.
export const LAUNCH_INTRO_MS = 980;
export const LAUNCH_LIFT_MS = 260;

// How long a ready page waits for the native bar to finish moving it.
export const LAUNCH_SETTLE_LIMIT_MS = 600;
/** How much longer the iOS launch cover stays once the restored view is ready. */
export function launchCoverHoldMs(settled = true) {
  return settled ? 0 : LAUNCH_SETTLE_LIMIT_MS;
}

/**
 * How much longer the intro's launch cover stays once the restored view is
 * ready. The intro plays once per page load: a later cover (signing in,
 * switching accounts) or a slow restore finds it already over and lifts at once.
 */
export function launchIntroRemainingMs(elapsedMs: number, reducedMotion: boolean, settled = true) {
  const intro = reducedMotion ? 0 : Math.max(0, LAUNCH_INTRO_MS - elapsedMs);
  return settled ? intro : Math.max(intro, LAUNCH_SETTLE_LIMIT_MS);
}

/**
 * Where a launch with no saved server opens. A phone normally goes straight to
 * the on-device library, so someone who installs the app before their server
 * exists can still listen. A launch that just forgot a connection to a server
 * kind the app no longer supports shows the picker everywhere instead, so the
 * reader learns why their library is gone. Every startup path must agree, or a
 * later auth check replaces the picker with the device library.
 */
export function startupWithoutServer(native: boolean, droppedUnsupportedServer: boolean): "local" | "server" {
  return native && !droppedUnsupportedServer ? "local" : "server";
}

/**
 * Whether a launch can open on the account it last showed while the server
 * confirms the session in the background. Downloaded media needs the
 * persisted account session, not a media URL token. The phone apps keep that
 * session token in storage. A browser's session is a cookie that script
 * cannot see, so there the cached account is the only sign of one; it is
 * forgotten whenever the server says the session ended.
 */
export function canRestoreCachedSession(
  native: boolean,
  authToken: string | null,
  hasCachedUser: boolean
) {
  if (!hasCachedUser) return false;
  return native ? !!authToken : true;
}

/** A reconnect can upgrade an offline-restored session with its media credential. */
export function shouldRefreshMediaCredential(
  native: boolean,
  authToken: string | null,
  mediaToken: string | null,
  hasConfiguredServer: boolean,
  localMode: boolean,
  demoMode: boolean
) {
  return native && !!authToken && !mediaToken && hasConfiguredServer && !localMode && !demoMode;
}

/**
 * Whether the native launch cover has enough catalogue state to choose its
 * first screen. A cached shelf is conclusive when there is no saved playback
 * session: waiting for the live server in that case only hides usable offline
 * books behind the launch cover.
 */
export function canResolveStartupNavigation(
  restoredBookId: string | null,
  preferredBookId: string | null,
  preferredBookIsPresent: boolean,
  definitive: boolean
) {
  return !!restoredBookId || preferredBookIsPresent || definitive || !preferredBookId;
}

/**
 * AVPlayer can report a paused queue transition while the native player is
 * being rebuilt. Recovery already read its durable checkpoint, so only live
 * playback is allowed to change tracks before the startup overlay leaves.
 */
export function shouldAcceptNativeTrackChange(startupReady: boolean, isPlaying: boolean) {
  return startupReady || isPlaying;
}

type StartupDestination = { tab: "reading" | "shelf"; reveal: boolean };

/**
 * Where a library load sends the native launch cover, or null to leave it.
 *
 * Once the Reading tab is chosen, the playback restore reveals the view. A
 * later listing can still drop that book before the restore finishes (the
 * cached shelf said in progress, the live one says finished elsewhere); the
 * restore is cancelled and never reveals, so this load has to: there is
 * nothing left to restore, and the Shelf is the useful place to land.
 */
export function startupDestinationAfterLoad(
  navigationResolved: boolean,
  viewReady: boolean,
  restoredBookId: string | null,
  preferredBookId: string | null,
  preferredBookIsPresent: boolean,
  definitive: boolean
): StartupDestination | null {
  if (viewReady) return null;
  if (navigationResolved) return restoredBookId ? null : { tab: "shelf", reveal: true };
  if (!canResolveStartupNavigation(restoredBookId, preferredBookId, preferredBookIsPresent, definitive)) {
    return null;
  }
  // A restored Reading tab still needs its saved track and position; the
  // restore reveals it once they are known.
  return restoredBookId ? { tab: "reading", reveal: false } : { tab: "shelf", reveal: true };
}

/**
 * A launch often reaches the server a moment after the app opens, while the
 * network, a VPN such as Tailscale, or local-network access is still waking.
 * The library treats the server as reachable and retries quickly. It switches
 * to offline after three failures in a row, after ten seconds of failures
 * (two requests that each wait out their timeout), or at once when the device
 * reports no network. It then keeps checking back, more slowly.
 */
const LIBRARY_OFFLINE_AFTER_FAILURES = 3;
const LIBRARY_OFFLINE_AFTER_MS = 10_000;
const LIBRARY_RECONNECT_MAX_MS = 30_000;

export function libraryReconnectDelayMs(failures: number) {
  return Math.min(LIBRARY_RECONNECT_MAX_MS, 1_000 * 2 ** Math.max(0, failures - 1));
}

export function libraryOfflineConfirmed(failures: number, deviceOnline: boolean, failingForMs: number) {
  return !deviceOnline
    || failures >= LIBRARY_OFFLINE_AFTER_FAILURES
    || failingForMs >= LIBRARY_OFFLINE_AFTER_MS;
}
