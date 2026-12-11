import assert from "node:assert/strict";
import test from "node:test";
import { loadHook } from "./hookHarness.ts";
import * as bookCover from "../src/bookCover.ts";
import * as carLibrary from "../src/carLibrary.ts";

// Runs the hook's effects once, with the document and window events it listens to.
function fixture(getProfileStats: () => Promise<unknown>) {
  let now = 1_700_000_000_000;
  const documentEvents = new EventTarget();
  const windowEvents = new EventTarget();
  const effects: Array<() => void> = [];
  Object.assign(globalThis, {
    window: {
      setTimeout: () => 0, clearTimeout: () => {},
      addEventListener: windowEvents.addEventListener.bind(windowEvents),
      removeEventListener: windowEvents.removeEventListener.bind(windowEvents)
    },
    document: {
      hidden: false,
      addEventListener: documentEvents.addEventListener.bind(documentEvents),
      removeEventListener: documentEvents.removeEventListener.bind(documentEvents)
    }
  });
  const ledgers: number[] = [];
  const hook = loadHook("useCarPlay", {
    react: {
      useState: (initial: unknown) => [initial, () => {}],
      useRef: (current: unknown) => ({ current }),
      useMemo: (compute: () => unknown) => compute(),
      useEffect: (effect: () => void) => { effects.push(effect); }
    },
    "./carPlay": { supportsCarPlay: () => true, beginCarLibrarySession() {},
      addCarPlayListener: async () => null, getCarPlayState: async () => null,
      syncCarLibrary: async () => {},
      syncReadingStreakLedger: async (_scope: string, _stats: unknown, requestedAt: number) => { ledgers.push(requestedAt); } },
    "./api": { getProfileStats, getServerStorageKey: () => "server", mediaUrl: (url: string) => url },
    "./bookCover": bookCover,
    "./bookVolume": { BOOK_GAIN_DEFAULT: 1 }, "./carLibrary.ts": carLibrary,
    "./offline": { getOfflineCoverUrl: async () => null, getOfflineTrackUrl: async () => null },
    "./reliability": {}, "./progressSeekIntent": {}
  });
  const realNow = Date.now;
  Date.now = () => now;
  hook({ booksRef: { current: [] }, bookGains: {}, bookIdsKey: "", books: [], currentUser: { id: "owner" },
    downloadedBookIds: new Set<string>(), speed: 1, syncLedger: true });
  effects.forEach(effect => effect());
  const settle = async () => { for (let i = 0; i < 5; i += 1) await new Promise(resolve => setImmediate(resolve)); };
  return {
    ledgers,
    advance(ms: number) { now += ms; },
    async wake() { documentEvents.dispatchEvent(new Event("visibilitychange")); await settle(); },
    async online() { windowEvents.dispatchEvent(new Event("online")); await settle(); },
    settle,
    restore() { Date.now = realNow; }
  };
}

test("CarPlay reading stats refresh at most once a minute on app switches", async () => {
  let requests = 0;
  const f = fixture(async () => { requests += 1; return {}; });
  try {
    await f.settle();
    assert.equal(requests, 1, "the first refresh is not held back");
    f.advance(5_000);
    await f.wake();
    await f.online();
    assert.equal(requests, 1);
    f.advance(60_000);
    await f.wake();
    assert.equal(requests, 2);
    assert.equal(f.ledgers.length, 2);
  } finally {
    f.restore();
  }
});

test("a failed CarPlay stats refresh is retried when the network returns", async () => {
  let requests = 0;
  let reachable = false;
  const f = fixture(async () => {
    requests += 1;
    if (!reachable) throw new TypeError("Load failed");
    return {};
  });
  try {
    await f.settle();
    assert.equal(requests, 1);
    reachable = true;
    f.advance(1_000);
    await f.online();
    assert.equal(requests, 2);
    assert.equal(f.ledgers.length, 1);
  } finally {
    f.restore();
  }
});
