import assert from "node:assert/strict";
import test from "node:test";
import { loadHook } from "./hookHarness.ts";
import * as reliability from "../src/reliability.ts";
import * as seekIntent from "../src/progressSeekIntent.ts";

test("periodic playback checkpoints save locally immediately while throttling network PUTs to 15s, and explicit saves flush immediately", async () => {
  let now = 1_700_000_000_000;
  const realNow = Date.now;
  Date.now = () => now;
  try {
    const localWrites: number[] = [];
    const serverWrites: number[] = [];
    const storage = new Map<string, string>();
    const fakeStorage = {
      getItem: (k: string) => storage.get(k) ?? null,
      setItem: (k: string, v: string) => { storage.set(k, v); },
      removeItem: (k: string) => { storage.delete(k); }
    };
    Object.assign(globalThis, {
      window: { localStorage: fakeStorage, setTimeout, clearTimeout }
    });
    const book = {
      id: "book-1",
      source: "server" as const,
      tracks: [{ id: "track-1", durationSeconds: 600 }],
      progress: null
    };
    const audio = { currentTime: 10, duration: 600, paused: false };
    const ref = <T>(current: T) => ({ current });
    const hook = loadHook("useProgressSync", {
      react: { useRef: ref },
      "./api": {
        getServerStorageKey: () => "server",
        saveProgress: async (_id: string, progress: { positionSeconds: number }) => {
          serverWrites.push(progress.positionSeconds);
          return { ...progress, accepted: true, updatedAt: String(now) };
        }
      },
      "./formatting": { trackOffsetSeconds: () => 0 },
      "./localLibrary": { getDeviceBooks: () => [], saveDeviceProgress: () => {} },
      "./offline": {
        cacheProgress: async (_u: string, progress: { positionSeconds: number }) => {
          localWrites.push(progress.positionSeconds);
        },
        warnCacheFailure: () => () => {}
      },
      "./progressSeekIntent": seekIntent,
      "./reliability": reliability
    })({
      acknowledgedSeekGenerationRef: ref(new Map()),
      acknowledgedServerPositionRef: ref(new Map()),
      activeTrackIndex: 0,
      audioRef: ref(audio),
      clipPreviewBookIdRef: ref(null),
      currentTrack: book.tracks[0],
      currentUser: { id: "reader" },
      intentionalSeekGenerationRef: ref(new Map()),
      intentionalSeekTargetRef: ref(new Map()), finishedSeekBooksRef: ref(new Set()),
      journaledSeekGenerationRef: ref(new Map()),
      nativeAudio: false,
      nativePlaybackPlayingRef: ref(false),
      overruledSaveRef: ref(new Set()),
      pendingSeekRef: ref(null),
      playbackBaselineRef: ref(null),
      playbackBook: book,
      playbackSettingsRef: ref({ rate: 1 }),
      playbackTouchedRef: ref(true),
      position: 10,
      progressMutationVersion: ref(0),
      progressSaveAbortController: ref(null),
      progressSaveDrainPromiseRef: ref(null),
      queuedProgressSaves: ref(new Map()),
      readJournalRef: ref(new Map()),
      restoredProgressBookId: ref("book-1"),
      resumeReconciliationBookIdRef: ref(null),
      setBooks: () => {},
      storeCanonicalServerProgress: () => {},
      unwrittenCheckpointsRef: ref(new Map()),
      updateBookProgress: () => {}
    });

    // First periodic tick syncs immediately (no prior network save).
    await hook.persistProgress({ periodic: true });
    assert.deepEqual(localWrites, [10]);
    assert.deepEqual(serverWrites, [10]);

    // Subsequent 2s periodic ticks within 15s write locally without network PUTs.
    now += 2_000; audio.currentTime = 12;
    await hook.persistProgress({ periodic: true });
    now += 2_000; audio.currentTime = 14;
    await hook.persistProgress({ periodic: true });
    assert.deepEqual(localWrites, [10, 12, 14]);
    assert.deepEqual(serverWrites, [10]);

    // Once 15s elapses, the next periodic tick syncs over the network.
    now += 11_000; audio.currentTime = 25;
    await hook.persistProgress({ periodic: true });
    assert.deepEqual(localWrites, [10, 12, 14, 25]);
    assert.deepEqual(serverWrites, [10, 25]);

    // An explicit (non-periodic) save such as pause or pagehide flushes immediately.
    now += 1_000; audio.currentTime = 26;
    await hook.persistProgress();
    assert.deepEqual(localWrites, [10, 12, 14, 25, 26]);
    assert.deepEqual(serverWrites, [10, 25, 26]);
  } finally {
    Date.now = realNow;
  }
});
