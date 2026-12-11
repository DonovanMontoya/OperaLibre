/**
 * Recovery for a page left open across a frontend update. Its lazy screens
 * still ask for the old build's chunk names, which the server now answers
 * with 404, so the screen cannot open until the page reloads onto the new
 * build. A reload stops whatever the page is doing, so it happens on its own
 * only when nothing would be lost; otherwise the screen's notice
 * (LazyViewBoundary) leaves the choice to the listener.
 *
 * The phone apps and the Mac app carry their bundle with them, so a chunk
 * can never be missing there and none of this runs.
 */

/** Session record of the build a reload was last started from. */
export const STALE_BUILD_RELOAD_KEY = "operalibre.staleBuildReload";

const holds = new Set<symbol>();

/**
 * Keeps an automatic reload away while work a reload would cut off, such as
 * an upload or a browser download, is running. Call the returned function
 * once the work ends.
 */
export function holdStaleBuildReload(): () => void {
  const hold = Symbol("stale-build-hold");
  holds.add(hold);
  return () => {
    holds.delete(hold);
  };
}

export function staleBuildReloadHeld(): boolean {
  return holds.size > 0;
}

type MediaLike = { paused: boolean; ended: boolean };

/** Whether any audio or video on the page is playing. */
export function mediaPlaying(media: Iterable<MediaLike>): boolean {
  for (const element of media) {
    if (!element.paused && !element.ended) return true;
  }
  return false;
}

type SessionStore = Pick<Storage, "getItem" | "setItem">;

/**
 * What the server's page says about the build this page runs. "unchanged"
 * means a chunk failed for another reason, such as a weak connection, which a
 * reload would not fix; "unknown" means the page could not be read, which
 * offline is the same thing.
 */
export type BuildCheck = "changed" | "unchanged" | "unknown";

/**
 * Reads the server's page and looks for this build's entry script in it.
 * A new build names a different entry script.
 */
export async function checkServedBuild(
  entryScriptUrl: string | null,
  fetchPage: (url: string) => Promise<Response>
): Promise<BuildCheck> {
  if (!entryScriptUrl) return "unknown";
  let entry: URL;
  try {
    entry = new URL(entryScriptUrl);
  } catch {
    return "unknown";
  }
  const fileName = entry.pathname.slice(entry.pathname.lastIndexOf("/") + 1);
  if (!fileName) return "unknown";
  try {
    // The entry script sits in assets/, one level below the page.
    const response = await fetchPage(new URL("../", entry).href);
    if (!response.ok) return "unknown";
    const html = await response.text();
    if (!/<script\b/i.test(html)) return "unknown";
    return html.includes(fileName) ? "unchanged" : "changed";
  } catch {
    return "unknown";
  }
}

export type StaleBuildContext = {
  /** The bundle ships inside an app, so nothing can be missing from it. */
  localBundle: boolean;
  /** Something is playing, uploading or downloading. */
  busy: boolean;
  /** This build's entry script, which also names the build. */
  entryScriptUrl: string | null;
  storage: SessionStore | null;
};

/**
 * Whether a failed chunk may reload the page on its own, before asking the
 * server. Once per build: the record is the entry script a reload started
 * from, so a reload that comes back to the same build cannot loop, while a
 * later update can still be picked up the same way.
 */
export function mayReloadForStaleBuild(context: StaleBuildContext): boolean {
  if (context.localBundle || context.busy || !context.entryScriptUrl || !context.storage) return false;
  try {
    return context.storage.getItem(STALE_BUILD_RELOAD_KEY) !== context.entryScriptUrl;
  } catch {
    // Without the record there is no loop guard, so no automatic reload.
    return false;
  }
}

export type StaleBuildRecovery = {
  context: () => StaleBuildContext;
  fetchPage: (url: string) => Promise<Response>;
  reload: () => void;
};

/**
 * Reloads onto the new build if that is safe and the server really has one.
 * Resolves to whether the page is reloading.
 */
export async function recoverFromStaleBuild(recovery: StaleBuildRecovery): Promise<boolean> {
  const before = recovery.context();
  if (!mayReloadForStaleBuild(before)) return false;
  if (await checkServedBuild(before.entryScriptUrl, recovery.fetchPage) !== "changed") return false;
  // Playback or a download may have started while the page was checked.
  const now = recovery.context();
  if (!mayReloadForStaleBuild(now)) return false;
  try {
    now.storage!.setItem(STALE_BUILD_RELOAD_KEY, now.entryScriptUrl!);
  } catch {
    return false;
  }
  recovery.reload();
  return true;
}

let pendingRecovery: Promise<boolean> | null = null;

/**
 * Listens for Vite's report that a lazy chunk or its stylesheet failed to
 * load. The error still reaches the screen that asked for it, which shows its
 * notice; a reload, when one is safe, replaces that notice a moment later.
 */
export function installStaleBuildRecovery(target: Pick<Window, "addEventListener">, recovery: StaleBuildRecovery) {
  if (recovery.context().localBundle) return;
  target.addEventListener("vite:preloadError", () => {
    // Several chunks of one screen fail together; one check answers them all.
    pendingRecovery ??= recoverFromStaleBuild(recovery).finally(() => {
      pendingRecovery = null;
    });
  });
}
