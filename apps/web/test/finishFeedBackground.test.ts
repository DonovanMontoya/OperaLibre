import assert from "node:assert/strict";
import test from "node:test";
import { stubGlobal } from "./globalStub.ts";
import { loadHook } from "./hookHarness.ts";

// The native app is backgrounded (document hidden) exactly when finish banners
// are worth posting, so only the web build may skip a hidden poll.
async function pollsWhileHidden(native: boolean) {
  let requests = 0;
  const cleanups: Array<() => void> = [];
  const restoreDocument = stubGlobal("document", { hidden: true, addEventListener() {}, removeEventListener() {} });
  const restoreWindow = stubGlobal("window", {
    setInterval: () => 0,
    clearInterval() {},
    addEventListener() {},
    removeEventListener() {}
  });
  try {
    const useFinishFeed = loadHook("useFinishFeed", {
      react: {
        useEffect: (effect: () => void | (() => void)) => {
          const cleanup = effect();
          if (cleanup) cleanups.push(cleanup);
        },
        useRef: <T>(current: T) => ({ current }),
        useState: <T>(value: T) => [value, () => {}]
      },
      "@capacitor/core": { Capacitor: { isNativePlatform: () => native } },
      "./finishFeed": {
        arrivedSince: () => [],
        EMPTY_FINISH_FEED: { entries: [], latestId: null, unseenCount: 0 },
        finishBannerText: () => null
      },
      "./sharingSettings": { isNotifiedOfFinishes: () => true },
      "./api": {
        getFinishFeed: async () => {
          requests += 1;
          return { entries: [], latestId: null, unseenCount: 0 };
        },
        markFinishFeedSeen: async () => ({})
      },
      "./finishNotifications": {
        ensureFinishBannerPermission: async () => false,
        postFinishBanner: async () => {}
      },
      "./native": { haptic: () => {} }
    });
    useFinishFeed({ capabilities: { sharedActivity: true }, currentUser: { id: "reader" } });
    await Promise.resolve();
    return requests;
  } finally {
    for (const cleanup of cleanups) cleanup();
    restoreWindow();
    restoreDocument();
  }
}

test("the native app keeps polling the finish feed while backgrounded", async () => {
  assert.equal(await pollsWhileHidden(true), 1);
});

test("a hidden browser tab skips the finish feed poll", async () => {
  assert.equal(await pollsWhileHidden(false), 0);
});
