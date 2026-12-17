import assert from "node:assert/strict";
import test from "node:test";
import {
  STALE_BUILD_RELOAD_KEY,
  checkServedBuild,
  holdStaleBuildReload,
  installStaleBuildRecovery,
  mayReloadForStaleBuild,
  mediaPlaying,
  recoverFromStaleBuild,
  staleBuildReloadHeld,
  type StaleBuildContext
} from "../src/staleBuild.ts";

const entry = "https://books.example/assets/index-OLD.js";
const page = (body: string, status = 200) => async () => new Response(body, { status });
const oldPage = page(`<script type="module" src="./assets/index-OLD.js"></script>`);
const newPage = page(`<script type="module" src="./assets/index-NEW.js"></script>`);

function memoryStorage() {
  const values = new Map<string, string>();
  return { values, getItem: (key: string) => values.get(key) ?? null, setItem: (key: string, value: string) => { values.set(key, value); } };
}

function recovery(overrides: Partial<StaleBuildContext> = {}, fetchPage = newPage) {
  const storage = memoryStorage();
  let reloads = 0;
  const context = { localBundle: false, busy: false, entryScriptUrl: entry, storage, ...overrides };
  return {
    storage, context, reloads: () => reloads,
    recovery: { context: () => context, fetchPage, reload: () => { reloads += 1; } }
  };
}

test("the served page tells a new build from a failed request", async () => {
  const requested: string[] = [];
  assert.equal(await checkServedBuild(entry, async (url) => { requested.push(url); return newPage(); }), "changed");
  assert.deepEqual(requested, ["https://books.example/"], "the page above assets/");
  assert.equal(await checkServedBuild(entry, oldPage), "unchanged");
  assert.equal(await checkServedBuild(entry, async () => { throw new TypeError("Load failed"); }), "unknown");
  assert.equal(await checkServedBuild(entry, page("", 502)), "unknown");
  // A captive portal or error page is not a build.
  assert.equal(await checkServedBuild(entry, page("<html>Sign in to Wi-Fi</html>")), "unknown");
  assert.equal(await checkServedBuild(null, newPage), "unknown");
});

test("a stale chunk reloads an idle page once onto the new build", async () => {
  const f = recovery();
  assert.equal(await recoverFromStaleBuild(f.recovery), true);
  assert.equal(f.reloads(), 1);
  assert.equal(f.storage.values.get(STALE_BUILD_RELOAD_KEY), entry);
  // The reload came back to the same build: no second reload, so no loop.
  assert.equal(await recoverFromStaleBuild(f.recovery), false);
  assert.equal(f.reloads(), 1);
  // A later update is a new entry script and may reload again.
  f.context.entryScriptUrl = "https://books.example/assets/index-NEW.js";
  assert.equal(await recoverFromStaleBuild({ ...f.recovery, fetchPage: page(`<script src="./assets/index-NEWER.js">`) }), true);
  assert.equal(f.reloads(), 2);
});

test("a chunk that failed on a weak connection does not reload", async () => {
  for (const fetchPage of [oldPage, async () => { throw new TypeError("Load failed"); }]) {
    const f = recovery({}, fetchPage);
    assert.equal(await recoverFromStaleBuild(f.recovery), false);
    assert.equal(f.reloads(), 0);
    assert.equal(f.storage.values.size, 0);
  }
});

test("playback, transfers and app bundles are never interrupted", async () => {
  for (const overrides of [{ busy: true }, { localBundle: true }, { storage: null }, { entryScriptUrl: null }]) {
    const f = recovery(overrides);
    assert.equal(await recoverFromStaleBuild(f.recovery), false, JSON.stringify(Object.keys(overrides)));
    assert.equal(f.reloads(), 0);
  }
  // Playback that starts while the server is asked still wins.
  const f = recovery();
  let checks = 0;
  const started = { ...f.recovery, context: () => ({ ...f.context, busy: ++checks > 1 }) };
  assert.equal(await recoverFromStaleBuild(started), false);
  assert.equal(f.reloads(), 0);
});

test("storage that cannot keep the loop guard blocks the reload", () => {
  const throwing = { getItem: () => { throw new Error("denied"); }, setItem: () => {} };
  assert.equal(mayReloadForStaleBuild({ localBundle: false, busy: false, entryScriptUrl: entry, storage: throwing }), false);
});

test("anything playing or transferring counts as busy", () => {
  assert.equal(mediaPlaying([{ paused: true, ended: false }, { paused: false, ended: true }]), false);
  assert.equal(mediaPlaying([{ paused: true, ended: false }, { paused: false, ended: false }]), true);
  assert.equal(staleBuildReloadHeld(), false);
  const releaseUpload = holdStaleBuildReload();
  const releaseDownload = holdStaleBuildReload();
  releaseUpload();
  assert.equal(staleBuildReloadHeld(), true);
  releaseDownload();
  releaseDownload();
  assert.equal(staleBuildReloadHeld(), false);
});

test("only Vite's preload failure starts a check, and app bundles never listen", async () => {
  const target = new EventTarget();
  const f = recovery();
  installStaleBuildRecovery(target as unknown as Window, f.recovery);
  target.dispatchEvent(new Event("error"));
  target.dispatchEvent(new Event("vite:preloadError"));
  target.dispatchEvent(new Event("vite:preloadError"));
  for (let index = 0; index < 5; index += 1) await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.reloads(), 1, "chunks failing together reload once");

  const app = new EventTarget();
  let listened = false;
  const native = recovery({ localBundle: true });
  installStaleBuildRecovery({ addEventListener: () => { listened = true; } } as unknown as Window, native.recovery);
  app.dispatchEvent(new Event("vite:preloadError"));
  assert.equal(listened, false);
});
