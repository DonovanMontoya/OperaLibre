import assert from "node:assert/strict";
import test from "node:test";
import { loadHook } from "./hookHarness.ts";
import * as reliability from "../src/reliability.ts";
import * as carLibrary from "../src/carLibrary.ts";
import type { CarPlaybackSession } from "../src/carLibrary.ts";
import * as seekIntent from "../src/progressSeekIntent.ts";
import * as clips from "../src/clips.ts";
import { ApiError } from "../src/apiError.ts";
import { createProgressRetry, type WaitingProgressSave } from "../src/progressRetry.ts";
import { library } from "./performance/fixtures.ts";
import type * as nativeAudio from "../src/nativeAudio.ts";
import type { ProgressWriteOptions } from "../src/serverBackend.ts";
import type { Book, BookProgress, Progress, Track } from "../src/types.ts";

/** A server checkpoint as the shelf lists it on a book. */
type ShelfProgress = Progress & Pick<BookProgress, "status" | "serverUpdatedAt">;
/** The parts of a library book these hooks read; device books omit the rest. */
type FixtureBook = Pick<Book, "id" | "durationSeconds"> & Partial<Pick<Book, "source" | "deviceBookId">>
  & { tracks: Array<Pick<Track, "id" | "durationSeconds">>; progress?: ShelfProgress };
/** A device-only copy as the local library lists it. */
type DeviceFixtureBook = Pick<Book, "id"> & { tracks: Array<Pick<Track, "id">> };
type NativeAudioRecovery = Awaited<ReturnType<typeof nativeAudio.getNativeAudioRecovery>>;

for (const laterTrack of [false, true]) {
  for (const foreignWrite of [false, true]) {
    test(`lost save confirmation preserves native recovery ${laterTrack ? "across tracks" : "within a track"} ${foreignWrite ? "unless another client writes the same position" : "after an offline retry"}`, async () => {
      const f = fixture();
      f.write(f.local);
      if (laterTrack) f.book.tracks.push({ id: "next-track", durationSeconds: 7200 });
      const trackId = laterTrack ? "next-track" : "track";
      const bookPositionSeconds = laterTrack ? 9000 : 1800;
      f.options.nativeAudio = true;
      f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
        trackId, positionSeconds: 1800, bookPositionSeconds, durationSeconds: 7200,
        updatedAt: Date.parse("2026-09-30T12:05:00Z")
      });
      const sync = loadHook("useProgressSync", f.dependencies)(f.options);
      f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
      let server = f.server;
      f.dependencies["./api"].getProgress = async () => server;
      f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
        f.writes.push({ progress, options });
        const ownRecording = progress.recording && server.recording
          && progress.recording.id === server.recording.id;
        const duplicate = ownRecording && progress.recording!.sequence === server.recording!.sequence
          && progress.trackId === server.trackId && progress.bookPositionSeconds === server.bookPositionSeconds;
        if (duplicate) return { ...server, accepted: true };
        if (progress.baseUpdatedAt !== server.updatedAt
          && !(ownRecording && progress.recording!.sequence > server.recording!.sequence)) {
          return { ...server, accepted: false };
        }
        server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
        if (f.writes.length === 1) throw new Error("response lost after server commit");
        return server;
      };
      const library = loadHook("useLibrary", f.dependencies)(f.options);
      await library.loadBooks();
      await new Promise(resolve => setImmediate(resolve));
      assert.equal(server.bookPositionSeconds, 1060);
      assert.equal(f.checkpoint().syncStatus, "pending");
      if (foreignWrite) server = { ...server, updatedAt: String(Number(server.updatedAt) + 1),
        recording: { id: "ffffffffffffffffffffffffffffffff", sequence: 1 } };
      // A retry may finish before the native restore starts on a cold launch.
      await library.loadBooks();
      await new Promise(resolve => setImmediate(resolve));
      await f.restore();
      assert.equal(server.bookPositionSeconds, foreignWrite ? 1060 : bookPositionSeconds);
      assert.equal(f.seeks.at(-1)!.positionSeconds, foreignWrite ? 1060 : 1800);
      assert.equal(f.seeks.at(-1)!.trackId, foreignWrite ? "track" : trackId);
    });
  }
}


function fixture(sharedStorage?: Pick<Storage, "getItem" | "setItem" | "removeItem">) {
  const values = new Map<string, string>();
  const storage = sharedStorage ?? {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
    removeItem: (key: string) => { values.delete(key); }
  };
  const ref = <T>(current: T) => ({ current });
  const noop = () => {};
  const server: Progress = { bookId: "book", trackId: "track", positionSeconds: 1000,
    bookPositionSeconds: 1000, durationSeconds: 7200, updatedAt: "1790769600000" };
  const local = reliability.pendingProgress({ ...server, positionSeconds: 1060, bookPositionSeconds: 1060,
    updatedAt: "2026-09-30T11:56:00Z" }, reliability.syncedProgress(server, "2026-09-30T11:55:00Z"));
  const book: FixtureBook = { id: "book", source: "server", tracks: [{ id: "track", durationSeconds: 7200 }], durationSeconds: 7200,
    progress: { ...server, status: "inProgress" } };
  const writes: Array<{ progress: Progress; options: any }> = [];
  const seeks: Array<{ trackId: string; positionSeconds: number }> = [];
  const canonical: Progress[] = [];
  const effects: Array<() => unknown> = [];
  const cleanups: Array<() => void> = [];
  let complete: () => void = noop;
  const window = { localStorage: storage, setTimeout(callback: () => void, delay: number) {
    callback();
    if (delay === 0) complete();
    return 1;
  }, clearTimeout: noop };
  Object.assign(globalThis, { window, document: { visibilityState: "hidden" } });
  const dependencies = {
    react: { useEffect: (effect: () => unknown) => effects.push(effect), useCallback: (fn: unknown) => fn,
      useRef: (current: unknown): { current: unknown } => ({ current }) },
    "./reliability": reliability,
    "./nativeAudio": { getNativeAudioRecovery: async (_scope: string): Promise<NativeAudioRecovery> => null },
    "./appStorage": { nativeAudioRecoveryScope: () => "scope", readStoredBookId: () => null,
      withoutCachedBookGains: (books: unknown) => books },
    "./offline": { getCachedProgress: async (_user: string, _bookId: string): Promise<Progress | null> => null,
      getCachedLibrary: async (): Promise<FixtureBook[]> => [], cacheLibrary: async () => {},
      cacheProgress: async (_user: string, _progress: Progress): Promise<void> => {}, warnCacheFailure: () => noop },
    "./localLibrary": { getDeviceBooks: (): DeviceFixtureBook[] => [], getDeviceProgress: (_bookId: string): Progress | null => null,
      saveDeviceProgress: (_progress: Progress): void => {},
      mergeDeviceAndServerBooks: (books: unknown) => books },
    "./api": { getServerStorageKey: () => "server", getProgress: async (_bookId: string): Promise<Progress> => server,
      getFreshProgress: (book: FixtureBook): Promise<Progress> => dependencies["./api"].getProgress(book.id),
      getBooks: async (): Promise<FixtureBook[]> => [book], getLibationBooks: async () => [],
      isNetworkError: (_error: unknown) => false, isServerBusyError: (_error: unknown) => false,
      isServerNotReadyError: (_error: unknown) => false,
      saveProgress: async (_book: string, progress: Progress, options?: ProgressWriteOptions): Promise<Progress> => {
        writes.push({ progress, options });
        return { ...server, trackId: progress.trackId, positionSeconds: progress.positionSeconds,
          bookPositionSeconds: progress.bookPositionSeconds, updatedAt: "1790769660000", accepted: true };
      } },
    "./progressSeekIntent": seekIntent,
    "./clips": clips,
    "./startup": { startupDestinationAfterLoad: () => ({}) },
    "./formatting": { trackOffsetSeconds: () => 0 }
  };
  const options: Record<string, any> = {
    playbackBaselineRef: ref(null), clipPreviewBookIdRef: ref(null),
    currentUser: { id: "reader" }, playbackBook: book, playbackBookKey: "book", nativeAudio: false,
    acknowledgedServerPositionRef: ref(new Map()), explicitSessionStartBookIdRef: ref(null),
    overruledSaveRef: ref(new Map()), playCancelGenerationRef: ref(0), playWhenTrackLoads: ref(false),
    playbackActionVersionRef: ref(0), playbackTouchedRef: ref(false), progressMutationVersion: ref(0),
    restoredProgressBookId: ref(null), resumeAutoplayBookIdRef: ref(null), resumeAutoplayPendingRef: ref(false),
    resumeReconciliationBookIdRef: ref(null), startupProgressAppliedRef: ref(false), startupViewReadyRef: ref(true),
    scheduleStartupReveal: noop, setCurrentTrackId: noop, setDuration: noop, setPosition: noop,
    setRestoredPlaybackBookId: noop, setPendingSeek: (seek: any) => seeks.push(seek),
    storeCanonicalServerProgress: (_book: unknown, progress: Progress) => canonical.push(progress), updateBookProgress: noop,
    previousCheckpoint: (bookId: string) => reliability.readProgressCheckpoint(storage, "server", "reader", bookId),
    writeCheckpoint: write,
    audioRef: ref({ currentTime: 0, duration: 7200, paused: true }), initialLibraryHydrated: ref(true),
    isOperaLibre: false, libraryRequestGenerationRef: ref(0), libraryRetryTimerRef: ref(null), loadBooksRef: ref(noop),
    localMode: false, native: false, nativeAudioRef: ref(false), nativePlaybackPlayingRef: ref(false), onServerReachable: noop,
    reconcileServerBookGains: noop, setBooks: noop, setError: noop, setIsLoading: noop, setIsOffline: noop,
    setLibationBooks: noop, setLibationBooksLoaded: noop, setNativeTab: noop, setPlaybackBookId: noop,
    setSelectedBookId: noop, setStartupViewReady: noop, startupNavigationResolved: ref(true),
    acknowledgedSeekGenerationRef: ref(new Map()), activeTrackIndex: 0, books: [book], currentTrack: book.tracks[0],
    foregroundAdoptInFlightRef: ref(false), intentionalSeekGenerationRef: ref(new Map()), intentionalSeekTargetRef: ref(new Map()), seenFinishedMarkRef: ref(new Map()),
    nativeForegroundSyncGateRef: ref({ generation: 0 }), pausePlayback: noop, pendingSeekRef: ref(null),
    playbackSessionVersion: ref(0), position: 0, progressSaveAbortController: ref(null), progressSaveDrainPromiseRef: ref(null),
    queuedProgressSaves: ref(new Map()), libraryProgressReplaysRef: ref(new Map()),
    setIsPlaying: noop, setNativePlayerSheet: noop, setNativePlayerView: noop,
    showMediaClock: noop, wantsAutoplayRef: ref(false)
  };
  function write(progress: Progress) { return reliability.writeProgressCheckpoint(storage, "server", "reader", progress); }
  function checkpoint() { return reliability.readProgressCheckpoint(storage, "server", "reader", "book")!; }
  async function restore() {
    const completed = new Promise<void>(resolve => { complete = resolve; });
    loadHook("usePlaybackRestore", dependencies)(options);
    effects.splice(0).forEach(effect => {
      const cleanup = effect();
      if (typeof cleanup === "function") cleanups.push(cleanup as () => void);
    });
    await completed;
  }
  const cancelRestore = () => cleanups.forEach(cleanup => cleanup());
  /** The shelf summary every fixture book starts with; an unplayed car book clears it. */
  function shelf(): ShelfProgress {
    if (!book.progress) throw new Error("the fixture book has no shelf progress");
    return book.progress;
  }
  return { server, local, book, shelf, writes, seeks, canonical, dependencies, options, restore, cancelRestore, write, checkpoint, storage };
}

function controlsFor(f: ReturnType<typeof fixture>) {
  f.options.setPendingSeek = (seek: any) => { f.seeks.push(seek); f.options.pendingSeekRef.current = seek; };
  return loadHook("usePlaybackControls", {
    ...f.dependencies,
    "./offlinePlayback": { playbackRestoreBookAfterAction: (_previous: unknown, id: string) => id },
    "./formatting": { durationFromTracks: () => 7200 },
    "./playbackGain": {}, "./bookVolume": {}, "./carPlay": {}, "./playbackPending": {},
    "./native": {}, "./nativeAudioStartup": {}, "./playbackSpeed": {}
  })({ ...f.options, playbackBook: null, persistProgress: () => {} });
}

for (const mode of ["paused", "playing", "pending seek", "untouched", "other book", "cancelled"] as const) {
  test(`removing a download preserves progress and clears only its active session: ${mode}`, async () => {
    const f = fixture();
    f.write(f.local);
    f.options.nativeAudio = mode === "playing";
    f.options.native = mode === "playing";
    f.options.restoredProgressBookId.current = f.book.id;
    f.options.playbackTouchedRef.current = mode !== "untouched";
    f.options.audioRef.current.currentTime = mode === "pending seek" ? 0 : 1100;
    f.options.audioRef.current.paused = mode !== "playing";
    f.options.nativePlaybackPlayingRef.current = mode === "playing";
    f.options.playWhenTrackLoads.current = true;
    f.options.wantsAutoplayRef.current = true;
    f.options.pendingSeekRef.current = mode === "pending seek"
      ? { trackId: "track", positionSeconds: 1800 } : null;
    let activeBook: string | null = f.book.id;
    let track: string | null = "track";
    let playing = mode === "playing";
    f.options.setPlaybackBookId = (id: string | null) => { activeBook = id; };
    f.options.setCurrentTrackId = (id: string | null) => { track = id; };
    f.options.setIsPlaying = (value: boolean) => { playing = value; };
    f.options.setPendingSeek = (seek: unknown) => { f.options.pendingSeekRef.current = seek; };
    let sync: ReturnType<ReturnType<typeof loadHook>>;
    f.options.pausePlayback = () => {
      f.options.audioRef.current.paused = true;
      // Teardown must not replace the checkpoint with an uninitialized clock.
      f.options.audioRef.current.currentTime = 0;
      void sync.persistProgress();
    };
    f.dependencies["./api"].saveProgress = async () => { throw new Error("server unavailable"); };
    sync = loadHook("useProgressSync", f.dependencies)(f.options);
    Object.assign(window, { confirm: () => mode !== "cancelled" });
    const removed: string[] = [];
    let release!: () => void;
    const deletion = new Promise<void>(resolve => { release = resolve; });
    const downloads = loadHook("useOfflineDownloads", {
      ...f.dependencies,
      react: { ...f.dependencies.react, useMemo: (fn: () => unknown) => fn(),
        useState: (value: unknown) => [value, () => {}] },
      "./offlineReadiness": {},
      "./offline": { ...f.dependencies["./offline"],
        removeBookDownload: async (book: { id: string }) => { removed.push(book.id); await deletion; },
        getBookOfflineReadiness: async () => ({ audio: false }) }
    })({ ...f.options, ...sync, booksRef: { current: [f.book] }, capabilities: { downloads: true },
      setDownloadStatus: () => {}, setDownloadedBookIds: () => {}, stopCarPlaybackForRemoval: async () => {} });
    const removing = downloads.removeOfflineDownload(mode === "other book" ? { ...f.book, id: "other" } : f.book);
    const clears = mode !== "other book" && mode !== "cancelled";
    assert.equal(activeBook, clears ? null : "book", "close playback before deleting its source");
    assert.equal(track, clears ? null : "track");
    if (clears) {
      assert.equal(playing, false);
      assert.equal(f.options.pendingSeekRef.current, null);
      assert.equal(f.options.playWhenTrackLoads.current, false);
      assert.equal(f.options.wantsAutoplayRef.current, false);
    }
    assert.equal(f.checkpoint().positionSeconds,
      !clears || mode === "untouched" ? 1060 : mode === "pending seek" ? 1800 : 1100);
    // A slow delete must not clear a different book opened in the meantime.
    activeBook = "new-book";
    track = "new-track";
    release();
    await removing;
    assert.equal(activeBook, "new-book");
    assert.equal(track, "new-track");
    assert.deepEqual(removed, mode === "cancelled" ? [] : [mode === "other book" ? "other" : "book"]);
  });
}

for (const scenario of ["target", "other book", "stop failure"] as const) {
  test(`CarPlay download removal waits for native stop and preserves its final checkpoint: ${scenario}`, async () => {
    const f = fixture();
    f.write(f.local);
    Object.assign(window, { confirm: () => true });
    const react = { ...f.dependencies.react, useMemo: (fn: () => unknown) => fn(),
      useState: (value: unknown) => [value, () => {}] };
    let finishStop!: () => void;
    const stopped = new Promise<void>(resolve => { finishStop = resolve; });
    let owner: string | null = scenario === "other book" ? "other" : "book";
    const session = { bookId: "book", trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800,
      durationSeconds: 7200, finished: false, intentionalRegression: false,
      updatedAt: Date.parse("2026-09-30T12:05:00Z") };
    let finishSync!: () => void;
    const syncing = new Promise<void>(resolve => { finishSync = resolve; });
    let syncFinished = false;
    const car = loadHook("useCarPlay", {
      ...f.dependencies, react,
      "./carLibrary.ts": carLibrary, "./bookCover": { thumbCoverPath: (path: string) => path }, "./bookVolume": { BOOK_GAIN_DEFAULT: 1 },
      "./carPlay": { supportsCarPlay: () => true, setCarPlaybackOwner: (id: string | null) => { owner = id; },
        stopCarPlayback: async (id: string) => {
          assert.equal(id, "book");
          await stopped;
          if (scenario === "stop failure") throw new Error("native stop failed");
          if (owner === id) owner = null;
          return { carOwnedBookId: owner, sessions: scenario === "target" ? [session] : [] };
        }, acknowledgeCarSessions: async () => {} }
    })({ ...f.options, booksRef: { current: [f.book] }, downloadedBookIds: new Set(), bookGains: {},
      flushProgressSaveQueue: async () => { await syncing; syncFinished = true; } });
    let removed = false;
    let notice = "";
    const downloads = loadHook("useOfflineDownloads", {
      ...f.dependencies, react, "./offlineReadiness": {},
      "./formatting": { errorMessage: (error: Error) => error.message },
      "./offline": { ...f.dependencies["./offline"],
        removeBookDownload: async () => {
          assert.equal(owner, scenario === "other book" ? "other" : null);
          assert.equal(f.checkpoint().positionSeconds, scenario === "target" ? 1800 : 1060);
          assert.equal(syncFinished, false, "offline server sync must not hold deletion");
          removed = true;
        }, getBookOfflineReadiness: async () => ({ audio: false }) }
    })({ ...f.options, playbackBook: null, booksRef: { current: [f.book] }, capabilities: { downloads: true },
      stopCarPlaybackForRemoval: car.stopCarPlaybackForRemoval,
      clearPlaybackSession: () => { assert.fail("React has no playback session"); },
      setDownloadStatus: (value: { message: string }) => { notice = value.message; },
      setDownloadedBookIds: () => {} });
    const removing = downloads.removeOfflineDownload(f.book);
    assert.equal(removed, false, "deletion must await native teardown");
    assert.equal(owner, scenario === "other book" ? "other" : "book");
    finishStop();
    await removing;
    assert.equal(removed, scenario !== "stop failure");
    assert.equal(notice, scenario === "stop failure" ? "native stop failed" : "Download removed");
    finishSync();
    await syncing;
  });
}

test("a first native recovery journals its identity before a lost reply and survives another cold start", async () => {
  const f = fixture();
  f.write(reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z"));
  f.options.nativeAudio = true;
  f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
    trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
    updatedAt: Date.parse("2026-09-30T12:05:00Z")
  });
  let server = f.server;
  let journaledAtSave: Progress["recording"];
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress) => {
    journaledAtSave = f.checkpoint()?.recording;
    server = { ...server, ...progress, updatedAt: "1790769600001", accepted: true };
    throw new Error("response lost");
  };
  await f.restore();
  assert.equal(server.bookPositionSeconds, 1800);
  assert.ok(server.recording?.id);
  assert.deepEqual(journaledAtSave, server.recording);

  const reopened = fixture();
  reopened.write(f.checkpoint());
  reopened.options.nativeAudio = true;
  reopened.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
    trackId: "track", positionSeconds: 2000, bookPositionSeconds: 2000, durationSeconds: 7200,
    updatedAt: Date.parse("2026-09-30T12:10:00Z")
  });
  reopened.dependencies["./api"].getProgress = async () => server;
  reopened.dependencies["./api"].saveProgress = async (_book: string, progress: Progress) => {
    const own = progress.recording?.id === server.recording?.id
      && progress.recording!.sequence > server.recording!.sequence;
    if (progress.baseUpdatedAt !== server.updatedAt && !own) return { ...server, accepted: false };
    server = { ...server, ...progress, updatedAt: "1790769600002", accepted: true };
    return server;
  };
  await reopened.restore();
  assert.equal(server.bookPositionSeconds, 2000);
  assert.equal(reopened.seeks.at(-1)!.positionSeconds, 2000);
});

for (const interrupted of [true, false]) {
  test(`native recovery ${interrupted ? "from a clip preview the app never returned from is ignored" : "after a finished clip preview still resumes"}`, async () => {
    const f = fixture();
    f.write(f.local);
    f.options.nativeAudio = true;
    const preview = clips.clipPreviewFlag(f.storage, () => ({ serverKey: "server", userId: "reader" }));
    preview.current = "book";
    if (!interrupted) {
      preview.current = null;
      // The native return/load has acknowledged its durable replacement.
      clips.forgetInterruptedClipPreview(f.storage, "server", "reader", "book");
    }
    // The native player kept checkpointing at the clip while it played.
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 300, bookPositionSeconds: 300, durationSeconds: 7200,
      updatedAt: Date.now() + 5_000
    });
    await f.restore();
    const resumed = interrupted ? 1060 : 300;
    assert.equal(f.seeks.at(-1)!.positionSeconds, resumed);
    assert.ok(f.writes.every(write => write.progress.bookPositionSeconds === resumed));
    assert.equal(clips.interruptedClipPreviewStart(f.storage, "server", "reader", "book") !== null, interrupted);
    if (interrupted) {
      // Relaunch again before native load has replaced the old checkpoint.
      const next = fixture();
      next.write(f.checkpoint());
      next.options.nativeAudio = true;
      next.storage.setItem("operalibre.clipPreview:server:reader:book", f.storage.getItem("operalibre.clipPreview:server:reader:book")!);
      next.dependencies["./nativeAudio"].getNativeAudioRecovery = f.dependencies["./nativeAudio"].getNativeAudioRecovery;
      await next.restore();
      assert.equal(next.seeks.at(-1)!.positionSeconds, resumed);
      assert.ok(next.writes.every(write => write.progress.bookPositionSeconds === resumed));
    }
  });
}

for (const nativeAudio of [false, true]) {
  test(`a lost ${nativeAudio ? "native" : "web"} pause confirmation survives offline ticks and foreground retry`, async () => {
    const f = fixture();
    f.write(reliability.syncedProgress(f.server));
    f.options.nativeAudio = nativeAudio;
    f.options.nativeForegroundSyncGateRef.current.shouldDeferServerAdoption = () => false;
    f.options.restoredProgressBookId.current = "book";
    f.options.playbackTouchedRef.current = true;
    f.options.audioRef.current.currentTime = 1060;
    let server = f.server;
    let offline = false;
    let loseReply = true;
    Object.assign(f.dependencies["./api"], { getFreshProgress: async () => server });
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      if (offline) throw new Error("offline");
      const own = progress.recording && server.recording
        && progress.recording.id === server.recording.id && progress.recording.sequence > server.recording.sequence;
      if (progress.baseUpdatedAt !== server.updatedAt && !own) return { ...server, accepted: false };
      server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
      if (loseReply) { loseReply = false; throw new Error("reply lost after save"); }
      return server;
    };
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    await sync.persistProgress();
    assert.equal(server.bookPositionSeconds, 1060);
    offline = true;
    for (const position of [1200, 1500, 1800]) {
      f.options.audioRef.current.currentTime = position;
      await sync.persistProgress();
    }
    Object.assign(globalThis, { document: { visibilityState: "visible" } });
    await sync.foregroundProgressActionsRef.current.adoptNewerServerProgress();
    assert.equal(f.checkpoint().bookPositionSeconds, 1800);
    assert.equal(f.seeks.length, 0);
    offline = false;
    await sync.persistProgress();
    assert.equal(server.bookPositionSeconds, 1800);
    assert.equal(f.checkpoint().syncStatus, "synced");
    assert.equal(f.options.overruledSaveRef.current.size, 0);
  });
}

for (const store of ["journal", "cache", "device"] as const) {
  for (const online of [false, true]) {
    for (const newerNative of [false, true]) {
      test(`native restore preserves ${store} legacy ordering ${online ? "online" : "offline"} with ${newerNative ? "newer" : "older"} native recovery`, async () => {
        const f = fixture();
        const legacy = { ...f.server, positionSeconds: 3600, bookPositionSeconds: 3600,
          updatedAt: "2026-09-30T12:30:00Z" };
        if (store === "journal") f.write(legacy);
        if (store === "cache") f.dependencies["./offline"].getCachedProgress = async () => legacy;
        if (store === "device") {
          Object.assign(f.book, { deviceBookId: "device-book" });
          f.dependencies["./localLibrary"].getDeviceProgress = () => ({ ...legacy, bookId: "device-book", trackId: "device-track" });
          f.dependencies["./localLibrary"].getDeviceBooks = () => [{ id: "device-book", tracks: [{ id: "device-track" }] }];
        }
        f.options.nativeAudio = true;
        f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
          trackId: "track", positionSeconds: newerNative ? 5400 : 1800, bookPositionSeconds: newerNative ? 5400 : 1800,
          durationSeconds: 7200, updatedAt: Date.parse(newerNative ? "2026-09-30T12:45:00Z" : "2026-09-30T12:00:00Z")
        });
        if (!online) f.dependencies["./api"].getProgress = async () => { throw new Error("offline"); };
        await f.restore();
        const expected = newerNative ? 5400 : 3600;
        assert.equal(f.seeks[0].positionSeconds, expected);
        if (online) {
          assert.equal(f.writes.length, 1);
          assert.equal(f.writes[0].progress.bookPositionSeconds, expected);
        } else {
          assert.deepEqual(f.writes, []);
        }
      });
    }
  }
}

for (const store of ["journal", "cache", "device"] as const) {
  test(`native recovery compares ${store} acknowledgement recording time, not the faster server clock`, async () => {
    const f = fixture();
    const acknowledged = reliability.syncedProgress({ ...f.server, updatedAt: "2026-09-30T13:00:00Z" }, "2026-09-30T11:55:00Z");
    if (store === "journal") f.write(acknowledged);
    if (store === "cache") f.dependencies["./offline"].getCachedProgress = async () => acknowledged;
    if (store === "device") {
      Object.assign(f.book, { deviceBookId: "device-book" });
      f.dependencies["./localLibrary"].getDeviceProgress = () => ({ ...acknowledged, bookId: "device-book", trackId: "device-track" });
      f.dependencies["./localLibrary"].getDeviceBooks = () => [{ id: "device-book", tracks: [{ id: "device-track" }] }];
    }
    f.options.nativeAudio = true;
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
      updatedAt: Date.parse("2026-09-30T12:00:00Z")
    });
    await f.restore();
    assert.equal(f.seeks[0].positionSeconds, 1800);
    assert.equal(f.writes[0].progress.baseUpdatedAt, acknowledged.updatedAt);
    assert.equal(f.writes[0].progress.bookPositionSeconds, 1800);
  });
}

for (const store of ["cache", "device"] as const) {
  for (const pending of [false, true]) {
    for (const newerNative of [false, true]) {
      test(`superseded legacy ${store} cannot hide ${newerNative ? "newer" : "older"} native recovery behind a ${pending ? "pending" : "synced"} journal`, async () => {
        const f = fixture();
        const synced = reliability.syncedProgress({ ...f.server, updatedAt: "2026-09-30T13:01:00Z" }, "2026-09-30T11:56:00Z");
        const journal = pending
          ? reliability.pendingProgress({ ...f.server, positionSeconds: 1200, bookPositionSeconds: 1200,
              updatedAt: "2026-09-30T11:58:00Z" }, synced)
          : synced;
        f.write(journal);
        const stale = { ...f.server, updatedAt: "2026-09-30T13:00:00Z" };
        if (store === "cache") f.dependencies["./offline"].getCachedProgress = async () => stale;
        if (store === "device") {
          Object.assign(f.book, { deviceBookId: "device-book" });
          f.dependencies["./localLibrary"].getDeviceProgress = () => ({ ...stale, bookId: "device-book", trackId: "device-track" });
          f.dependencies["./localLibrary"].getDeviceBooks = () => [{ id: "device-book", tracks: [{ id: "device-track" }] }];
        }
        f.dependencies["./api"].getProgress = async () => { throw new Error("offline"); };
        f.options.nativeAudio = true;
        f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
          trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
          updatedAt: Date.parse(newerNative ? "2026-09-30T12:00:00Z" : "2026-09-30T11:55:00Z")
        });
        await f.restore();
        assert.equal(f.seeks[0].positionSeconds, newerNative ? 1800 : journal.positionSeconds);
        assert.deepEqual(f.writes, []);
      });
    }
  }
}

test("a fresh chapter selection uses a newer shelf revision without requiring restore", async () => {
  const f = fixture();
  const prior = reliability.syncedProgress(f.server, "2026-09-30T12:00:00Z");
  f.write(prior);
  const refreshed = { ...f.server, positionSeconds: 2500, bookPositionSeconds: 2500, updatedAt: "1790769720000" };
  Object.assign(f.shelf(), refreshed);
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.checkpoint().updatedAt, prior.updatedAt);
  controlsFor(f).seekBookPositionInBook(f.book, 1800);
  assert.equal(f.options.explicitSessionStartBookIdRef.current, "book");
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    return progress.baseUpdatedAt === refreshed.updatedAt
      ? { ...refreshed, ...progress, updatedAt: "1790769840000", accepted: true }
      : { ...refreshed, accepted: false };
  };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  await sync.persistProgress();
  assert.equal(f.writes[0].progress.baseUpdatedAt, refreshed.updatedAt);
  assert.equal(f.writes[0].options.intentionalSeek, true);
  assert.equal(f.checkpoint().positionSeconds, 1800);
  assert.equal(f.checkpoint().accepted, true);
});

for (const finishedOverride of [true, null]) {
  test(`a seek to the start of a book ${finishedOverride ? "marked finished" : "in progress"} is saved with what the listener could see`, async () => {
    const f = fixture();
    f.write(reliability.syncedProgress(f.server, "2026-09-30T12:00:00Z"));
    Object.assign(f.shelf(), { finishedOverride, finishedMarkedAt: finishedOverride ? 1790769500000 : undefined });
    controlsFor(f).seekBookPositionInBook(f.book, 5);
    // The seek waits for its track to load, and the shelf refreshes meanwhile.
    Object.assign(f.shelf(), { finishedOverride: true, finishedMarkedAt: 1790769700000 });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    await sync.persistProgress();
    assert.equal(f.writes[0].progress.bookPositionSeconds, 5);
    assert.equal(f.writes[0].options.seenFinishedMark, finishedOverride ? 1790769500000 : undefined);
    assert.equal(seekIntent.progressSeekFlags(5, f.writes[0].options).intentionalSeek, finishedOverride === true);
  });
}

for (const updatedAt of ["2026-09-30T11:00:00Z", "2026-09-30T15:00:00Z"]) {
  test(`a new seek never uses a locally summarized ${updatedAt} device timestamp as its server base`, async () => {
    const f = fixture();
    const local = reliability.pendingProgress({ ...f.local, updatedAt }, reliability.syncedProgress(f.server));
    f.write(local);
    Object.assign(f.shelf(), reliability.summarizeBookProgress(f.book, local));
    controlsFor(f).seekBookPositionInBook(f.book, 1800);
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    await sync.persistProgress();
    assert.equal(f.writes[0].progress.baseUpdatedAt, f.server.updatedAt);
    assert.equal(f.writes[0].options.intentionalSeek, true);
  });
}

test("an already journaled seek cannot borrow a later shelf revision on retry", async () => {
  const f = fixture();
  f.write(reliability.syncedProgress(f.server));
  controlsFor(f).seekBookPositionInBook(f.book, 1800);
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    throw new Error("offline");
  };
  const refs: Array<{ current: unknown }> = [];
  let refIndex = 0;
  f.dependencies.react.useRef = (value: unknown) => refs[refIndex++] ?? (refs[refIndex - 1] = { current: value });
  const render = () => {
    refIndex = 0;
    return loadHook("useProgressSync", f.dependencies)(f.options);
  };
  let sync = render();
  await sync.persistProgress();
  const refreshed = { ...f.server, positionSeconds: 2500, bookPositionSeconds: 2500, updatedAt: "1790769720000" };
  Object.assign(f.shelf(), refreshed);
  sync = render();
  await sync.persistProgress();
  assert.equal(f.writes[1].progress.baseUpdatedAt, f.server.updatedAt);
  assert.equal(f.writes[1].options.intentionalSeek, true, "the original seek still has retry authorization");
  controlsFor(f).seekBookPositionInBook(f.book, 2000);
  await sync.persistProgress();
  assert.equal(f.writes[2].progress.baseUpdatedAt, refreshed.updatedAt);
  assert.equal(f.writes[2].progress.positionSeconds, 2000);
});

test("restore uploads a newer offline checkpoint even when the device clock is slow", async () => {
  const f = fixture();
  f.write(f.local);
  await f.restore();
  assert.equal(f.seeks[0].positionSeconds, 1060);
  assert.equal(f.writes.length, 1);
  assert.equal(f.writes[0].progress.bookPositionSeconds, 1060);
  assert.equal(f.writes[0].progress.baseUpdatedAt, f.server.updatedAt);
  assert.equal(f.canonical[0].bookPositionSeconds, 1060);
  assert.equal(f.options.playbackTouchedRef.current, false);
});

test("restore retries failed reads and opening an acknowledged position sends nothing", async () => {
  const f = fixture();
  f.write(reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z"));
  let reads = 0;
  f.dependencies["./api"].getProgress = async () => {
    reads += 1;
    if (reads < 3) throw new Error("offline");
    return f.server;
  };
  await f.restore();
  assert.equal(reads, 3);
  assert.equal(f.seeks[0].positionSeconds, 1000);
  assert.deepEqual(f.writes, []);
});

test("an offline near-zero seek keeps its intent through slow-clock restoration", async () => {
  const f = fixture();
  f.write({ ...f.local, positionSeconds: 20, bookPositionSeconds: 20 });
  seekIntent.recordProgressSeekIntent(f.storage, "server", "reader", "book", 20,
    reliability.progressTimestamp(f.local.updatedAt));
  await f.restore();
  assert.equal(f.seeks[0].positionSeconds, 20);
  assert.equal(f.writes[0].options.intentionalSeek, true);
  assert.equal(f.writes[0].options.intentionalRegression, true);
});

test("library reconnect uploads dirty slow-clock progress without opening that book", async () => {
  const f = fixture();
  f.write(f.local);
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  // Finish the cache-read/save microtasks started by the library's independent reconciliation.
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.writes.length, 1);
  assert.equal(f.writes[0].progress.bookPositionSeconds, 1060);
  assert.equal(f.writes[0].progress.baseUpdatedAt, f.server.updatedAt);
});

// Browsers cap all in-flight keepalive bodies at 64 KB together and keep a
// timed-out one open, so only the save queued as the page hides or closes may
// outlive it; routine playback saves and the library replay stay cancellable.
test("only the save queued as the page goes away asks to outlive it", async () => {
  const keepalive = (write: { options?: unknown } | undefined) =>
    (write?.options as { keepalive?: boolean } | undefined)?.keepalive === true;
  const replay = fixture();
  replay.write(replay.local);
  await loadHook("useLibrary", replay.dependencies)(replay.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(replay.writes.length, 1);
  assert.equal(keepalive(replay.writes[0]), false);

  const playback = fixture();
  playback.options.restoredProgressBookId.current = "book";
  playback.options.playbackTouchedRef.current = true;
  const sync = loadHook("useProgressSync", playback.dependencies)(playback.options);
  await sync.persistProgress();
  // Moved since that save, so the hide has something to send.
  playback.options.audioRef.current.currentTime += 5;
  await sync.persistProgress({ keepalive: true });
  assert.deepEqual(playback.writes.map(keepalive), [false, true]);
});

// Every app switch hides the page. A paused player the server has already
// acknowledged at this spot sends nothing; anything unacknowledged still goes.
test("hiding a paused player the server already acknowledged sends no write", async () => {
  const f = fixture();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.audioRef.current.currentTime = 42;
  const settings = { current: { rate: 1 } };
  f.options.playbackSettingsRef = settings;
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  await sync.persistProgress();
  assert.equal(f.writes.length, 1);
  assert.equal(f.checkpoint().syncStatus, "synced");
  const checkpoint = f.checkpoint();

  await sync.persistProgress({ keepalive: true });
  await sync.persistProgress({ keepalive: true });
  assert.equal(f.writes.length, 1, "nothing changed since the acknowledged save");
  assert.deepEqual(f.checkpoint(), checkpoint, "the acknowledged checkpoint is left as it is");

  // A routine save is not a hide and is not skipped.
  await sync.persistProgress();
  assert.equal(f.writes.length, 2);

  // A speed changed while paused is still sent.
  settings.current = { rate: 1.5 };
  await sync.persistProgress({ keepalive: true });
  assert.equal(f.writes.length, 3);
  await sync.persistProgress({ keepalive: true });
  assert.equal(f.writes.length, 3);

  // Moving, or playing, makes the hide send again.
  f.options.audioRef.current.currentTime = 50;
  await sync.persistProgress({ keepalive: true });
  assert.equal(f.writes.length, 4);
  f.options.audioRef.current.paused = false;
  await sync.persistProgress({ keepalive: true });
  assert.equal(f.writes.length, 5);
});

test("a hide still sends a save the server never acknowledged", async () => {
  const f = fixture();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.audioRef.current.currentTime = 42;
  const saveProgress = f.dependencies["./api"].saveProgress;
  let reachable = false;
  f.dependencies["./api"].saveProgress = async (...args: Parameters<typeof saveProgress>) => {
    if (!reachable) {
      f.writes.push({ progress: args[1], options: args[2] });
      throw new TypeError("Load failed");
    }
    return saveProgress(...args);
  };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  await sync.persistProgress();
  assert.equal(f.checkpoint().syncStatus, "pending");
  reachable = true;
  await sync.persistProgress({ keepalive: true });
  assert.equal(f.writes.length, 2, "the failed save is retried as the page hides");
  assert.equal(f.checkpoint().syncStatus, "synced");
});

test("untouched playback writes nothing and a pending seek persists its target", async () => {
  const f = fixture();
  f.options.restoredProgressBookId.current = "book";
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  await sync.persistProgress();
  assert.equal(f.checkpoint(), null);
  assert.equal(f.writes.length, 0);
  f.options.playbackTouchedRef.current = true;
  f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 1800 };
  await sync.persistProgress();
  assert.equal(f.writes[0].progress.positionSeconds, 1800);
  assert.equal(f.checkpoint().positionSeconds, 1800);
  assert.equal(f.checkpoint().syncStatus, "synced");
});

test("an acknowledged in-flight save rebases the queued edit without replacing its target", async () => {
  const f = fixture();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  let respond!: (value: Progress) => void;
  const firstResponse = new Promise<Progress>(resolve => { respond = resolve; });
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    if (f.writes.length === 1) return firstResponse;
    return { ...f.server, ...progress, updatedAt: "1790769660001" };
  };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 1060 };
  const drain = sync.persistProgress();
  f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 1090 };
  void sync.persistProgress();
  assert.equal(f.checkpoint().positionSeconds, 1090);
  respond({ ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060, updatedAt: "1790769660000", accepted: true });
  await drain;
  assert.equal(f.writes.length, 2);
  assert.equal(f.writes[1].progress.baseUpdatedAt, "1790769660000");
  assert.equal(f.writes[1].progress.positionSeconds, 1090);
  assert.equal(f.checkpoint().positionSeconds, 1090);
  assert.equal(f.checkpoint().syncStatus, "synced");
});

for (const durations of [[3600], [1800, 1800]]) {
  test(`the playback controls seek to the exact end across ${durations.length} tracks`, () => {
    const f = fixture();
    const noop = () => {};
    const book = { ...f.book, durationSeconds: 3600,
      tracks: durations.map((durationSeconds, index) => ({ id: `track-${index}`, durationSeconds })) };
    const controls = loadHook("usePlaybackControls", {
      ...f.dependencies,
      "./offlinePlayback": { playbackRestoreBookAfterAction: (_previous: unknown, id: string) => id },
      "./formatting": { durationFromTracks: () => 3600 },
      "./playbackGain": {}, "./bookVolume": {}, "./carPlay": {}, "./playbackPending": {},
      "./native": {}, "./nativeAudioStartup": {}, "./playbackSpeed": {}
    })({ ...f.options, playbackBook: null, persistProgress: noop });
    controls.seekBookPositionInBook(book, 3600);
    assert.deepEqual(f.seeks[0], { trackId: `track-${durations.length - 1}`, positionSeconds: durations[durations.length - 1] });
    assert.equal(f.options.intentionalSeekTargetRef.current.get("book"), 3600);
    assert.equal(f.options.explicitSessionStartBookIdRef.current, "book");
  });
}

test("a failed save leaves a durable dirty checkpoint with its original causal base", async () => {
  const f = fixture();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 1060 };
  f.dependencies["./api"].saveProgress = async () => { throw new Error("offline"); };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  await sync.persistProgress();
  assert.equal(f.checkpoint().syncStatus, "pending");
  assert.equal(f.checkpoint().baseUpdatedAt, f.server.updatedAt);
  assert.equal(f.checkpoint().positionSeconds, 1060);
  f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 1090 };
  await sync.persistProgress();
  assert.equal(f.checkpoint().baseUpdatedAt, f.server.updatedAt);
  assert.equal(f.checkpoint().positionSeconds, 1090);
});

// An update the server has not finished answers every save with 503 and
// Retry-After. A paused player sends nothing more, so the refused position
// has to wait in the checkpoint until the library's retry finds the server back.
test("a save refused while the server finishes an update is replayed when it is back", async () => {
  const f = fixture();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 1060 };
  const api = f.dependencies["./api"];
  const save = api.saveProgress;
  const notReady = Object.assign(new Error("OperaLibre is finishing an update."), { status: 503, retryAfterSeconds: 5 });
  api.saveProgress = async () => { throw notReady; };
  api.isServerNotReadyError = (error: unknown) => error === notReady;
  await loadHook("useProgressSync", f.dependencies)(f.options).persistProgress();
  assert.equal(f.checkpoint().syncStatus, "pending");
  assert.equal(f.writes.length, 0);

  api.saveProgress = save;
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.writes.length, 1);
  assert.equal(f.writes[0].progress.positionSeconds, 1060);
  assert.equal(f.writes[0].progress.baseUpdatedAt, f.server.updatedAt);
});

test("a restore response cannot overwrite listening recorded while its read was in flight", () => {
  const f = fixture();
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.write(f.local);
  sync.storeCanonicalServerProgress(f.book, f.server, null);
  assert.equal(f.checkpoint().syncStatus, "pending");
  assert.equal(f.checkpoint().positionSeconds, 1060);
  assert.equal(f.checkpoint().baseUpdatedAt, f.server.updatedAt);
});

test("a playing window cannot claim another window's rewind from the shared journal", async () => {
  const a = fixture();
  const seed = reliability.syncedProgress({ ...a.local, accepted: true, updatedAt: a.server.updatedAt },
    a.local.localUpdatedAt, a.local);
  a.write(seed);
  // Both players resume the same owned checkpoint before the rewind.
  Object.assign(a.dependencies["./api"], { getProgress: async () => null });
  await a.restore();
  const b = fixture(a.storage);
  b.dependencies["./reliability"] = await import(new URL("../src/reliability.ts?playing-window", import.meta.url).href);
  Object.assign(b.dependencies["./api"], { getProgress: async () => null });
  await b.restore();
  const secondPlayer = loadHook("useProgressSync", b.dependencies)(b.options);
  a.options.playbackTouchedRef.current = b.options.playbackTouchedRef.current = true;
  a.options.intentionalSeekGenerationRef.current.set("book", 1);
  a.options.intentionalSeekTargetRef.current.set("book", 90);
  a.options.audioRef.current.currentTime = 90;
  b.options.audioRef.current.currentTime = 1062;
  seekIntent.recordProgressSeekIntent(a.storage, "server", "reader", "book", 90);
  let finish!: (saved: Progress) => void;
  let rewind!: Progress;
  a.dependencies["./api"].saveProgress = async (_id: string, progress: Progress) => {
    rewind = progress;
    return new Promise<Progress>(resolve => { finish = resolve; });
  };
  const firstPlayer = loadHook("useProgressSync", a.dependencies)(a.options);
  const saving = firstPlayer.persistProgress();
  await secondPlayer.persistProgress();
  assert.equal(b.writes.length, 0);
  assert.equal(b.checkpoint().positionSeconds, 90, "the pending seek must survive offline");
  const revision = "1790769660000";
  finish({ ...a.server, ...rewind, recording: { ...rewind.recording!, deliberate: true }, accepted: true, updatedAt: revision });
  await saving;
  assert.equal(b.checkpoint().updatedAt, revision);
  await secondPlayer.persistProgress();
  assert.equal(b.writes.length, 1);
  const tick = b.writes[0].progress;
  assert.equal(tick.positionSeconds, 1062);
  assert.equal(tick.baseUpdatedAt, seed.updatedAt);
  assert.notEqual(tick.recording?.parentEditId, rewind.recording?.editId);
  assert.notEqual(tick.recording?.branchId, rewind.recording?.branchId);
  assert.ok((tick.recording?.priorBranches?.[rewind.recording!.branchId!] ?? 0) < rewind.recording!.sequence);
  assert.equal(b.writes[0].options.intentionalSeek, false);
});

for (const source of ["server revision", "pending edit", "local shelf summary", "shelf summary with empty base"]) {
  test(`continuing a sample saves from the adopted ${source}`, async () => {
    const f = fixture();
    const latest = { ...f.server, bookPositionSeconds: 2400, positionSeconds: 2400, updatedAt: "1790769660000" };
    const pending = reliability.pendingProgress({ ...latest, positionSeconds: 2410, bookPositionSeconds: 2410 },
      reliability.syncedProgress(latest));
    pending.updatedAt = new Date(Number(latest.updatedAt) + 2000).toISOString();
    if (source === "shelf summary with empty base") {
      pending.baseUpdatedAt = "";
      pending.acknowledgedUpdatedAt = undefined;
    }
    const summary = reliability.summarizeBookProgress(f.book, pending);
    const shelf = reliability.progressFromBookSummary(f.book.id, summary);
    const local = source === "pending edit" ? pending : source === "server revision" ? f.server : shelf;
    f.options.playbackBaselineRef.current = reliability.syncedProgress(f.server);
    f.options.restoredProgressBookId.current = f.book.id;
    const noop = () => {};
    Object.assign(f.dependencies["./api"], { getProgress: async () => latest });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    const controls = loadHook("usePlaybackControls", {
      ...f.dependencies,
      "./offlinePlayback": { playbackRestoreBookAfterAction: () => f.book.id },
      "./formatting": { durationFromTracks: () => 7200 },
      "./playbackGain": {}, "./bookVolume": { BOOK_GAIN_DEFAULT: 1 }, "./carPlay": { carPlaybackOwnsEngine: () => false },
      "./playbackPending": {}, "./native": { haptic: noop }, "./nativeAudioStartup": {}, "./playbackSpeed": {}
    })({ ...f.options, ...sync, lastKnownProgressFor: () => local,
      playPendingBookIdRef: { current: null }, playbackBookIdRef: { current: f.book.id },
      playbackGainRef: { current: 1 }, gainChainRef: { current: { isAttachedTo: () => false } },
      autoResumePlayEventPendingRef: { current: false }, setPlayPending: noop, setPreparingTrack: noop, setPlaybackError: noop });
    f.options.audioRef.current.play = async () => {};
    assert.equal(await controls.continuePreview(f.book, undefined, () => true), true);
    await sync.flushProgressSaveQueue();
    assert.equal(f.writes[0].progress.baseUpdatedAt, source === "shelf summary with empty base" ? "" : latest.updatedAt);
    assert.equal(f.writes[0].progress.positionSeconds, source === "server revision" ? latest.positionSeconds : pending.positionSeconds);
    if (source === "pending edit") assert.equal(f.writes[0].progress.recording?.parentEditId, pending.recording!.editId);
    assert.equal(f.writes[0].options.intentionalSeek, false);
  });
}

test("a rejected same-position response never rebases a newer queued checkpoint", async () => {
  const f = fixture();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  let respond!: (value: Progress) => void;
  const firstResponse = new Promise<Progress>(resolve => { respond = resolve; });
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    if (f.writes.length === 1) return firstResponse;
    return { ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060, updatedAt: "1790769660000", accepted: false };
  };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 1060 };
  const drain = sync.persistProgress();
  f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 1090 };
  void sync.persistProgress();
  respond({ ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060, updatedAt: "1790769660000", accepted: false });
  await drain;
  assert.equal(f.writes[1].progress.baseUpdatedAt, f.server.updatedAt);
  assert.equal(f.checkpoint().positionSeconds, 1060);
});

for (const nativeAudio of [false, true]) {
  test(`a rejected ${nativeAudio ? 'native' : 'web'} playhead never borrows the canonical base on the next tick`, async () => {
    const f = fixture();
    f.options.nativeAudio = nativeAudio;
    f.options.restoredProgressBookId.current = "book";
    f.options.playbackTouchedRef.current = true;
    f.options.audioRef.current.paused = false;
    f.options.nativePlaybackPlayingRef.current = true;
    f.options.audioRef.current.currentTime = 3600;
    f.write(reliability.syncedProgress(f.server));
    const rejected = { ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800,
      updatedAt: "1790769660000", accepted: false };
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      return rejected;
    };
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    await sync.persistProgress();
    assert.equal(f.checkpoint().positionSeconds, 1800);
    assert.equal(f.checkpoint().baseUpdatedAt, f.server.updatedAt);
    assert.equal(f.checkpoint().acknowledgedUpdatedAt, rejected.updatedAt);
    f.options.audioRef.current.currentTime = 3610;
    await sync.persistProgress();
    assert.equal(f.writes[1].progress.baseUpdatedAt, f.server.updatedAt);
    assert.equal(f.writes[1].progress.positionSeconds, 3610);
    // A resumed optimistic player journals while its server read is pending,
    // and must retain the same rejected base even before it can send again.
    f.options.resumeReconciliationBookIdRef.current = "book";
    f.options.audioRef.current.currentTime = 3620;
    await sync.persistProgress();
    assert.equal(f.checkpoint().syncStatus, "pending");
    assert.equal(f.checkpoint().positionSeconds, 3620);
    assert.equal(f.checkpoint().baseUpdatedAt, f.server.updatedAt);
    f.options.resumeReconciliationBookIdRef.current = null;
    // A genuinely new deliberate seek is allowed to use the observed reply.
    f.options.intentionalSeekGenerationRef.current.set("book", 1);
    f.options.intentionalSeekTargetRef.current.set("book", 2400);
    f.options.pendingSeekRef.current = { trackId: "track", positionSeconds: 2400 };
    await sync.persistProgress();
    assert.equal(f.writes[2].progress.positionSeconds, 2400);
    assert.equal(f.writes[2].progress.baseUpdatedAt, rejected.updatedAt);
    assert.equal(f.writes[2].options.intentionalSeek, true);
  });
}

// The library's reconnect replay and the restore both send the offline
// checkpoint. Whichever answer lands first heals the journal; the second
// response must still move the player to the server's position.
for (const [competingEdit, resendFails] of [[false, false], [true, false], [false, true], [true, true]]) {
  test(`restore ${competingEdit ? "keeps a pending edit made" : "adopts the server after the journal was healed"} while its replay was ${resendFails ? "lost" : "rejected"}`, async () => {
    const f = fixture();
    f.write(f.local);
    const rejected = { ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800,
      updatedAt: "1790769660000", accepted: false };
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      if (competingEdit) {
        f.write(reliability.pendingProgress({ ...f.server, positionSeconds: 1090, bookPositionSeconds: 1090,
          updatedAt: "2026-09-30T11:58:00Z" }, f.checkpoint()));
      } else {
        sync.storeCanonicalServerProgress(f.book, rejected, f.local);
      }
      if (resendFails) throw new TypeError("Failed to fetch");
      return rejected;
    };
    await f.restore();
    assert.equal(f.writes.length, 1);
    if (competingEdit) {
      assert.equal(f.seeks[f.seeks.length - 1].positionSeconds, 1060);
      assert.equal(f.checkpoint().syncStatus, "pending");
      assert.equal(f.checkpoint().bookPositionSeconds, 1090);
    } else {
      assert.equal(f.seeks[f.seeks.length - 1].positionSeconds, 1800);
      assert.equal(f.checkpoint().syncStatus, "synced");
      assert.equal(f.checkpoint().bookPositionSeconds, 1800);
      // The first replay records the refusal; adopting its position consumes it.
      assert.equal(f.options.overruledSaveRef.current.has("book"), false);
    }
  });
}

test("lost restore resend keeps the newer server revision fetched after library replay", async () => {
  const f = fixture();
  f.write(f.local);
  const libraryRevision = { ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800,
    updatedAt: "1790769660000", accepted: false };
  const fetchedRevision = { ...f.server, positionSeconds: 2100, bookPositionSeconds: 2100,
    updatedAt: "1790769720000" };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  let respondToLibrary!: (progress: Progress) => void;
  const libraryReply = new Promise<Progress>(resolve => { respondToLibrary = resolve; });
  let markLibrarySent!: () => void;
  const librarySent = new Promise<void>(resolve => { markLibrarySent = resolve; });
  let markOptimisticSeek!: () => void;
  const optimisticSeek = new Promise<void>(resolve => { markOptimisticSeek = resolve; });
  f.options.setPendingSeek = (location: typeof f.seeks[number]) => {
    f.seeks.push(location);
    markOptimisticSeek();
  };
  f.dependencies["./api"].getProgress = async () => fetchedRevision;
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    if (f.writes.length === 1) {
      markLibrarySent();
      return libraryReply;
    }
    throw new TypeError("Failed to fetch");
  };
  const library = loadHook("useLibrary", f.dependencies)(f.options);
  await library.loadBooks();
  await librarySent;
  const restoring = f.restore();
  await optimisticSeek;
  respondToLibrary(libraryRevision);
  await restoring;
  assert.equal(f.writes.length, 2);
  assert.equal(f.seeks.at(-1)?.positionSeconds, 2100);
  assert.equal(f.checkpoint().bookPositionSeconds, 2100);
});

// The usual reconnect: the library replay is accepted and heals the journal
// to the new revision at the same position, then the restore's duplicate
// replay is refused for its stale base. Nothing was overruled, so no marker
// may be left behind to make a later foreground return adopt the server.
test("a duplicate replay refused after an accepted one leaves no overruled marker", async () => {
  const f = fixture();
  f.write(f.local);
  const accepted = { ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060, updatedAt: "1790769660000" };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    f.write(reliability.syncedProgress(accepted, f.local.localUpdatedAt));
    return { ...accepted, accepted: false };
  };
  await f.restore();
  assert.equal(f.writes.length, 1);
  assert.equal(f.checkpoint().syncStatus, "synced");
  assert.equal(f.checkpoint().bookPositionSeconds, 1060);
  assert.equal(f.seeks[f.seeks.length - 1].positionSeconds, 1060);
  assert.equal(f.options.overruledSaveRef.current.has("book"), false);
});

for (const nativeAudio of [false, true]) {
  test(`a healed ${nativeAudio ? "native" : "web"} restore preserves subsequent offline listening on foreground return`, async () => {
    const f = fixture();
    f.options.nativeAudio = nativeAudio;
    f.options.nativeForegroundSyncGateRef.current.shouldDeferServerAdoption = () => false;
    f.write(f.local);
    const rejected = { ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800,
      updatedAt: "1790769660000", accepted: false };
    let offline = false;
    f.dependencies["./api"].saveProgress = async () => {
      if (offline) throw new Error("offline");
      sync.storeCanonicalServerProgress(f.book, rejected, f.local);
      return rejected;
    };
    Object.assign(f.dependencies["./api"], { getFreshProgress: async () => ({ ...rejected, accepted: undefined }) });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    f.options.setPendingSeek = (seek: any) => { f.seeks.push(seek); f.options.pendingSeekRef.current = seek; };
    await f.restore();
    assert.equal(f.options.pendingSeekRef.current.positionSeconds, 1800);

    // The engine applies the restore, then listens further without a new seek.
    f.options.pendingSeekRef.current = null;
    f.options.playbackTouchedRef.current = true;
    f.options.audioRef.current.currentTime = 2000;
    offline = true;
    await sync.persistProgress();
    assert.equal(f.checkpoint().bookPositionSeconds, 2000);
    assert.equal(f.checkpoint().syncStatus, "pending");
    assert.equal(f.options.queuedProgressSaves.current.size, 0);
    const seeksBeforeForeground = f.seeks.length;
    offline = false;
    Object.assign(globalThis, { document: { visibilityState: "visible" } });
    await sync.foregroundProgressActionsRef.current.adoptNewerServerProgress();
    assert.equal(f.seeks.length, seeksBeforeForeground);
    assert.equal(f.checkpoint().bookPositionSeconds, 2000);
    assert.equal(f.checkpoint().syncStatus, "pending");
  });
}

for (const interruption of ["cancel", "action", "listening"] as const) {
  test(`a healed restore interrupted by ${interruption} retains conflict protection`, async () => {
    const f = fixture();
    f.write(f.local);
    const rejected = { ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800,
      updatedAt: "1790769660000", accepted: false };
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    f.dependencies["./api"].saveProgress = async () => {
      sync.storeCanonicalServerProgress(f.book, rejected, f.local);
      if (interruption === "cancel") f.cancelRestore();
      if (interruption === "action") f.options.playbackActionVersionRef.current += 1;
      if (interruption === "listening") f.options.progressMutationVersion.current += 1;
      return rejected;
    };
    await f.restore();
    assert.equal(f.seeks.at(-1)?.positionSeconds, 1060);
    assert.equal(f.checkpoint().baseUpdatedAt, f.server.updatedAt);
    assert.equal(f.options.overruledSaveRef.current.has("book"), true);
  });
}

test("cancelling restore before a position is staged preserves an earlier refusal", async () => {
  const f = fixture();
  f.write(f.local);
  f.options.overruledSaveRef.current.set("book", f.local);
  f.dependencies["./offline"].getCachedProgress = async () => {
    await Promise.resolve();
    f.cancelRestore();
    return null;
  };
  await f.restore();
  assert.equal(f.seeks.length, 0);
  assert.equal(f.options.overruledSaveRef.current.get("book"), f.local);
});

test("newer native recovery retains the rejected base until canonical restore is staged", async () => {
  const f = fixture();
  const rejected = reliability.syncedProgress({ ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800,
    updatedAt: "1790769660000", accepted: false }, "2026-09-30T12:01:00Z");
  rejected.baseUpdatedAt = f.server.updatedAt;
  f.write(rejected);
  f.options.nativeAudio = true;
  f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
    trackId: "track", positionSeconds: 3610, bookPositionSeconds: 3610, durationSeconds: 7200,
    updatedAt: Date.parse("2026-09-30T12:02:00Z")
  });
  f.dependencies["./api"].getProgress = async () => rejected;
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    return rejected;
  };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  await f.restore();
  assert.equal(f.writes[0].progress.baseUpdatedAt, f.server.updatedAt);
  assert.equal(f.seeks[f.seeks.length - 1].positionSeconds, 1800);
  assert.equal(f.checkpoint().baseUpdatedAt, rejected.updatedAt);
});

for (const scenario of ["automatic", "replayed seek", "new seek"] as const) {
  test(`CarPlay ${scenario} preserves conflict ownership`, async () => {
    const f = fixture();
    const rejected = reliability.syncedProgress({ ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800,
      updatedAt: "1790769660000", accepted: false }, "2026-09-30T12:01:00Z");
    rejected.baseUpdatedAt = f.server.updatedAt;
    f.write(rejected);
    const session = { bookId: "book", trackId: "track", positionSeconds: 3600, bookPositionSeconds: 3600,
      durationSeconds: 7200, finished: false, intentionalRegression: scenario !== "automatic",
      updatedAt: Date.parse(scenario === "replayed seek" ? "2026-09-30T12:01:00Z" : "2026-09-30T12:02:00Z") };
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    const car = loadHook("useCarPlay", {
      ...f.dependencies,
      react: { ...f.dependencies.react, useMemo: (fn: () => unknown) => fn(), useState: (value: unknown) => [value, () => {}] },
      "./carLibrary.ts": carLibrary, "./bookCover": { thumbCoverPath: (path: string) => path }, "./bookVolume": { BOOK_GAIN_DEFAULT: 1 },
      "./carPlay": { supportsCarPlay: () => true, setCarPlaybackOwner: () => {},
        getCarPlayState: async () => ({ sessions: [session] }), acknowledgeCarSessions: async () => {} }
    })({ ...f.options, booksRef: { current: [f.book] }, downloadedBookIds: new Set(), bookGains: {},
      flushProgressSaveQueue: sync.flushProgressSaveQueue });
    await car.adoptCarPlaybackState();
    assert.equal(f.writes.length, 1);
    assert.equal(f.writes[0].progress.baseUpdatedAt,
      scenario === "new seek" ? rejected.updatedAt : f.server.updatedAt);
    assert.equal(f.writes[0].options.intentionalSeek, scenario === "new seek");
  });
}

for (const [action, target, resetBypass] of [
  ["forward seek", 1030, false], ["rewind", 400, true], ["restart", 0, true]
] as const) {
  test(`CarPlay ${action} keeps seek authorization and its reset policy after a near-zero clock replaces the queued target`, async () => {
    const f = fixture();
    f.write(reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z"));
    f.options.acknowledgedServerPositionRef.current.set("book", 1000);
    f.options.restoredProgressBookId.current = "book";
    f.options.playbackTouchedRef.current = true;
    let release!: () => void;
    const blocked = new Promise<void>(resolve => { release = resolve; });
    f.dependencies["./api"].saveProgress = async (bookId: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      if (bookId === "blocker") await blocked;
      return { ...f.server, ...progress, bookId, updatedAt: "1790769660000", accepted: true };
    };
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    // An unrelated in-flight save holds the drain while the native target is replaced.
    f.options.queuedProgressSaves.current.set("blocker", {
      bookId: "blocker", progress: { ...f.server, bookId: "blocker" }, isPaused: true,
      intentionalSeekGeneration: 0, intentionalRegression: false
    });
    const draining = sync.flushProgressSaveQueue();
    let sessionQueued!: () => void;
    const queued = new Promise<void>(resolve => { sessionQueued = resolve; });
    const session = { bookId: "book", trackId: "track", positionSeconds: target, bookPositionSeconds: target,
      durationSeconds: 7200, finished: false, intentionalRegression: true,
      updatedAt: Date.parse("2026-09-30T12:05:00Z") };
    const car = loadHook("useCarPlay", {
      ...f.dependencies,
      react: { ...f.dependencies.react, useMemo: (fn: () => unknown) => fn(), useState: (value: unknown) => [value, () => {}] },
      "./carLibrary.ts": carLibrary, "./bookCover": { thumbCoverPath: (path: string) => path }, "./bookVolume": { BOOK_GAIN_DEFAULT: 1 },
      "./carPlay": { supportsCarPlay: () => true, setCarPlaybackOwner: () => {},
        getCarPlayState: async () => ({ carOwnedBookId: "book", sessions: [session] }), acknowledgeCarSessions: async () => {} }
    })({ ...f.options, booksRef: { current: [f.book] }, downloadedBookIds: new Set(), bookGains: {},
      updateBookProgress: sessionQueued, flushProgressSaveQueue: sync.flushProgressSaveQueue });
    const adopting = car.adoptCarPlaybackState();
    await queued;
    assert.equal(f.checkpoint().bookPositionSeconds, target);
    assert.equal(f.options.queuedProgressSaves.current.get("book").carSeek, true);
    assert.equal(seekIntent.readProgressSeekIntent(f.storage, "server", "reader", "book")?.targetBookPosition, target);
    f.options.audioRef.current.currentTime = 1;
    const persisting = sync.persistProgress();
    assert.equal(f.options.queuedProgressSaves.current.get("book").progress.bookPositionSeconds, 1);
    assert.equal(f.writes.length, 1, "the native target and replacement must both wait for the drain");
    release();
    await Promise.all([draining, adopting, persisting]);
    assert.equal(f.writes.length, 2);
    assert.equal(f.writes[1].progress.bookPositionSeconds, 1);
    assert.deepEqual(f.writes.map(write => write.options.intentionalRegression), [false, resetBypass]);
    assert.equal(f.writes[1].options.intentionalSeek, true, "skipped distance must retain seek authorization");
  });
}

test("idle conflict adoption stages canonical position before advancing the playback base", async () => {
  const f = fixture();
  const rejected = { ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800,
    updatedAt: "1790769660000", accepted: false };
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.audioRef.current.currentTime = 3600;
  f.write(reliability.syncedProgress(f.server));
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    return rejected;
  };
  Object.assign(f.dependencies["./api"], { getFreshProgress: async () => ({ ...rejected, accepted: undefined }) });
  f.options.setPendingSeek = (seek: any) => { f.seeks.push(seek); f.options.pendingSeekRef.current = seek; };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  await sync.persistProgress();
  Object.assign(globalThis, { document: { visibilityState: "visible" } });
  await sync.foregroundProgressActionsRef.current.adoptNewerServerProgress();
  assert.equal(f.options.pendingSeekRef.current.positionSeconds, 1800);
  assert.equal(f.checkpoint().baseUpdatedAt, rejected.updatedAt);
  await sync.persistProgress();
  assert.equal(f.writes[1].progress.positionSeconds, 1800);
  assert.equal(f.writes[1].progress.baseUpdatedAt, rejected.updatedAt);
});

test("legacy unmarked local recovery is never mistaken for a server revision", async () => {
  const f = fixture();
  const legacy = { ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060,
    updatedAt: "2026-09-30T12:02:00Z" };
  f.write(legacy);
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    assert.equal(f.checkpoint().syncStatus, undefined);
    assert.equal(f.checkpoint().baseUpdatedAt, undefined);
    f.writes.push({ progress, options });
    return { ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060,
      updatedAt: "1790769660000", accepted: true };
  };
  await f.restore();
  assert.equal(f.writes.length, 1);
  assert.equal(f.writes[0].progress.baseUpdatedAt, undefined);
  assert.equal(f.checkpoint().syncStatus, "synced");
  assert.equal(f.checkpoint().baseUpdatedAt, "1790769660000");
});

for (const laterTrack of [false, true]) {
  for (const legacy of [false, true]) {
    for (const replayFails of [false, true]) {
      test(`a ${replayFails ? "failed" : "successful"} ${legacy ? "legacy" : "pending"} library replay cannot rewind newer native recovery ${laterTrack ? "across a track boundary" : "within a track"}`, async () => {
        const f = fixture();
        f.write(legacy ? { ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060,
          updatedAt: "2026-09-30T12:01:00Z" } : f.local);
        if (laterTrack) f.book.tracks.push({ id: "next-track", durationSeconds: 7200 });
        const trackId = laterTrack ? "next-track" : "track";
        const bookPositionSeconds = laterTrack ? 9000 : 1800;
        f.options.nativeAudio = true;
        f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
          trackId, positionSeconds: 1800, bookPositionSeconds, durationSeconds: 7200,
          updatedAt: Date.parse("2026-09-30T12:05:00Z")
        });
        const sync = loadHook("useProgressSync", f.dependencies)(f.options);
        f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
        let server = f.server;
        let releaseOlder!: () => void;
        const olderReleased = new Promise<void>(resolve => { releaseOlder = resolve; });
        let olderStarted!: () => void;
        const replayStarted = new Promise<void>(resolve => { olderStarted = resolve; });
        f.dependencies["./api"].getProgress = async () => server;
        f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
          f.writes.push({ progress, options });
          if (f.writes.length === 1) {
            olderStarted();
            await olderReleased;
            if (replayFails) throw new Error("offline");
          } else {
            // Let the library store its acknowledgement before recovery answers.
            await new Promise(resolve => setImmediate(resolve));
          }
          if ((progress.baseUpdatedAt !== undefined && progress.baseUpdatedAt !== server.updatedAt)
            || (progress.baseUpdatedAt === undefined
              && reliability.progressTimestamp(progress.updatedAt) + 300_000 < reliability.progressTimestamp(server.updatedAt))) {
            return { ...server, accepted: false };
          }
          server = { ...server, ...progress, updatedAt: String(Math.max(Date.parse("2026-09-30T13:00:00Z"), Number(server.updatedAt) + 1)), accepted: true };
          return server;
        };
        await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
        await replayStarted;
        const restoring = f.restore();
        await new Promise(resolve => setImmediate(resolve));
        assert.deepEqual(f.seeks[0], { trackId, positionSeconds: 1800 }, "local recovery must not wait for the save");
        releaseOlder();
        await restoring;
        assert.deepEqual(f.seeks.at(-1), { trackId, positionSeconds: 1800 });
        assert.equal(f.checkpoint().bookPositionSeconds, bookPositionSeconds);
        assert.equal(server.bookPositionSeconds, bookPositionSeconds);
        assert.equal(f.options.libraryProgressReplaysRef.current.size, 0);
      });
    }
  }
}

test("a library refresh during native restore leaves its newer checkpoint to restore", async () => {
  const f = fixture();
  f.write(f.local);
  f.options.nativeAudio = true;
  f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
    trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
    updatedAt: Date.parse("2026-09-30T12:05:00Z")
  });
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  let releaseRead!: (progress: Progress) => void;
  const reading = new Promise<Progress>(resolve => { releaseRead = resolve; });
  let readStarted!: () => void;
  const started = new Promise<void>(resolve => { readStarted = resolve; });
  f.dependencies["./api"].getProgress = () => { readStarted(); return reading; };
  const restoring = f.restore();
  await started;
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(f.writes, []);
  releaseRead(f.server);
  await restoring;
  assert.equal(f.writes.length, 1);
  assert.equal(f.checkpoint().bookPositionSeconds, 1800);
  assert.equal(f.options.libraryProgressReplaysRef.current.size, 0);
});

for (const store of ["legacy journal", "cache"] as const) {
  test(`an older ${store} replay acknowledged before restore cannot hide native listening`, async () => {
    const f = fixture();
    const local = store === "legacy journal"
      ? { ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060, updatedAt: "2026-09-30T12:01:00Z" }
      : f.local;
    if (store === "legacy journal") f.write(local);
    else f.dependencies["./offline"].getCachedProgress = async () => local;
    f.options.nativeAudio = true;
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
      updatedAt: Date.parse("2026-09-30T12:05:00Z")
    });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(f.checkpoint().localUpdatedAt, local.localUpdatedAt ?? local.updatedAt);
    assert.equal(f.options.libraryProgressReplaysRef.current.size, 0);
    Object.assign(f.shelf(), f.checkpoint());
    await f.restore();
    assert.equal(f.seeks[0].positionSeconds, 1800);
    assert.equal(f.checkpoint().bookPositionSeconds, 1800);
  });
}

test("a rejected library replay cannot authorize native recovery over another revision", async () => {
  const f = fixture();
  f.write(f.local);
  f.options.nativeAudio = true;
  f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
    trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
    updatedAt: Date.parse("2026-09-30T12:05:00Z")
  });
  const remote = { ...f.server, positionSeconds: 1200, bookPositionSeconds: 1200,
    updatedAt: "1790769900000", accepted: false };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  let releaseReplay!: () => void;
  const pending = new Promise<void>(resolve => { releaseReplay = resolve; });
  let replayStarted!: () => void;
  const started = new Promise<void>(resolve => { replayStarted = resolve; });
  f.dependencies["./api"].getProgress = async () => remote;
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    if (f.writes.length === 1) { replayStarted(); await pending; }
    return remote;
  };
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  await started;
  const restoring = f.restore();
  await new Promise(resolve => setImmediate(resolve));
  releaseReplay();
  await restoring;
  assert.equal(f.writes[1].progress.baseUpdatedAt, f.server.updatedAt);
  assert.equal(f.seeks.at(-1)!.positionSeconds, 1200);
  assert.equal(f.checkpoint().bookPositionSeconds, 1200);
});

test("restore follows another device's later save when its own resend is refused after the replay healed the journal", async () => {
  const f = fixture();
  f.write(f.local);
  const healed = { ...f.server, positionSeconds: 1200, bookPositionSeconds: 1200,
    updatedAt: "1790769900000", accepted: false };
  // The other device saves again between the replay's answer and restore's resend.
  const later = { ...healed, positionSeconds: 1500, bookPositionSeconds: 1500, updatedAt: "1790769950000" };
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  let releaseReplay!: () => void;
  const pending = new Promise<void>(resolve => { releaseReplay = resolve; });
  let replayStarted!: () => void;
  const started = new Promise<void>(resolve => { replayStarted = resolve; });
  f.dependencies["./api"].getProgress = async () => healed;
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    if (f.writes.length > 1) return later;
    replayStarted();
    await pending;
    return healed;
  };
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  await started;
  const restoring = f.restore();
  await new Promise(resolve => setImmediate(resolve));
  releaseReplay();
  await restoring;
  assert.equal(f.writes.length, 2);
  assert.equal(f.seeks.at(-1)!.positionSeconds, 1500);
  assert.equal(f.checkpoint().bookPositionSeconds, 1500);
  assert.equal(f.checkpoint().updatedAt, later.updatedAt);
});

test("cancelling recovery during a library replay preserves a subsequent local edit", async () => {
  const f = fixture();
  f.write(f.local);
  f.options.nativeAudio = true;
  f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
    trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
    updatedAt: Date.parse("2026-09-30T12:05:00Z")
  });
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  let releaseReplay!: () => void;
  const pending = new Promise<void>(resolve => { releaseReplay = resolve; });
  let replayStarted!: () => void;
  const started = new Promise<void>(resolve => { replayStarted = resolve; });
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    f.writes.push({ progress, options });
    replayStarted();
    await pending;
    return { ...progress, updatedAt: "1790769900000", accepted: true };
  };
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  await started;
  const restoring = f.restore();
  await new Promise(resolve => setImmediate(resolve));
  f.cancelRestore();
  f.write(reliability.pendingProgress({ ...f.local, positionSeconds: 2200, bookPositionSeconds: 2200,
    updatedAt: "2026-09-30T12:06:00Z" }, f.checkpoint()));
  releaseReplay();
  await restoring;
  assert.equal(f.writes.length, 1);
  assert.equal(f.seeks.length, 1);
  assert.equal(f.checkpoint().bookPositionSeconds, 2200);
  assert.equal(f.checkpoint().baseUpdatedAt, "1790769900000");
  assert.equal(f.options.libraryProgressReplaysRef.current.size, 0);
});

for (const laterTrack of [false, true]) {
  test(`cache replay with a different synced journal preserves native recovery ${laterTrack ? "across tracks" : "within a track"}`, async () => {
    const f = fixture();
    const journal = reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z");
    f.write(journal);
    f.dependencies["./offline"].getCachedProgress = async () => f.local;
    if (laterTrack) f.book.tracks.push({ id: "next-track", durationSeconds: 7200 });
    const trackId = laterTrack ? "next-track" : "track";
    const bookPositionSeconds = laterTrack ? 9000 : 1800;
    f.options.nativeAudio = true;
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId, positionSeconds: 1800, bookPositionSeconds, durationSeconds: 7200,
      updatedAt: Date.parse("2026-09-30T12:05:00Z")
    });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    let server = f.server;
    let releaseReplay!: () => void;
    const pending = new Promise<void>(resolve => { releaseReplay = resolve; });
    let replayStarted!: () => void;
    const started = new Promise<void>(resolve => { replayStarted = resolve; });
    f.dependencies["./api"].getProgress = async () => server;
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      if (f.writes.length === 1) { replayStarted(); await pending; }
      if (progress.baseUpdatedAt !== server.updatedAt) return { ...server, accepted: false };
      server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
      return server;
    };
    await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
    await started;
    const restoring = f.restore();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(f.seeks[0], { trackId, positionSeconds: 1800 });
    releaseReplay();
    await restoring;
    assert.deepEqual(f.seeks.at(-1), { trackId, positionSeconds: 1800 });
    assert.equal(server.bookPositionSeconds, bookPositionSeconds);
    assert.equal(f.checkpoint().bookPositionSeconds, bookPositionSeconds);
  });
}

test("a replay that waits for an earlier save reads fresh progress outside the shared inventory", async () => {
  const f = fixture();
  const others = Array.from({ length: 40 }, (_, i) => ({ ...f.book, id: `other-${i}` }));
  f.dependencies["./api"].getBooks = async () => [f.book, ...others];
  let release!: () => void;
  const prior = new Promise<void>((resolve) => { release = resolve; });
  f.options.libraryProgressReplaysRef.current.set("book", prior);
  const reads = new Map<string, unknown>();
  Object.assign(f.dependencies["./offline"], {
    getCachedProgress: async (_user: string, id: string, inventory?: unknown) => {
      reads.set(id, inventory);
      return id === f.book.id ? f.local : null;
    }
  });
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(reads.size, others.length);
  const shared = reads.get(others[0].id);
  assert.ok(shared);
  assert.ok(others.every(({ id }) => reads.get(id) === shared));
  assert.equal(reads.has(f.book.id), false);
  release();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(reads.has(f.book.id), true);
  assert.equal(reads.get(f.book.id), undefined);
  assert.deepEqual(f.writes.map(({ progress }) => progress.positionSeconds), [1060]);
});

test("a failed earlier replay does not prevent the next library replay", async () => {
  const f = fixture();
  f.write(f.local);
  f.options.libraryProgressReplaysRef.current.set("book", Promise.reject(new Error("cache unavailable")));
  await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.writes.length, 1);
  assert.equal(f.writes[0].progress.positionSeconds, 1060);
  assert.equal(f.options.libraryProgressReplaysRef.current.size, 0);
});

for (const restoreFirst of [false, true]) {
  test(`a superseding library load preserves the earlier save acknowledgement with restore ${restoreFirst ? "before" : "after"} refresh`, async () => {
    const f = fixture();
    f.write(f.local);
    f.options.nativeAudio = true;
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
      updatedAt: Date.parse("2026-09-30T12:05:00Z")
    });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    let server = f.server;
    let releaseReplay!: () => void;
    const pending = new Promise<void>(resolve => { releaseReplay = resolve; });
    let replayStarted!: () => void;
    const started = new Promise<void>(resolve => { replayStarted = resolve; });
    f.dependencies["./api"].getProgress = async () => server;
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      if (f.writes.length === 1) { replayStarted(); await pending; }
      if (progress.baseUpdatedAt !== server.updatedAt) return { ...server, accepted: false };
      server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
      return server;
    };
    const library = loadHook("useLibrary", f.dependencies)(f.options);
    await library.loadBooks();
    await started;
    let restoring: Promise<void>;
    if (restoreFirst) {
      restoring = f.restore();
      await new Promise(resolve => setImmediate(resolve));
      await library.loadBooks();
    } else {
      await library.loadBooks();
      restoring = f.restore();
      await new Promise(resolve => setImmediate(resolve));
    }
    assert.equal(f.seeks[0].positionSeconds, 1800);
    releaseReplay();
    await restoring;
    assert.equal(f.seeks.at(-1)!.positionSeconds, 1800);
    assert.equal(server.bookPositionSeconds, 1800);
    assert.equal(f.writes.length, 2);
  });
}

for (const refresh of ["slow", "failed", "cancelled restore"] as const) {
  test(`an accepted replay keeps its revision through a ${refresh} refresh without a successor replay`, async () => {
    const f = fixture();
    f.write(f.local);
    f.options.nativeAudio = refresh !== "cancelled restore";
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
      updatedAt: Date.parse("2026-09-30T12:05:00Z")
    });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    let server = f.server;
    let releaseReplay!: () => void;
    const pending = new Promise<void>(resolve => { releaseReplay = resolve; });
    let replayStarted!: () => void;
    const started = new Promise<void>(resolve => { replayStarted = resolve; });
    let releaseShelf!: () => void;
    const pendingShelf = new Promise<void>(resolve => { releaseShelf = resolve; });
    let shelfStarted!: () => void;
    const fetchingShelf = new Promise<void>(resolve => { shelfStarted = resolve; });
    let loads = 0;
    f.dependencies["./api"].getBooks = async () => {
      if (++loads === 2) {
        shelfStarted();
        if (refresh === "failed") throw new Error("offline");
        if (refresh === "slow") await pendingShelf;
      }
      return [{ ...f.book, progress: { ...server, status: "inProgress" } }];
    };
    f.dependencies["./api"].getProgress = async () => server;
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      if (f.writes.length === 1) { replayStarted(); await pending; }
      if (progress.baseUpdatedAt !== server.updatedAt) return { ...server, accepted: false };
      server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
      return server;
    };
    const library = loadHook("useLibrary", f.dependencies)(f.options);
    await library.loadBooks();
    await started;
    const replay = f.options.libraryProgressReplaysRef.current.get("book");
    const restoring = refresh === "cancelled restore" ? f.restore() : null;
    const refreshed = library.loadBooks();
    await fetchingShelf;
    if (refresh !== "slow") await refreshed;
    if (restoring) f.options.playbackActionVersionRef.current += 1;
    releaseReplay();
    await replay;
    await restoring;
    assert.equal(f.checkpoint().baseUpdatedAt, server.updatedAt);
    assert.equal(f.checkpoint().syncStatus, "synced");
    assert.equal(f.options.libraryProgressReplaysRef.current.size, 0);
    releaseShelf();
    await refreshed;
    if (restoring) {
      f.write(reliability.pendingProgress({ ...f.local, positionSeconds: 1500,
        bookPositionSeconds: 1500, updatedAt: "2026-09-30T12:10:00Z" }, f.checkpoint()));
      await library.loadBooks();
      await new Promise(resolve => setImmediate(resolve));
      await f.options.libraryProgressReplaysRef.current.get("book");
    } else {
      await f.restore();
      assert.equal(f.seeks.at(-1)!.positionSeconds, 1800);
    }
    assert.equal(server.bookPositionSeconds, restoring ? 1500 : 1800);
    assert.equal(f.writes.length, 2, "the accepted older checkpoint must not be replayed again");
  });
}

for (const cacheReplay of [false, true]) {
  for (const editDuringReplay of [false, true]) {
    test(`settled library replays retain their accepted baseline from ${cacheReplay ? "cache" : "journal"} ${editDuringReplay ? "with a later local edit" : "before opening the book"}`, async () => {
      const f = fixture();
      if (cacheReplay) {
        f.write(reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z"));
        f.dependencies["./offline"].getCachedProgress = async () => f.local;
      } else f.write(f.local);
      f.options.nativeAudio = true;
      f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
        trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
        updatedAt: Date.parse("2026-09-30T12:05:00Z")
      });
      const sync = loadHook("useProgressSync", f.dependencies)(f.options);
      f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
      let server = f.server;
      let releaseReplay!: () => void;
      const pending = new Promise<void>(resolve => { releaseReplay = resolve; });
      let replayStarted!: () => void;
      const started = new Promise<void>(resolve => { replayStarted = resolve; });
      f.dependencies["./api"].getProgress = async () => server;
      f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
        f.writes.push({ progress, options });
        if (f.writes.length === 1) { replayStarted(); await pending; }
        if (progress.baseUpdatedAt !== server.updatedAt) return { ...server, accepted: false };
        server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
        return server;
      };
      const library = loadHook("useLibrary", f.dependencies)(f.options);
      await library.loadBooks();
      await started;
      if (editDuringReplay) f.write(reliability.pendingProgress({ ...f.local, positionSeconds: 1200,
        bookPositionSeconds: 1200, updatedAt: "2026-09-30T12:00:00Z" }, f.local));
      await library.loadBooks();
      const replay = f.options.libraryProgressReplaysRef.current.get("book");
      releaseReplay();
      await replay;
      if (editDuringReplay) {
        assert.equal(f.writes[1].progress.baseUpdatedAt, String(Number(f.server.updatedAt) + 1));
      } else {
        assert.equal(f.writes.length, 1, "an acknowledged checkpoint must not be sent twice");
      }
      assert.equal(f.checkpoint().syncStatus, "synced");
      assert.equal(f.checkpoint().positionSeconds, editDuringReplay ? 1200 : 1060);
      await f.restore();
      assert.equal(f.seeks.at(-1)!.positionSeconds, 1800);
      assert.equal(server.bookPositionSeconds, 1800);
    });
  }

}

for (const store of ["none", "legacy"] as const) {
  test(`native recovery with ${store} journal keeps timestamp protection for an unobserved revision`, async () => {
    const f = fixture();
    if (store === "legacy") f.write({ ...f.local, syncStatus: undefined, baseUpdatedAt: undefined,
      acknowledgedUpdatedAt: undefined, localUpdatedAt: undefined });
    const remote = { ...f.server, positionSeconds: 1200, bookPositionSeconds: 1200,
      updatedAt: String(Date.parse("2026-09-30T13:00:00Z")) };
    Object.assign(f.shelf(), remote);
    f.options.nativeAudio = true;
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
      updatedAt: Date.parse("2026-09-30T12:05:00Z")
    });
    f.dependencies["./api"].getProgress = async () => remote;
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      const rejected = progress.baseUpdatedAt !== undefined
        ? progress.baseUpdatedAt !== remote.updatedAt
        : reliability.progressTimestamp(progress.updatedAt) + 300_000 < reliability.progressTimestamp(remote.updatedAt);
      return rejected ? { ...remote, accepted: false }
        : { ...remote, ...progress, updatedAt: String(Number(remote.updatedAt) + 1), accepted: true };
    };
    await f.restore();
    assert.equal(f.writes[0].progress.baseUpdatedAt, undefined);
    assert.equal(f.seeks.at(-1)!.positionSeconds, 1200);
  });
}

test("web pause keeps its listening position after an untouched phone restores the same book", async () => {
  const web = fixture();
  const phone = fixture();
  let server = web.server;
  const save = async (_book: string, progress: Progress) => {
    if (progress.baseUpdatedAt !== server.updatedAt) return { ...server, accepted: false };
    server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
    return server;
  };
  for (const f of [web, phone]) {
    f.write(reliability.syncedProgress(server, "2026-09-30T11:55:00Z"));
    Object.assign(f.dependencies["./api"], {
      getProgress: async () => server, getFreshProgress: async () => server, saveProgress: save
    });
  }
  web.options.restoredProgressBookId.current = "book";
  web.options.playbackTouchedRef.current = true;
  web.options.audioRef.current.currentTime = 1800;
  phone.options.nativeAudio = true;
  phone.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
    trackId: "track", positionSeconds: 1000, bookPositionSeconds: 1000,
    durationSeconds: 7200, updatedAt: Date.parse("2026-09-30T12:05:00Z")
  });
  await phone.restore();
  window.localStorage = web.storage as unknown as Storage;
  Object.assign(document, { visibilityState: "visible" });
  const sync = loadHook("useProgressSync", web.dependencies)(web.options);
  await sync.persistProgress();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(server.positionSeconds, 1800);
  assert.equal(web.checkpoint().positionSeconds, 1800);
  assert.deepEqual(web.seeks, [], "pausing must not adopt the untouched phone's old position");
});

for (const serverAdvanced of [false, true]) {
  test(`opening a paused phone does not replay an unchanged native checkpoint${serverAdvanced ? " over newer web listening" : " with a fresh native timestamp"}`, async () => {
    const f = fixture();
    f.write(reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z"));
    const remote = serverAdvanced
      ? { ...f.server, positionSeconds: 1800, bookPositionSeconds: 1800, updatedAt: "1790769660000" }
      : f.server;
    Object.assign(f.shelf(), remote);
    f.options.nativeAudio = true;
    f.dependencies["./api"].getProgress = async () => remote;
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 1000, bookPositionSeconds: 1000,
      durationSeconds: 7200, updatedAt: Date.parse("2026-09-30T12:05:00Z")
    });
    await f.restore();
    assert.deepEqual(f.writes, [], "restamping a restored position is not listening");
    assert.equal(f.seeks.at(-1)!.positionSeconds, remote.positionSeconds);
  });
}

test("acknowledged native recovery is not uploaded again on the next cold start", async () => {
  const f = fixture();
  f.write(f.local);
  const recovery = { trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800,
    durationSeconds: 7200, updatedAt: Date.parse("2026-09-30T12:05:00Z") };
  f.options.nativeAudio = true;
  f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => recovery;
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  await f.restore();
  const next = fixture();
  next.write(f.checkpoint());
  Object.assign(next.shelf(), f.checkpoint());
  next.options.nativeAudio = true;
  next.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => recovery;
  next.dependencies["./api"].getProgress = async () => f.checkpoint();
  await next.restore();
  assert.equal(next.seeks[0].positionSeconds, 1800);
  assert.deepEqual(next.writes, []);
});

for (const cacheReplay of [false, true]) {
  for (const crossTrack of [false, true]) {
    for (const { rejected, unavailable } of [false, true].flatMap(rejected =>
      (cacheReplay ? [false, true] : [false]).map(unavailable => ({ rejected, unavailable })))) {
      test(`restore joins ${rejected ? "a rejected" : "an accepted"} rebased later edit from ${cacheReplay ? "cache" : "journal"} ${crossTrack ? "across tracks" : "within a track"}${unavailable ? " with unavailable recovery stores" : ""}`, async () => {
        const f = fixture();
        let cached = f.local;
        if (cacheReplay) {
          f.write(reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z"));
          f.dependencies["./offline"].getCachedProgress = async () => cached;
        } else f.write(f.local);
        if (crossTrack) f.book.tracks.push({ id: "next-track", durationSeconds: 7200 });
        const trackId = crossTrack ? "next-track" : "track";
        const bookPositionSeconds = crossTrack ? 9000 : 1800;
        f.options.nativeAudio = true;
        f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
          trackId, positionSeconds: 1800, bookPositionSeconds, durationSeconds: 7200,
          updatedAt: Date.parse("2026-09-30T12:05:00Z")
        });
        const sync = loadHook("useProgressSync", f.dependencies)(f.options);
        f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
        let server = f.server;
        const releases: Array<() => void> = [];
        const starts: Array<() => void> = [];
        const started = [0, 1].map(i => new Promise<void>(resolve => { starts[i] = resolve; }));
        const pending = [0, 1].map(i => new Promise<void>(resolve => { releases[i] = resolve; }));
        f.dependencies["./api"].getProgress = async () => server;
        f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
          const i = f.writes.length;
          f.writes.push({ progress, options });
          if (i < 2) { starts[i](); await pending[i]; }
          if (i === 1 && rejected) {
            server = { ...server, positionSeconds: 1400, bookPositionSeconds: 1400,
              updatedAt: String(Number(server.updatedAt) + 1),
              recording: { id: "ffffffffffffffffffffffffffffffff", sequence: 1 } };
            return { ...server, accepted: false };
          }
          if (progress.recording && server.recording && progress.recording.id === server.recording.id
            && progress.recording.sequence <= server.recording.sequence) return { ...server, accepted: false };
          if (progress.baseUpdatedAt !== server.updatedAt) return { ...server, accepted: false };
          server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
          return server;
        };
        const library = loadHook("useLibrary", f.dependencies)(f.options);
        await library.loadBooks();
        await started[0];
        const edited = reliability.pendingProgress({ ...f.local, positionSeconds: 1200,
          bookPositionSeconds: 1200, updatedAt: "2026-09-30T12:00:00Z" }, f.local);
        if (cacheReplay) cached = edited;
        else f.write(edited);
        if (unavailable) f.storage.setItem = () => { throw new Error("journal quota exceeded"); };
        await library.loadBooks();
        releases[0]();
        await started[1];
        assert.equal(f.writes[1].progress.baseUpdatedAt, server.updatedAt);
        if (unavailable) f.dependencies["./offline"].getCachedProgress = async () => { throw new Error("cache unavailable"); };
        const restoring = f.restore();
        await new Promise(resolve => setImmediate(resolve));
        assert.deepEqual(f.seeks[0], { trackId, positionSeconds: 1800 });
        releases[1]();
        await restoring;
        assert.deepEqual(f.seeks.at(-1), rejected
          ? { trackId: "track", positionSeconds: 1400 } : { trackId, positionSeconds: 1800 });
        assert.equal(server.bookPositionSeconds, rejected ? 1400 : bookPositionSeconds);
        if (rejected) assert.equal(f.writes[2].progress.baseUpdatedAt, String(Number(f.server.updatedAt) + 1));
      });
    }
  }
}

for (const cacheReplay of [false, true]) {
  test(`a superseding load acknowledges an unchanged legacy ${cacheReplay ? "cache" : "journal"} before checking the newer shelf`, async () => {
    const f = fixture();
    const legacy = { ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060,
      updatedAt: "2026-09-30T12:01:00Z" };
    if (cacheReplay) {
      f.dependencies["./offline"].getCachedProgress = async () => legacy;
    } else f.write(legacy);
    f.options.nativeAudio = true;
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
      updatedAt: Date.parse("2026-09-30T12:05:00Z")
    });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    let server = f.server;
    let releaseReplay!: () => void;
    const pending = new Promise<void>(resolve => { releaseReplay = resolve; });
    let replayStarted!: () => void;
    const started = new Promise<void>(resolve => { replayStarted = resolve; });
    f.dependencies["./api"].getBooks = async () => [{ ...f.book, progress: { ...server, status: "inProgress" } }];
    f.dependencies["./api"].getProgress = async () => server;
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      if (progress.baseUpdatedAt !== undefined && progress.baseUpdatedAt !== server.updatedAt) {
        return { ...server, accepted: false };
      }
      server = { ...server, ...progress, updatedAt: String(Math.max(
        Date.parse("2026-09-30T13:00:00Z"), Number(server.updatedAt) + 1)), accepted: true };
      if (f.writes.length === 1) { replayStarted(); await pending; }
      return server;
    };
    const library = loadHook("useLibrary", f.dependencies)(f.options);
    await library.loadBooks();
    await started;
    await library.loadBooks();
    const replay = f.options.libraryProgressReplaysRef.current.get("book");
    releaseReplay();
    await replay;
    assert.equal(f.writes.length, 1);
    assert.equal(f.checkpoint().syncStatus, "synced");
    assert.equal(f.checkpoint().localUpdatedAt, legacy.updatedAt);
    await f.restore();
    assert.equal(f.seeks.at(-1)!.positionSeconds, 1800);
    assert.equal(server.bookPositionSeconds, 1800);
  });
}

for (const settled of [false, true]) {
  test(`a later unmarked checkpoint follows its own accepted replay with restore ${settled ? "after" : "during"} the later save`, async () => {
    const f = fixture();
    const legacy = { ...f.server, positionSeconds: 1060, bookPositionSeconds: 1060,
      updatedAt: "2026-09-30T12:01:00Z" };
    f.write(legacy);
    f.options.nativeAudio = true;
    f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
      trackId: "track", positionSeconds: 1800, bookPositionSeconds: 1800, durationSeconds: 7200,
      updatedAt: Date.parse("2026-09-30T12:05:00Z")
    });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    let server = f.server;
    const releases: Array<() => void> = [];
    const starts: Array<() => void> = [];
    const started = [0, 1].map(i => new Promise<void>(resolve => { starts[i] = resolve; }));
    const pending = [0, 1].map(i => new Promise<void>(resolve => { releases[i] = resolve; }));
    f.dependencies["./api"].getProgress = async () => server;
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      const i = f.writes.length;
      f.writes.push({ progress, options });
      if (i < 2) { starts[i](); await pending[i]; }
      const rejected = progress.baseUpdatedAt !== undefined
        ? progress.baseUpdatedAt !== server.updatedAt
        : reliability.progressTimestamp(progress.updatedAt) + 300_000 < reliability.progressTimestamp(server.updatedAt);
      if (rejected) return { ...server, accepted: false };
      server = { ...server, ...progress, updatedAt: String(Math.max(Date.parse("2026-09-30T13:00:00Z"),
        Number(server.updatedAt) + 1)), accepted: true };
      return server;
    };
    const library = loadHook("useLibrary", f.dependencies)(f.options);
    await library.loadBooks();
    await started[0];
    f.write({ ...legacy, positionSeconds: 1200, bookPositionSeconds: 1200, updatedAt: "2026-09-30T12:02:00Z" });
    await library.loadBooks();
    releases[0]();
    await started[1];
    const replay = f.options.libraryProgressReplaysRef.current.get("book");
    let restoring: Promise<void>;
    if (settled) {
      releases[1]();
      await replay;
      restoring = f.restore();
    } else {
      restoring = f.restore();
      await new Promise(resolve => setImmediate(resolve));
      releases[1]();
    }
    await restoring;
    assert.equal(f.seeks.at(-1)!.positionSeconds, 1800);
    assert.equal(f.checkpoint().positionSeconds, 1800);
    assert.equal(server.bookPositionSeconds, 1800);
  });
}

for (const popOut of [false, true]) {
  test(`a hidden tab ${popOut ? "adopts" : "leaves"} another device's newer position ${popOut ? "while the pop-out player is on screen" : "with no pop-out"}`, async () => {
    const f = fixture();
    f.options.restoredProgressBookId.current = "book";
    f.write(reliability.syncedProgress(f.server));
    const elsewhere = { ...f.server, positionSeconds: 2400, bookPositionSeconds: 2400,
      updatedAt: String(Number(f.server.updatedAt) + 60_000) };
    Object.assign(f.dependencies["./api"], { getProgress: async () => elsewhere });
    f.options.setPendingSeek = (seek: any) => { f.seeks.push(seek); f.options.pendingSeekRef.current = seek; };
    if (popOut) f.options.playerOnScreen = () => true;
    Object.assign(globalThis, { document: { visibilityState: "hidden" } });
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    await sync.foregroundProgressActionsRef.current.adoptNewerServerProgress();
    if (popOut) assert.equal(f.options.pendingSeekRef.current?.positionSeconds, 2400);
    else assert.equal(f.seeks.length, 0);
  });
}

test("clip previews leave the durable checkpoint and progress queue untouched", async () => {
  const f = fixture();
  f.write(f.local);
  f.options.restoredProgressBookId.current = f.book.id;
  f.options.playbackTouchedRef.current = true;
  f.options.clipPreviewBookIdRef.current = f.book.id;
  f.options.audioRef.current.currentTime = 15;
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  await sync.persistProgress();
  assert.equal(f.checkpoint().bookPositionSeconds, f.local.bookPositionSeconds);
  assert.equal(f.options.queuedProgressSaves.current.size, 0);
  assert.equal(f.writes.length, 0);
  f.options.clipPreviewBookIdRef.current = null;
  f.options.audioRef.current.currentTime = f.local.positionSeconds;
  await sync.persistProgress();
  await sync.flushProgressSaveQueue();
  assert.equal(f.writes.length, 1);
  assert.equal(f.writes[0].progress.bookPositionSeconds, f.local.bookPositionSeconds);
});

test("automatic native seeks preserve preview suppression and the return seek releases only native suppression", () => {
  const f = fixture();
  const nativeSeeks: Array<{ position: number; preview: boolean }> = [];
  f.options.nativeAudio = true;
  f.options.clipPreviewBookIdRef = clips.clipPreviewFlag(f.storage, () => ({ serverKey: "server", userId: "reader" }));
  f.options.clipPreviewBookIdRef.current = "book";
  const controls = loadHook("usePlaybackControls", {
    ...f.dependencies,
    "./nativeAudio": { ...f.dependencies["./nativeAudio"],
      seekNativeAudio: async (position: number, preview: boolean) => { nativeSeeks.push({ position, preview }); } },
    "./offlinePlayback": { playbackRestoreBookAfterAction: (_previous: unknown, id: string) => id },
    "./formatting": { durationFromTracks: () => 7200 },
    "./playbackGain": {}, "./bookVolume": {}, "./carPlay": {}, "./playbackPending": {},
    "./native": {}, "./nativeAudioStartup": {}, "./playbackSpeed": {}
  })({ ...f.options, setPlaybackBookId: () => {}, persistProgress: async () => {} });
  controls.setPlaybackPosition(f.options.audioRef.current, 500);
  controls.seekBookPosition(1000, false, true, false);
  assert.deepEqual(nativeSeeks, [{ position: 500, preview: true }, { position: 1000, preview: false }]);
  assert.equal(f.options.clipPreviewBookIdRef.current, "book", "frontend saves stay blocked until the return is observed");
});

test("a cold Resume reconciles a newer listening position from another device", async () => {
  const f = fixture();
  f.options.resumeAutoplayBookIdRef.current = f.book.id;
  f.dependencies["./api"].getProgress = async () => ({
    ...f.server, updatedAt: "1790770600000", positionSeconds: 2100, bookPositionSeconds: 2100
  });
  await f.restore();
  assert.equal(f.seeks.at(-1)?.positionSeconds, 2100);
  assert.equal(f.options.resumeAutoplayPendingRef.current, true);
  assert.equal(f.writes.length, 0);
});

function simulateSaveOutages(f: ReturnType<typeof fixture>, down: { server: boolean }) {
  const saveProgress = f.dependencies["./api"].saveProgress;
  f.dependencies["./api"].saveProgress = async (...args) => {
    if (down.server) throw new TypeError("Failed to fetch");
    return saveProgress(...args);
  };
}

function carCheckpointFixture(session: { bookPositionSeconds: number; updatedAt: number;
  intentionalRegression?: boolean; baseUpdatedAt?: string },
{ unplayed = false, journaled = !unplayed }: { unplayed?: boolean; journaled?: boolean } = {}) {
  const f = fixture();
  // An unplayed book has no local copy and is listed without progress.
  if (journaled) f.write(reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z"));
  // Native keeps a session until an acknowledgement at least as new arrives,
  // stamped with the revision its library snapshot carried.
  let native: CarPlaybackSession[] = [{ bookId: "book", trackId: "track", positionSeconds: session.bookPositionSeconds,
    durationSeconds: 7200, finished: false, intentionalRegression: false,
    baseUpdatedAt: f.server.updatedAt, ...session }];
  const acknowledged: number[] = [];
  // localStorageWrites fails writes only, as a full disk does, leaving the
  // older checkpoint readable.
  const down = { localStorage: false, localStorageWrites: false, indexedDB: false, indexedDBStalled: false, server: false };
  const { getItem, setItem } = f.storage;
  f.storage.setItem = (key: string, value: string) => {
    if (down.localStorage || down.localStorageWrites) throw new Error("QuotaExceededError");
    setItem(key, value);
  };
  f.storage.getItem = (key: string) => {
    if (down.localStorage) throw new Error("SecurityError");
    return getItem(key);
  };
  const indexedDB = new Map<string, Progress>();
  f.dependencies["./offline"].cacheProgress = async (_user: string, progress: Progress) => {
    if (down.indexedDB) throw new Error("IndexedDB unavailable");
    indexedDB.set(progress.bookId, progress);
  };
  f.dependencies["./offline"].getCachedProgress = async (_user: string, bookId: string) => {
    if (down.indexedDB) throw new Error("IndexedDB unavailable");
    if (down.indexedDBStalled) await new Promise(() => {});
    return indexedDB.get(bookId) ?? null;
  };
  simulateSaveOutages(f, down);
  const carPlay = { supportsCarPlay: () => true, setCarPlaybackOwner: () => {},
    getCarPlayState: async () => ({ carOwnedBookId: null, sessions: native.map(entry => ({ ...entry })) }),
    stopCarPlayback: async () => ({ carOwnedBookId: null, sessions: native.map(entry => ({ ...entry })) }),
    acknowledgeCarSessions: async (sessions: Array<{ bookId: string; updatedAt: number }>) => {
      for (const { bookId, updatedAt } of sessions) {
        acknowledged.push(updatedAt);
        native = native.filter(entry => entry.bookId !== bookId || entry.updatedAt > updatedAt);
      }
    } };
  // Opening the web player starts from the server's copy, with fresh hook state.
  function open() {
    f.book.progress = unplayed ? undefined : { ...f.server, status: "inProgress" };
    f.options.queuedProgressSaves.current = new Map();
    const booksRef = { current: [f.book] };
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    const car = loadHook("useCarPlay", {
      ...f.dependencies,
      react: { ...f.dependencies.react, useMemo: (fn: () => unknown) => fn(), useState: (value: unknown) => [value, () => {}] },
      "./carLibrary.ts": carLibrary, "./bookCover": { thumbCoverPath: (path: string) => path }, "./bookVolume": { BOOK_GAIN_DEFAULT: 1 }, "./carPlay": carPlay
    })({ ...f.options, booksRef, previousCheckpoint: sync.previousCheckpoint, writeCheckpoint: sync.writeCheckpoint, downloadedBookIds: new Set(), bookGains: {},
      flushProgressSaveQueue: sync.flushProgressSaveQueue,
      updateBookProgress: (_id: string, progress: Progress) => {
        const serverUpdatedAt = reliability.summarizeBookProgress(carListedBook(f.book), progress)!.serverUpdatedAt;
        f.book.progress = { ...progress, serverUpdatedAt, status: "inProgress" };
      } });
    return { car, sync };
  }
  return { f, down, acknowledged, open, indexedDB, native: () => native };
}

const carSession = { bookPositionSeconds: 1800, updatedAt: Date.parse("2026-09-30T12:05:00Z") };

for (const restored of ["localStorage", "indexedDB", "server"] as const) {
  test(`CarPlay keeps an unsaved checkpoint native across syncs and a reopen, then releases it once ${restored} works`, async () => {
    const c = carCheckpointFixture(carSession);
    Object.assign(c.down, { localStorage: true, indexedDB: true, server: true });
    const first = c.open();
    await first.car.adoptCarPlaybackState();
    assert.equal(c.f.shelf().bookPositionSeconds, 1800, "the shelf shows the car position");
    // The next sync sees the shelf at the car position but nothing durable yet.
    await first.car.adoptCarPlaybackState();
    assert.deepEqual(c.acknowledged, []);
    assert.equal(c.native().length, 1);

    const reopened = c.open();
    await reopened.car.adoptCarPlaybackState();
    assert.deepEqual(c.acknowledged, [], "the in-memory queue did not survive the close");
    c.down[restored] = false;
    await reopened.car.adoptCarPlaybackState();
    assert.deepEqual(c.acknowledged, [carSession.updatedAt]);
    assert.equal(c.native().length, 0);
    if (restored === "localStorage") assert.equal(c.f.checkpoint().bookPositionSeconds, 1800);
    if (restored === "server") assert.equal(c.f.writes.at(-1)!.progress.bookPositionSeconds, 1800);
  });
}

test("CarPlay waits for a pending IndexedDB write before acknowledging", async () => {
  const c = carCheckpointFixture(carSession);
  Object.assign(c.down, { localStorage: true, server: true });
  let commit!: () => void;
  const committed = new Promise<void>(resolve => { commit = resolve; });
  c.f.dependencies["./offline"].cacheProgress = () => committed;
  const { car } = c.open();
  const adopting = car.adoptCarPlaybackState();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(c.acknowledged, []);
  commit();
  await adopting;
  assert.deepEqual(c.acknowledged, [carSession.updatedAt]);
});

test("CarPlay still acknowledges an unchanged position with every store down", async () => {
  const c = carCheckpointFixture({ bookPositionSeconds: 1000.4, updatedAt: carSession.updatedAt });
  Object.assign(c.down, { localStorage: true, indexedDB: true, server: true });
  const { car } = c.open();
  await car.adoptCarPlaybackState();
  assert.deepEqual(c.acknowledged, [carSession.updatedAt]);
  assert.equal(c.f.writes.length, 0);
});

test("CarPlay counts a server answer to the web save that replaced its queued checkpoint", async () => {
  const c = carCheckpointFixture(carSession);
  Object.assign(c.down, { localStorage: true, indexedDB: true });
  c.f.options.restoredProgressBookId.current = "book";
  c.f.options.playbackTouchedRef.current = true;
  c.f.options.audioRef.current.currentTime = 1900;
  let release!: () => void;
  const blocked = new Promise<void>(resolve => { release = resolve; });
  const saveProgress = c.f.dependencies["./api"].saveProgress;
  c.f.dependencies["./api"].saveProgress = async (bookId: string, progress: Progress, options?: ProgressWriteOptions) => {
    if (bookId === "blocker") { await blocked; return { ...c.f.server, bookId, accepted: true }; }
    return saveProgress(bookId, progress, options);
  };
  const { car, sync } = c.open();
  c.f.options.queuedProgressSaves.current.set("blocker", { bookId: "blocker",
    progress: { ...c.f.server, bookId: "blocker" }, intentionalSeekGeneration: 0, intentionalRegression: false });
  const draining = sync.flushProgressSaveQueue();
  const adopting = car.adoptCarPlaybackState();
  await new Promise(resolve => setImmediate(resolve));
  const persisting = sync.persistProgress();
  assert.equal(c.f.options.queuedProgressSaves.current.get("book").progress.bookPositionSeconds, 1900);
  release();
  await Promise.all([draining, adopting, persisting]);
  assert.equal(c.f.writes.at(-1)!.progress.bookPositionSeconds, 1900);
  assert.deepEqual(c.acknowledged, [carSession.updatedAt]);
});

test("CarPlay download removal leaves an unsaved checkpoint native", async () => {
  const c = carCheckpointFixture(carSession);
  Object.assign(c.down, { localStorage: true, indexedDB: true, server: true });
  const { car } = c.open();
  await car.stopCarPlaybackForRemoval("book");
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(c.acknowledged, []);
  assert.equal(c.native().length, 1);
});

for (const released of ["localStorage", "server"] as const) {
  test(`CarPlay does not wait for a stalled IndexedDB write once ${released} holds the checkpoint`, async () => {
    const c = carCheckpointFixture(carSession);
    if (released === "server") c.down.localStorage = true;
    c.f.dependencies["./offline"].cacheProgress = () => new Promise<void>(() => {});
    const { car } = c.open();
    void car.adoptCarPlaybackState();
    await new Promise(resolve => setImmediate(resolve));
    assert.deepEqual(c.acknowledged, [carSession.updatedAt]);
  });
}

test("overlapping CarPlay syncs send a healthy checkpoint once", async () => {
  const c = carCheckpointFixture(carSession);
  let reply!: () => void;
  const replied = new Promise<void>(resolve => { reply = resolve; });
  const saveProgress = c.f.dependencies["./api"].saveProgress;
  c.f.dependencies["./api"].saveProgress = async (...args: Parameters<typeof saveProgress>) => {
    await replied;
    return saveProgress(...args);
  };
  const { car } = c.open();
  const first = car.adoptCarPlaybackState();
  await new Promise(resolve => setImmediate(resolve));
  const second = car.adoptCarPlaybackState();
  reply();
  await Promise.all([first, second]);
  assert.equal(c.f.writes.length, 1);
  assert.equal(c.native().length, 0);
});

test("a server rejection with both local stores down keeps a CarPlay checkpoint even when the server clock runs ahead", async () => {
  const c = carCheckpointFixture(carSession);
  Object.assign(c.down, { localStorage: true, indexedDB: true });
  // An hour of server clock skew makes the kept copy look later than the car.
  const kept = { ...c.f.server, positionSeconds: 2500, bookPositionSeconds: 2500,
    updatedAt: String(carSession.updatedAt + 3_600_000) };
  c.f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    c.f.writes.push({ progress, options });
    return { ...kept, accepted: false };
  };
  const { car } = c.open();
  await car.adoptCarPlaybackState();
  assert.deepEqual(c.acknowledged, []);
  c.f.book.progress = { ...kept, status: "inProgress", serverUpdatedAt: kept.updatedAt };
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.length, 1, "a rejected session must not be resent on the server's new revision");
  assert.deepEqual(c.acknowledged, []);
  assert.equal(c.native().length, 1);
});

test("a retained CarPlay checkpoint does not replace later phone playback saved on this device", async () => {
  const c = carCheckpointFixture(carSession);
  Object.assign(c.down, { localStorage: true, indexedDB: true, server: true });
  const { car, sync } = c.open();
  await car.adoptCarPlaybackState();
  assert.equal(c.native().length, 1);
  // The phone plays on once storage recovers; the server is still offline.
  c.down.localStorage = false;
  c.f.options.restoredProgressBookId.current = "book";
  c.f.options.playbackTouchedRef.current = true;
  c.f.options.audioRef.current.currentTime = 2400;
  await sync.persistProgress();
  assert.equal(c.f.checkpoint().bookPositionSeconds, 2400);
  await car.adoptCarPlaybackState();
  assert.equal(c.f.checkpoint().bookPositionSeconds, 2400);
  assert.deepEqual(c.acknowledged, [carSession.updatedAt]);
});

test("a reopened player does not replay a retained CarPlay checkpoint over later phone progress in IndexedDB", async () => {
  const c = carCheckpointFixture(carSession);
  Object.assign(c.down, { localStorage: true, indexedDB: true, server: true });
  await c.open().car.adoptCarPlaybackState();
  c.indexedDB.set("book", reliability.pendingProgress({ ...c.f.server, positionSeconds: 2400, bookPositionSeconds: 2400,
    updatedAt: new Date(carSession.updatedAt + 60_000).toISOString() }, null, c.f.server.updatedAt));
  c.down.indexedDB = false;
  const { car } = c.open();
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.length, 0, "the older car position must not be sent");
  assert.notEqual(c.f.shelf().bookPositionSeconds, 1800, "the shelf keeps the later copy");
  assert.deepEqual(c.acknowledged, [carSession.updatedAt]);
});

test("a server revision that only looks later through clock skew does not discard a CarPlay checkpoint", async () => {
  const c = carCheckpointFixture(carSession);
  Object.assign(c.down, { localStorage: true, indexedDB: true, server: true });
  await c.open().car.adoptCarPlaybackState();
  c.f.server = { ...c.f.server, positionSeconds: 900, bookPositionSeconds: 900,
    updatedAt: String(carSession.updatedAt + 3_600_000) };
  const { car } = c.open();
  await car.adoptCarPlaybackState();
  assert.deepEqual(c.acknowledged, [], "nothing durable holds the car position yet");
  assert.equal(c.native().length, 1);
  assert.equal(c.f.shelf().bookPositionSeconds, 1800);
  c.down.server = false;
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.at(-1)!.progress.bookPositionSeconds, 1800);
  assert.deepEqual(c.acknowledged, [carSession.updatedAt], "released only by the accepted save");
});

for (const [seek, storage] of [[false, "unavailable"], [true, "unavailable"], [false, "read-only"], [true, "read-only"]] as const) {
  test(`a reopened player replays a rejected ${seek ? "CarPlay seek" : "CarPlay checkpoint"} on its original base with ${storage} localStorage, not a later summary`, async () => {
    const c = carCheckpointFixture({ ...carSession, intentionalRegression: seek });
    Object.assign(c.down, { indexedDB: true, [storage === "read-only" ? "localStorageWrites" : "localStorage"]: true });
    // Another device saved after the car's library snapshot was taken.
    const original = c.f.server.updatedAt;
    let server: Progress = { ...c.f.server, positionSeconds: 2500, bookPositionSeconds: 2500, updatedAt: "1790769700000" };
    c.f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      c.f.writes.push({ progress, options });
      if (progress.baseUpdatedAt !== server.updatedAt) return { ...server, accepted: false };
      server = { ...server, ...progress, updatedAt: String(Number(server.updatedAt) + 1), accepted: true };
      return server;
    };
    await c.open().car.adoptCarPlaybackState();
    assert.deepEqual(c.acknowledged, []);
    c.f.server = server;
    await c.open().car.adoptCarPlaybackState();
    assert.equal(c.f.writes.length, 2);
    assert.equal(c.f.writes[1].progress.baseUpdatedAt, original);
    assert.equal(server.bookPositionSeconds, 2500, "the copy the server kept survives the replay");
    assert.deepEqual(c.acknowledged, []);
    assert.equal(c.native().length, 1);
  });
}

const PROGRESS_STATUSES = ["notStarted", "inProgress", "finished"] as const;

// The book as the car library lists it. Its revision comes from the source
// and the progress summary, which are passed on as the fixture holds them.
function carListedBook(book: ReturnType<typeof fixture>["book"]): Book {
  const [base] = library(1);
  const { progress } = book;
  return { ...base, id: book.id, source: book.source === "device" ? "device" : "server",
    durationSeconds: book.durationSeconds, chapters: [],
    tracks: book.tracks.map((track, index) => ({ ...base.tracks[0], index, ...track })),
    progress: progress ? { remainingSeconds: null, percentComplete: null, ...progress,
      status: PROGRESS_STATUSES.find(status => status === progress.status) ?? "inProgress" } : null };
}

// Native stamps each session with the serverRevision its library snapshot
// carried for the book (CarPlayCoordinator.recordSession).
async function stampFromSnapshot(c: ReturnType<typeof carCheckpointFixture>) {
  const snapshot = await carLibrary.buildCarLibrarySnapshot({ scopePrefix: "server:reader", playbackRate: 1,
    downloadedBookIds: new Set(), bookGains: {}, coverUrl: async () => null,
    resolveTrackUrl: async () => "https://server/track", books: [carListedBook(c.f.book)] });
  for (const entry of c.native()) entry.baseUpdatedAt = snapshot.books[0].serverRevision;
}

// A server that has no copy until one is saved, and keeps any other copy.
function unplayedServer(c: ReturnType<typeof carCheckpointFixture>, stored: Progress | null = null) {
  c.f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    c.f.writes.push({ progress, options });
    if (stored && progress.baseUpdatedAt !== stored.updatedAt) return { ...stored, accepted: false };
    stored = { ...progress, updatedAt: "1790769700000", accepted: true };
    return stored;
  };
  return () => stored;
}

test("a first CarPlay listen on a book the server has no progress for is saved to the server", async () => {
  const c = carCheckpointFixture(carSession, { unplayed: true });
  const stored = unplayedServer(c);
  const { car } = c.open();
  await stampFromSnapshot(c);
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.length, 1, "saved now, not only on this phone");
  assert.equal(c.f.writes[0].progress.baseUpdatedAt, "");
  assert.equal(stored()?.bookPositionSeconds, 1800);
  assert.deepEqual(c.acknowledged, [carSession.updatedAt]);
  assert.equal(c.native().length, 0);
});

test("a first CarPlay listen from a stale shelf does not replace progress another device saved", async () => {
  const c = carCheckpointFixture(carSession, { unplayed: true });
  // The cached shelf predates another device's first save.
  const stored = unplayedServer(c, { ...c.f.server, bookPositionSeconds: 2500, positionSeconds: 2500 });
  Object.assign(c.down, { localStorage: true, indexedDB: true });
  const { car } = c.open();
  await stampFromSnapshot(c);
  await car.adoptCarPlaybackState();
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.length, 1, "a refused checkpoint is not resent");
  assert.equal(c.f.writes[0].progress.baseUpdatedAt, "");
  assert.equal(stored()?.bookPositionSeconds, 2500);
  assert.deepEqual(c.acknowledged, [], "nothing durable holds the car position");
  assert.equal(c.native().length, 1);
});

test("an empty snapshot base does not replace the revision a readable local copy holds", async () => {
  const c = carCheckpointFixture(carSession, { unplayed: true });
  // The shelf lists no progress, but this phone saved a copy the server still holds.
  c.f.write(reliability.syncedProgress(c.f.server, "2026-09-30T11:55:00Z"));
  const stored = unplayedServer(c, c.f.server);
  const { car } = c.open();
  await stampFromSnapshot(c);
  assert.equal(c.native()[0].baseUpdatedAt, "");
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.length, 1);
  assert.equal(c.f.writes[0].progress.baseUpdatedAt, c.f.server.updatedAt);
  assert.equal(stored()?.bookPositionSeconds, 1800);
});

test("a legacy local copy without a base keeps the empty snapshot base", async () => {
  const c = carCheckpointFixture(carSession, { unplayed: true });
  // An older app cached progress with no sync state or revision.
  c.indexedDB.set("book", { ...c.f.server, positionSeconds: 1200, bookPositionSeconds: 1200,
    updatedAt: "2026-09-30T11:50:00.000Z" });
  // Another device has saved since; a write without a base falls back to
  // timestamp ordering, which the newer car checkpoint would win.
  let stored: Progress = { ...c.f.server, positionSeconds: 2500, bookPositionSeconds: 2500 };
  c.f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
    c.f.writes.push({ progress, options });
    if (progress.baseUpdatedAt !== undefined && progress.baseUpdatedAt !== stored.updatedAt) {
      return { ...stored, accepted: false };
    }
    stored = { ...progress, updatedAt: "1790769700000", accepted: true };
    return stored;
  };
  const { car } = c.open();
  await stampFromSnapshot(c);
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.length, 1);
  assert.equal(c.f.writes[0].progress.baseUpdatedAt, "");
  assert.equal(stored.bookPositionSeconds, 2500, "the unseen server copy survives");
});

test("a CarPlay checkpoint with no local copy and no recorded base stays on the phone", async () => {
  const c = carCheckpointFixture({ ...carSession, baseUpdatedAt: undefined });
  Object.assign(c.down, { localStorage: true, indexedDB: true });
  const { car } = c.open();
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.length, 0, "no causal base, so no remote replay");
  assert.equal(c.f.shelf().bookPositionSeconds, 1800);
  assert.deepEqual(c.acknowledged, []);
  assert.equal(c.native().length, 1);
});

test("a later CarPlay rewind is not undone by an older phone save the journal refused", async () => {
  const rewoundAt = Date.now() + 60_000;
  const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: rewoundAt, intentionalRegression: true });
  Object.assign(c.down, { localStorageWrites: true, server: true });
  const { car, sync } = c.open();
  c.f.options.restoredProgressBookId.current = "book";
  c.f.options.playbackTouchedRef.current = true;
  c.f.options.audioRef.current.currentTime = 1100;
  await sync.persistProgress();
  assert.equal(c.indexedDB.get("book")!.bookPositionSeconds, 1100);
  c.down.server = false;
  await car.adoptCarPlaybackState();
  assert.equal(c.f.writes.at(-1)!.progress.bookPositionSeconds, 800);
  assert.deepEqual(c.acknowledged, [rewoundAt]);
  // The next shelf refresh replays whatever IndexedDB holds.
  c.f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  await loadHook("useLibrary", c.f.dependencies)(c.f.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(c.f.writes.at(-1)!.progress.bookPositionSeconds, 800, "the server keeps the rewind");
});

test("a refused journal write does not hide the seek another tab journaled just before it", async () => {
  const f = fixture();
  f.write(reliability.syncedProgress(f.server, "2026-09-30T11:55:00Z"));
  const otherTab = reliability.pendingProgress({ ...f.server, positionSeconds: 800, bookPositionSeconds: 800,
    updatedAt: new Date(Date.now() + 60_000).toISOString() }, f.checkpoint(), undefined, true);
  const { setItem } = f.storage;
  let refuse = true;
  f.storage.setItem = (key: string, value: string) => {
    if (!refuse || !key.startsWith("operalibre.progressCheckpoint")) return setItem(key, value);
    refuse = false;
    setItem(key, JSON.stringify(otherTab));
    throw new Error("QuotaExceededError");
  };
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.audioRef.current.currentTime = 1100;
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  await sync.persistProgress();
  assert.equal(f.writes.length, 1);
  assert.equal(f.checkpoint().bookPositionSeconds, 800, "the acknowledgement must not replace the other tab's seek");
});

for (const reply of ["a refusal before the first checkpoint", "a later refusal", "the healed revision", "nothing"] as const) {
  test(`automatic resume survives ${reply} answering the resend`, async () => {
    const f = fixture();
    f.write(f.local);
    f.options.resumeAutoplayBookIdRef.current = f.book.id;
    const healed = { ...f.server, accepted: false, updatedAt: "1790769900000" };
    const later = { ...healed, positionSeconds: 0, bookPositionSeconds: 0, updatedAt: "1790769950000" };
    const controls = controlsFor(f);
    const cacheWrites: Progress[] = [];
    f.dependencies["./offline"].cacheProgress = async (_user: string, value: Progress) => { cacheWrites.push(value); };
    const sync = loadHook("useProgressSync", f.dependencies)(f.options);
    f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    f.options.previousCheckpoint = sync.previousCheckpoint;
    const shelfRequest = Promise.withResolvers<void>();
    const shelfReply = Promise.withResolvers<Progress>();
    const restoreRequest = Promise.withResolvers<void>();
    const restoreReply = Promise.withResolvers<Progress>();
    f.dependencies["./api"].getProgress = async () => healed;
    f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress, options: unknown) => {
      f.writes.push({ progress, options });
      if (f.writes.length === 1) {
        shelfRequest.resolve();
        return shelfReply.promise;
      }
      restoreRequest.resolve();
      return restoreReply.promise;
    };
    await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
    await shelfRequest.promise;
    const restoring = f.restore();
    await new Promise(resolve => setImmediate(resolve));
    shelfReply.resolve(healed);
    await restoreRequest.promise;
    assert.equal(f.checkpoint().syncStatus, "synced");
    assert.equal(f.options.resumeAutoplayPendingRef.current, true);
    assert.equal(f.seeks.at(-1)?.positionSeconds, 1060);
    // Media consumes the pending seek and autoplays without cancelling restore.
    f.options.pendingSeekRef.current = null;
    controls.markPlaybackTouched(false, undefined, false);
    f.options.audioRef.current.currentTime = 1070;
    if (reply === "a refusal before the first checkpoint") {
      const cacheCount = cacheWrites.length;
      restoreReply.resolve(later);
      await restoring;
      assert.equal(f.seeks.at(-1)?.positionSeconds, 1060);
      assert.equal(f.checkpoint().updatedAt, healed.updatedAt);
      assert.equal(cacheWrites.length, cacheCount);
      return;
    }
    f.storage.setItem = () => { throw new Error("QuotaExceededError"); };
    await sync.persistProgress({ keepalive: true });
    assert.equal(f.checkpoint().updatedAt, healed.updatedAt);
    assert.equal(cacheWrites.at(-1)?.bookPositionSeconds, 1070);
    assert.equal(cacheWrites.at(-1)?.syncStatus, "pending");
    if (reply === "nothing") restoreReply.reject(new TypeError("Failed to fetch"));
    else restoreReply.resolve(reply === "a later refusal" ? later : healed);
    await restoring;
    assert.deepEqual({ seek: f.seeks.at(-1)?.positionSeconds, cached: cacheWrites.at(-1)?.bookPositionSeconds,
      status: cacheWrites.at(-1)?.syncStatus }, { seek: 1060, cached: 1070, status: "pending" });
  });
}

// A server that keeps its copy on a stale base or an unflagged rewind.
function revisionServer(f: ReturnType<typeof fixture>, down?: { server: boolean }) {
  let stored = f.server;
  f.dependencies["./api"].getProgress = async () => {
    if (down?.server) throw new TypeError("Failed to fetch");
    return stored;
  };
  f.dependencies["./api"].saveProgress = async (_id: string, progress: Progress, options: any) => {
    f.writes.push({ progress, options });
    const sameRecording = !!stored.recording && stored.recording.id === progress.recording?.id;
    if ((sameRecording && progress.recording!.sequence <= stored.recording!.sequence)
      || (progress.baseUpdatedAt !== undefined && progress.baseUpdatedAt !== stored.updatedAt && !sameRecording)
      || (stored.bookPositionSeconds - progress.bookPositionSeconds > 2 && !options?.intentionalSeek && !options?.intentionalRegression)) {
      return { ...stored, accepted: false };
    }
    const deliberate = !!progress.recording?.editId && !!(options?.intentionalSeek || options?.intentionalRegression);
    // What api.ts sends. An older server's marks have no name.
    const flags = seekIntent.progressSeekFlags(progress.bookPositionSeconds, options);
    const restarts = progress.bookPositionSeconds < 60 && flags.intentionalSeek
      && flags.seenFinishedMark === reliability.finishedMark(stored);
    stored = { ...stored, ...(restarts ? { finishedOverride: null, finishedMarkedAt: undefined } : {}), trackId: progress.trackId, positionSeconds: progress.positionSeconds,
      bookPositionSeconds: progress.bookPositionSeconds, recording: progress.recording && { ...progress.recording, deliberate },
      updatedAt: String(Number(stored.updatedAt) + 1) };
    return { ...stored, accepted: true };
  };
  if (down) simulateSaveOutages(f, down);
  return { get: () => stored, set: (progress: Progress) => { stored = progress; } };
}

test("a CarPlay rewind in the same millisecond as a refused phone save survives the shelf refresh", async t => {
  const now = Date.parse("2026-09-30T12:00:00Z");
  t.mock.timers.enable({ apis: ["Date"], now });
  const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: now, intentionalRegression: true });
  const server = revisionServer(c.f, c.down);
  Object.assign(c.down, { localStorageWrites: true, server: true });
  const { car, sync } = c.open();
  c.f.options.restoredProgressBookId.current = "book";
  c.f.options.playbackTouchedRef.current = true;
  c.f.options.audioRef.current.currentTime = 1100;
  await sync.persistProgress();
  assert.equal(Date.parse(c.indexedDB.get("book")!.localUpdatedAt!), now);
  c.down.server = false;
  await car.adoptCarPlaybackState();
  assert.equal(server.get().bookPositionSeconds, 800);
  assert.deepEqual(c.acknowledged, [now]);
  c.f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  await loadHook("useLibrary", c.f.dependencies)(c.f.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(server.get().bookPositionSeconds, 800);
});

test("a paused player follows another device past an unanswered save no store would take", async () => {
  const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: Date.now() + 1000 });
  const server = revisionServer(c.f, c.down);
  Object.assign(c.down, { localStorageWrites: true, indexedDB: true, server: true });
  c.f.options.playerOnScreen = () => true;
  const { sync } = c.open();
  c.f.options.restoredProgressBookId.current = "book";
  c.f.options.playbackTouchedRef.current = true;
  c.f.options.audioRef.current.currentTime = 1100;
  await sync.persistProgress();
  c.down.server = false;
  server.set({ ...c.f.server, updatedAt: String(Number(c.f.server.updatedAt) + 1),
    positionSeconds: 800, bookPositionSeconds: 800 });
  await sync.foregroundProgressActionsRef.current.adoptNewerServerProgress();
  assert.equal(c.f.seeks.at(-1)?.positionSeconds, 800);
});

test("the reply to a refused checkpoint gives the next save its base once the journal works", async () => {
  const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: Date.now() + 1000 });
  const server = revisionServer(c.f);
  const { sync } = c.open();
  Object.assign(c.down, { localStorageWrites: true, indexedDB: true });
  c.f.options.restoredProgressBookId.current = "book";
  c.f.options.playbackTouchedRef.current = true;
  c.f.options.audioRef.current.currentTime = 1100;
  await sync.persistProgress();
  const first = server.get();
  c.down.localStorageWrites = false;
  c.f.options.audioRef.current.currentTime = 1200;
  await sync.persistProgress();
  assert.equal(c.f.writes.at(-1)?.progress.baseUpdatedAt, first.updatedAt);
  assert.equal(c.f.checkpoint().bookPositionSeconds, 1200);
});

test("reopening in the session of a refused checkpoint follows another device and saves from there", async () => {
  const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: Date.now() + 1000 });
  const server = revisionServer(c.f);
  const { useEffect } = c.f.dependencies.react;
  c.f.dependencies.react.useEffect = () => 0;
  const { sync } = c.open();
  Object.assign(c.down, { localStorageWrites: true, indexedDB: true });
  c.f.options.restoredProgressBookId.current = "book";
  c.f.options.playbackTouchedRef.current = true;
  c.f.options.audioRef.current.currentTime = 1100;
  await sync.persistProgress();
  const first = server.get();
  server.set({ ...first, updatedAt: String(Number(first.updatedAt) + 1),
    recording: { id: "f".repeat(32), sequence: 1 }, positionSeconds: 800, bookPositionSeconds: 800 });
  c.f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  c.f.dependencies.react.useEffect = useEffect;
  await c.f.restore();
  assert.equal(c.f.seeks.at(-1)?.positionSeconds, 800);
  c.f.options.playbackTouchedRef.current = true;
  c.f.options.audioRef.current.currentTime = 810;
  await sync.persistProgress();
  assert.equal(server.get().bookPositionSeconds, 810);
});

test("a lost restore resend preserves native listening after a receipt held only in memory", async () => {
  const c = carCheckpointFixture(carSession);
  const { f } = c;
  Object.assign(c.down, { localStorageWrites: true, indexedDB: true });
  const server = revisionServer(f);
  const sync = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.previousCheckpoint = sync.previousCheckpoint;
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  f.options.restoredProgressBookId.current = f.book.id;
  f.options.playbackTouchedRef.current = true;
  f.options.audioRef.current.currentTime = 1060;
  await sync.persistProgress();
  assert.equal(server.get().bookPositionSeconds, 1060);
  assert.equal(sync.previousCheckpoint(f.book.id)?.syncStatus, "synced");
  assert.equal(f.checkpoint().bookPositionSeconds, 1000);
  f.options.nativeAudio = true;
  f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
    trackId: "track", positionSeconds: 1300, bookPositionSeconds: 1300, updatedAt: Date.now() + 1000
  });
  f.dependencies["./api"].saveProgress = async (_book: string, progress: Progress) => {
    assert.equal(progress.bookPositionSeconds, 1300);
    f.writes.push({ progress, options: undefined });
    throw new TypeError("Failed to fetch");
  };
  await f.restore();
  assert.equal(f.writes.length, 2);
  assert.equal(f.seeks[0].positionSeconds, 1300);
  assert.equal(f.seeks.at(-1)?.positionSeconds, 1300);
});

test("an accepted CarPlay rewind advances the next phone save after the journal recovers", async () => {
  const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: Date.now() + 60_000,
    intentionalRegression: true }, { journaled: false });
  const { f } = c;
  const server = revisionServer(f);
  const save = f.dependencies["./api"].saveProgress;
  f.dependencies["./api"].saveProgress = async (...args) => {
    const receipt = await save(...args);
    if (receipt.bookPositionSeconds === 800) c.down.localStorageWrites = false;
    return receipt;
  };
  const { car, sync } = c.open();
  c.down.localStorageWrites = true;
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.audioRef.current.currentTime = 1100;
  await sync.persistProgress();
  assert.equal(server.get().bookPositionSeconds, 1100);
  await car.adoptCarPlaybackState();
  assert.equal(server.get().bookPositionSeconds, 800);
  f.options.audioRef.current.currentTime = 810;
  await sync.persistProgress();
  assert.equal(server.get().bookPositionSeconds, 810);
  assert.equal(f.checkpoint().syncStatus, "synced");
});

test("a seek journaled by another tab during receipt reconciliation survives", async () => {
  const f = fixture();
  const save = f.dependencies["./api"].saveProgress;
  f.dependencies["./api"].saveProgress = async (...args) => {
    const receipt = await save(...args);
    const { getItem, setItem } = f.storage;
    f.storage.getItem = key => {
      const before = getItem(key);
      if (before && key.startsWith("operalibre.progressCheckpoint")) {
        f.storage.getItem = getItem;
        const seek = reliability.pendingProgress({ ...f.server, positionSeconds: 800, bookPositionSeconds: 800 },
          JSON.parse(before), undefined, true);
        setItem(key, JSON.stringify(seek));
      }
      return before;
    };
    return receipt;
  };
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.audioRef.current.currentTime = 1100;
  await loadHook("useProgressSync", f.dependencies)(f.options).persistProgress();
  assert.equal(f.checkpoint().bookPositionSeconds, 800);
  assert.equal(f.checkpoint().syncStatus, "pending");
});

test("a playing tab that catches up after a refused save continues its own recording", async () => {
  const f = fixture();
  const seed = reliability.syncedProgress({ ...f.local, accepted: true, updatedAt: f.server.updatedAt },
    f.local.localUpdatedAt, f.local);
  const siblingWriter = await import(new URL("../src/reliability.ts?faster-window", import.meta.url).href);
  const sibling = siblingWriter.pendingProgress({ ...f.server, positionSeconds: 1200, bookPositionSeconds: 1200 }, seed);
  const winner = { ...sibling, updatedAt: String(Number(seed.updatedAt) + 1000), accepted: false };
  f.write(seed);
  f.options.playbackBaselineRef.current = seed;
  f.options.playbackTouchedRef.current = true;
  f.options.restoredProgressBookId.current = "book";
  f.options.audioRef.current.paused = false;
  f.dependencies["./api"].saveProgress = async (_book, progress, options) => {
    f.writes.push({ progress, options });
    return winner;
  };
  const player = loadHook("useProgressSync", f.dependencies)(f.options);
  f.options.audioRef.current.currentTime = 1100;
  await player.persistProgress();
  assert.equal(f.checkpoint().bookPositionSeconds, 1200);
  f.options.audioRef.current.currentTime = 1250;
  await player.persistProgress();
  const [slower, caughtUp] = f.writes.map(write => write.progress);
  assert.equal(caughtUp.bookPositionSeconds, 1250);
  assert.equal(caughtUp.recording?.id, seed.recording?.id);
  assert.equal(caughtUp.recording?.parentEditId, slower.recording?.editId);
  assert.notEqual(caughtUp.recording?.branchId, sibling.recording.branchId);
  assert.equal(caughtUp.baseUpdatedAt, seed.updatedAt);
});

for (const storage of ["is full", "has room again but the journal is behind"] as const) {
  test(`a CarPlay rewind follows the phone save the journal refused when storage ${storage}`, async () => {
    const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: Date.now() + 60_000, intentionalRegression: true });
    const { f } = c;
    const server = revisionServer(f);
    const { car, sync } = c.open();
    f.options.restoredProgressBookId.current = "book";
    f.options.playbackTouchedRef.current = true;
    // The journal holds this recording's first edit; the server gets a later one.
    f.options.audioRef.current.currentTime = 1100;
    await sync.persistProgress();
    Object.assign(c.down, { localStorageWrites: true, indexedDB: true });
    f.options.audioRef.current.currentTime = 1200;
    await sync.persistProgress();
    const phone = server.get();
    assert.equal(phone.bookPositionSeconds, 1200);
    if (storage !== "is full") c.down.localStorageWrites = false;
    c.native()[0].baseUpdatedAt = phone.updatedAt;
    await car.adoptCarPlaybackState();
    const sent = f.writes.at(-1)!.progress;
    assert.equal(sent.recording?.id, phone.recording?.id);
    assert.equal(sent.recording?.sequence, phone.recording!.sequence + 1);
    assert.equal(server.get().bookPositionSeconds, 800);
  });
}

test("a CarPlay rewind follows a phone save only IndexedDB kept through a restart", async () => {
  const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: Date.now() + 60_000, intentionalRegression: true });
  const { f } = c;
  const server = revisionServer(f);
  const { sync } = c.open();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.audioRef.current.currentTime = 1100;
  await sync.persistProgress();
  c.down.localStorageWrites = true;
  f.options.audioRef.current.currentTime = 1200;
  await sync.persistProgress();
  c.native()[0].baseUpdatedAt = server.get().updatedAt;
  await c.open().car.adoptCarPlaybackState();
  assert.equal(server.get().bookPositionSeconds, 800);
});

test("an older CarPlay rewind does not pass for an edit made after a phone save held only in memory", async () => {
  const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: Date.now() - 60_000, intentionalRegression: true });
  const { f } = c;
  const server = revisionServer(f);
  const { car, sync } = c.open();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  Object.assign(c.down, { localStorageWrites: true, indexedDB: true });
  f.options.audioRef.current.currentTime = 1200;
  await sync.persistProgress();
  await car.adoptCarPlaybackState();
  assert.equal(server.get().bookPositionSeconds, 1200);
});

for (const timing of ["after", "during"] as const) {
  test(`a phone rewind made ${timing} a CarPlay rewind's save is sent as deliberate with storage full`, async () => {
    const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: Date.now() + 1000, intentionalRegression: true });
    const { f } = c;
    const server = revisionServer(f);
    let phone: Promise<void> | undefined;
    let rewindPhone: () => Promise<void>;
    const save = f.dependencies["./api"].saveProgress;
    f.dependencies["./api"].saveProgress = async (...args) => {
      const reply = await save(...args);
      if (timing === "during") phone ??= rewindPhone();
      return reply;
    };
    const { car, sync } = c.open();
    Object.assign(c.down, { localStorageWrites: true, indexedDB: true });
    f.options.restoredProgressBookId.current = "book";
    f.options.playbackTouchedRef.current = true;
    rewindPhone = () => {
      // Taking over from the car reopens the book at the server's copy.
      f.options.playbackBaselineRef.current = reliability.syncedProgress(server.get());
      f.options.intentionalSeekGenerationRef.current.set("book", 1);
      f.options.intentionalSeekTargetRef.current.set("book", 500);
      f.options.audioRef.current.currentTime = 500;
      return sync.persistProgress();
    };
    await car.adoptCarPlaybackState();
    phone ??= rewindPhone();
    await phone;
    assert.deepEqual(f.writes.map(write => [write.progress.bookPositionSeconds, write.options.intentionalSeek]),
      [[800, true], [500, true]]);
    assert.equal(server.get().bookPositionSeconds, 500);
  });
}

test("a phone save answered after a refused CarPlay checkpoint does not hide it from the next CarPlay seek", async () => {
  const seekedAt = Date.now() + 60_000;
  const c = carCheckpointFixture({ bookPositionSeconds: 3000, updatedAt: seekedAt });
  const { f } = c;
  const server = revisionServer(f);
  const save = f.dependencies["./api"].saveProgress;
  f.dependencies["./api"].saveProgress = async (...args) => {
    const reply = await save(...args);
    if (f.writes.length === 1) {
      // The car starts, and storage recovers, while the phone's last save is on its way.
      while (f.shelf().bookPositionSeconds !== 3000) await new Promise(resolve => setImmediate(resolve));
      c.down.localStorageWrites = false;
    }
    return reply;
  };
  const { car, sync } = c.open();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  c.down.localStorageWrites = true;
  f.options.audioRef.current.currentTime = 1100;
  const phone = sync.persistProgress();
  await car.adoptCarPlaybackState();
  await phone;
  assert.equal(server.get().bookPositionSeconds, 3000);
  c.native().push({ bookId: "book", trackId: "track", positionSeconds: 800, bookPositionSeconds: 800, durationSeconds: 7200,
    finished: false, intentionalRegression: true, baseUpdatedAt: server.get().updatedAt, updatedAt: seekedAt + 1000 });
  await car.adoptCarPlaybackState();
  assert.equal(server.get().bookPositionSeconds, 800);
});

for (const phoneListensAfter of [false, true]) {
  test(`a CarPlay rewind retried offline with every store down ${phoneListensAfter ? "does not replace later phone listening" : "is saved once the server is back"}`, async () => {
    const rewoundAt = Date.now() + (phoneListensAfter ? -60_000 : 60_000);
    const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: rewoundAt, intentionalRegression: true });
    const { f } = c;
    const server = revisionServer(f, c.down);
    const { car, sync } = c.open();
    f.options.restoredProgressBookId.current = "book";
    f.options.playbackTouchedRef.current = true;
    const listenTo = (seconds: number) => {
      f.options.audioRef.current.currentTime = seconds;
      return sync.persistProgress();
    };
    if (!phoneListensAfter) {
      await listenTo(1100);
      Object.assign(c.down, { localStorageWrites: true, indexedDB: true });
      await listenTo(1200);
      c.native()[0].baseUpdatedAt = server.get().updatedAt;
    }
    Object.assign(c.down, { localStorageWrites: true, indexedDB: true, server: true });
    for (let attempt = 0; attempt < 2; attempt += 1) await car.adoptCarPlaybackState();
    assert.deepEqual(c.acknowledged, []);
    c.down.server = false;
    if (phoneListensAfter) await listenTo(1300);
    await car.adoptCarPlaybackState();
    assert.equal(server.get().bookPositionSeconds, phoneListensAfter ? 1300 : 800);
    assert.deepEqual(c.acknowledged, phoneListensAfter ? [] : [rewoundAt]);
  });
}

function openOfflinePlayer(c: ReturnType<typeof carCheckpointFixture>) {
  const { f } = c;
  // Run the restore effect before any CarPlay listener can retry the session.
  const { useEffect } = f.dependencies.react;
  f.dependencies.react.useEffect = () => 0;
  const { car, sync } = c.open();
  f.dependencies.react.useEffect = useEffect;
  f.options.previousCheckpoint = sync.previousCheckpoint;
  f.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
  Object.assign(c.down, { localStorageWrites: true, indexedDB: true, server: true });
  return { car, sync };
}

for (const source of ["phone", "CarPlay"]) {
  test(`a ${source} seek answered during restore cannot authorize a later backward clock`, async t => {
    t.mock.timers.enable({ apis: ["Date"], now: carSession.updatedAt - 1000 });
    const c = carCheckpointFixture({ ...carSession, bookPositionSeconds: 800, intentionalRegression: true }, { journaled: false });
    const { f } = c;
    const server = revisionServer(f, c.down);
    const { car, sync } = openOfflinePlayer(c);
    f.options.restoredProgressBookId.current = "book";
    f.options.playbackTouchedRef.current = true;
    f.options.intentionalSeekGenerationRef.current.set("book", 1);
    f.options.intentionalSeekTargetRef.current.set("book", 500);
    f.options.audioRef.current.currentTime = 500;
    await sync.persistProgress();
    sync.clearPlaybackSession();
    t.mock.timers.tick(1000);
    if (source === "CarPlay") await car.adoptCarPlaybackState();

    Object.assign(c.down, { localStorageWrites: false, indexedDB: false, server: false });
    server.set({ ...f.server, positionSeconds: 1400, bookPositionSeconds: 1400, updatedAt: "1790769650000" });
    await f.restore();
    assert.equal(f.seeks.at(-1)?.positionSeconds, 1400);
    f.options.playbackTouchedRef.current = true;
    f.options.audioRef.current.currentTime = 300;
    await sync.persistProgress();
    assert.deepEqual(f.writes.map(write => [write.progress.positionSeconds, write.options.intentionalSeek]),
      [[source === "CarPlay" ? 800 : 500, true], [300, false]]);
    assert.equal(server.get().bookPositionSeconds, 1400);
  });
}

async function adoptRewindWhileOffline(c: ReturnType<typeof carCheckpointFixture>, stillFull = false) {
  const { f } = c;
  const { car, sync } = openOfflinePlayer(c);
  await car.adoptCarPlaybackState();
  assert.deepEqual(c.acknowledged, []);
  const rewind = sync.previousCheckpoint(f.book.id);
  assert.ok(rewind?.unansweredSeek);

  Object.assign(c.down, { localStorageWrites: stillFull, indexedDB: stillFull, server: false });
  return { car, sync, rewind };
}

for (const baseUpdatedAt of [undefined, ""]) {
  test(`restoring a CarPlay rewind with ${baseUpdatedAt === undefined ? "no recorded revision" : "an unplayed shelf"}`, async () => {
    const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt: carSession.updatedAt,
      intentionalRegression: true, baseUpdatedAt }, { unplayed: true });
    await adoptRewindWhileOffline(c);
    const stored = unplayedServer(c);
    Object.assign(c.f.dependencies["./api"], { getProgress: async () => stored() });
    await c.f.restore();
    assert.equal(c.f.seeks.at(-1)?.positionSeconds, 800);
    assert.equal(c.f.writes.length, baseUpdatedAt === undefined ? 0 : 1);
    assert.equal(stored()?.bookPositionSeconds, baseUpdatedAt === undefined ? undefined : 800);
  });
}

for (const [source, resumed, stillFull = false] of [
  ["no other copy", 800], ["matching native recovery", 800], ["later native listening", 820],
  ["later cached listening", 1200], ["a newer server revision", 1400],
  ["older journal", 800, true], ["later native listening", 820, true]
] as const) {
  test(`the phone resumes before CarPlay retries an offline rewind (${source}${stillFull ? ", storage still full" : ""})`, async t => {
    const { updatedAt } = carSession;
    t.mock.timers.enable({ apis: ["Date"], now: updatedAt + 20_000 });
    const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt, intentionalRegression: true }, { journaled: stillFull });
    const { f } = c;
    const server = revisionServer(f, c.down);
    const { car, sync, rewind } = await adoptRewindWhileOffline(c, stillFull);
    f.options.nativeAudio = true;
    if (source === "matching native recovery" || source === "later native listening") {
      f.dependencies["./nativeAudio"].getNativeAudioRecovery = async () => ({
        trackId: "track", positionSeconds: resumed, bookPositionSeconds: resumed,
        updatedAt: source === "matching native recovery" ? updatedAt : updatedAt + 1000
      });
    } else if (source === "later cached listening") {
      c.indexedDB.set(f.book.id, reliability.pendingProgress({ ...f.server, positionSeconds: resumed,
        bookPositionSeconds: resumed, updatedAt: new Date(updatedAt + 1000).toISOString() }, null, f.server.updatedAt));
    } else if (source === "a newer server revision") {
      server.set({ ...f.server, positionSeconds: resumed, bookPositionSeconds: resumed,
        updatedAt: String(Number(f.server.updatedAt) + 1) });
    }
    await f.restore();
    assert.equal(f.seeks.at(-1)?.positionSeconds, resumed);
    if (stillFull) {
      const receipt = sync.previousCheckpoint(f.book.id);
      assert.equal(receipt?.syncStatus, "synced");
      assert.equal(receipt?.unansweredSeek, undefined);
      Object.assign(c.down, { localStorageWrites: false, indexedDB: false });
    }
    f.options.playbackTouchedRef.current = true;
    f.options.audioRef.current.currentTime = resumed + 10;
    await sync.persistProgress();
    await car.adoptCarPlaybackState();
    assert.equal(server.get().bookPositionSeconds, resumed + 10);
    assert.equal(f.writes.length, 2);
    const [replay, listening] = f.writes;
    assert.equal(replay.options.intentionalSeek, source !== "later cached listening");
    assert.equal(replay.progress.baseUpdatedAt, f.server.updatedAt);
    if (source !== "later cached listening") assert.equal(replay.progress.recording?.id, rewind.recording.id);
    assert.equal(listening.options.intentionalSeek, false);
  });
}

for (const [phoneSeek, stillFull, next = "listen"] of [
  [null, false], [null, true], [500, true], [2000, false], [500, false, "seek"], [500, false, "reopen"]
] as const) {
  const action = phoneSeek === null ? "listening" : `a seek to ${phoneSeek}`;
  test(`a retained CarPlay rewind keeps ${action} on the phone (storage ${stillFull ? "full" : "back"}, then ${next})`, async t => {
    const { updatedAt } = carSession;
    t.mock.timers.enable({ apis: ["Date"], now: updatedAt + 10_000 });
    const c = carCheckpointFixture({ bookPositionSeconds: 800, updatedAt, intentionalRegression: true }, { journaled: false });
    const { f } = c;
    const server = revisionServer(f, c.down);
    const { car, sync } = openOfflinePlayer(c);
    await car.adoptCarPlaybackState();
    await f.restore();
    assert.equal(f.seeks.at(-1)?.positionSeconds, 800);
    f.options.playbackTouchedRef.current = true;
    if (phoneSeek !== null) {
      f.options.intentionalSeekGenerationRef.current.set(f.book.id, 1);
      f.options.intentionalSeekTargetRef.current.set(f.book.id, phoneSeek);
    }
    const position = phoneSeek ?? 810;
    f.options.audioRef.current.currentTime = position;
    await sync.persistProgress();
    const listening = sync.previousCheckpoint(f.book.id);
    assert.equal(listening?.bookPositionSeconds, position);
    if (stillFull) await car.adoptCarPlaybackState();
    assert.deepEqual(c.acknowledged, []);

    if (next === "reopen") {
      f.cancelRestore();
      sync.clearPlaybackSession();
    }
    if (next === "seek") {
      // A seek across tracks is marked before the new track loads and saves.
      f.options.intentionalSeekGenerationRef.current.set(f.book.id, 2);
      f.options.intentionalSeekTargetRef.current.set(f.book.id, 300);
    }
    Object.assign(c.down, { localStorageWrites: stillFull, indexedDB: stillFull, server: false });
    await car.adoptCarPlaybackState();
    assert.equal(server.get().bookPositionSeconds, position);
    assert.equal(server.get().recording?.editId, listening.recording?.editId);
    assert.deepEqual(c.acknowledged, [updatedAt]);
    if (next === "reopen") {
      await f.restore();
      assert.equal(f.seeks.at(-1)?.positionSeconds, position);
      f.options.playbackTouchedRef.current = true;
    }
    t.mock.timers.tick(10_000);
    const clock = next === "listen" ? position + 10 : 300;
    f.options.audioRef.current.currentTime = clock;
    await sync.persistProgress();
    assert.equal(f.writes.at(-1)?.progress.bookPositionSeconds, clock);
    assert.equal(server.get().bookPositionSeconds, next === "reopen" ? position : clock);
    assert.equal(f.writes.at(-1)?.options.intentionalSeek, next === "seek");
  });
}

/** A phone or CarPlay rewind made offline while localStorage refuses writes, then an app restart. */
async function offlineRewindWithStorageFull(device: "phone" | "car", to: number, then?: "phone" | "car") {
  const c = carCheckpointFixture({ bookPositionSeconds: to, updatedAt: Date.now() + 1000, intentionalRegression: true });
  const { f } = c;
  const server = revisionServer(f, c.down);
  Object.assign(c.down, { localStorageWrites: true, server: true });
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  const { car, sync } = c.open();
  if (device === "car") await car.adoptCarPlaybackState();
  else {
    f.options.intentionalSeekGenerationRef.current.set("book", 1);
    f.options.intentionalSeekTargetRef.current.set("book", to);
    f.options.audioRef.current.currentTime = to;
    await sync.persistProgress();
  }
  if (then === "phone") {
    f.options.audioRef.current.currentTime = to + 10;
    await sync.persistProgress();
  } else if (then === "car") {
    c.native().splice(0, 1, { bookId: "book", trackId: "track", positionSeconds: to + 10, bookPositionSeconds: to + 10,
      durationSeconds: 7200, finished: false, intentionalRegression: false, baseUpdatedAt: f.server.updatedAt,
      updatedAt: Date.now() + 5000 });
    await car.adoptCarPlaybackState();
  }
  for (const name of ["intentionalSeekGenerationRef", "intentionalSeekTargetRef", "acknowledgedSeekGenerationRef"]) {
    f.options[name].current = new Map();
  }
  f.options.playbackBaselineRef.current = null;
  const restarted = c.open();
  f.options.storeCanonicalServerProgress = restarted.sync.storeCanonicalServerProgress;
  f.options.previousCheckpoint = restarted.sync.previousCheckpoint;
  c.down.server = false;
  return { ...c, server, restarted };
}

for (const device of ["phone", "car"] as const) {
  for (const [to, then] of [[500, undefined], [0, undefined], [500, "phone"], [0, "car"]] as const) {
    test(`a ${device} rewind to ${to} s made offline with storage full${then ? `, then ${then} listening,` : ""} is still deliberate when the shelf replays it`, async () => {
      const { f, server } = await offlineRewindWithStorageFull(device, to, then);
      await loadHook("useLibrary", f.dependencies)(f.options).loadBooks();
      await new Promise(resolve => setImmediate(resolve));
      assert.equal(server.get().bookPositionSeconds, then ? to + 10 : to);
      assert.deepEqual(f.writes.map(({ options }) => [options.intentionalSeek, options.intentionalRegression]), [[true, true]]);
    });
  }
}

test("a rewind made offline with storage full is still deliberate when the player saves it after a restart", async () => {
  const c = await offlineRewindWithStorageFull("phone", 500);
  const { f, server, restarted } = c;
  c.down.server = true;
  // An offline restore resumes from the copy IndexedDB kept.
  f.options.playbackBaselineRef.current = c.indexedDB.get("book");
  f.options.audioRef.current.currentTime = 505;
  await restarted.sync.persistProgress();
  c.down.server = false;
  f.options.audioRef.current.currentTime = 510;
  await restarted.sync.persistProgress();
  assert.equal(server.get().bookPositionSeconds, 510);
  // Once answered, it does not mark later listening or a stray backward clock.
  assert.equal(c.indexedDB.get("book")!.unansweredSeek, undefined);
  f.options.audioRef.current.currentTime = 400;
  await restarted.sync.persistProgress();
  assert.equal(f.writes.at(-1)!.options.intentionalSeek, false);
  assert.equal(server.get().bookPositionSeconds, 510);
});

for (const accepted of [true, false]) {
  test(`${accepted ? "an accepted" : "a refused"} seek stops marking the listening saved while it was on its way`, () => {
    const start = reliability.syncedProgress({ bookId: "book", trackId: "track", positionSeconds: 1000,
      bookPositionSeconds: 1000, durationSeconds: 7200, updatedAt: "1790769600000" }, "2026-09-30T11:55:00Z");
    const at = (seconds: number) => ({ ...start, positionSeconds: seconds, bookPositionSeconds: seconds,
      updatedAt: "2026-09-30T12:00:00Z" });
    const seek = reliability.pendingProgress(at(500), start, undefined, true, 500);
    const listened = reliability.pendingProgress(at(510), seek);
    const laterSeek = reliability.pendingProgress(at(300), seek, undefined, true, 300);
    const saved = { ...(accepted ? seek : start), updatedAt: "1790769660000", accepted };
    assert.deepEqual(listened.unansweredSeek, seek.unansweredSeek);
    assert.equal(reliability.rebasePendingProgress(listened, seek, saved).unansweredSeek, undefined);
    assert.equal(reliability.rebasePendingProgress(laterSeek, seek, saved).unansweredSeek?.targetBookPosition, 300);
  });
}

test("a phone rewind the server refused does not mark the next save as deliberate", async () => {
  const { f, open } = carCheckpointFixture(carSession);
  const server = revisionServer(f);
  const { sync } = open();
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  f.options.acknowledgedServerPositionRef.current.set("book", 1000);
  // Another device saves first, so the phone's rewind has an old base.
  server.set({ ...f.server, positionSeconds: 1500, bookPositionSeconds: 1500, updatedAt: "1790769650000" });
  f.options.intentionalSeekGenerationRef.current.set("book", 1);
  f.options.intentionalSeekTargetRef.current.set("book", 500);
  f.options.audioRef.current.currentTime = 500;
  await sync.persistProgress();
  f.options.intentionalSeekTargetRef.current.delete("book");
  f.options.audioRef.current.currentTime = 505;
  await sync.persistProgress();
  assert.deepEqual(f.writes.map(({ progress, options }) =>
    [progress.bookPositionSeconds, options.intentionalSeek, options.intentionalRegression]),
  [[500, true, true], [505, false, false]]);
  assert.equal(server.get().bookPositionSeconds, 1500);
});

/** The phone's hooks with the app's own retry, whose one timer the test runs by hand. */
function retryFixture(beforeSave?: () => Promise<void>) {
  const c = carCheckpointFixture(carSession);
  const { f } = c;
  const server = revisionServer(f, c.down);
  const answer = f.dependencies["./api"].saveProgress;
  let failure: unknown = null;
  let orders = true;
  f.dependencies["./api"].saveProgress = async (id: string, progress: Progress, options?: ProgressWriteOptions) => {
    if (failure) throw failure;
    // 0.3.1 and 0.4.0 ignore the revision a save follows.
    if (!orders) server.set({ ...server.get(), updatedAt: progress.baseUpdatedAt ?? "" });
    if (beforeSave) await beforeSave();
    return answer(id, progress, options);
  };
  let timer: (() => void) | null = null;
  const events = new EventTarget();
  const retry = createProgressRetry({
    addEventListener: events.addEventListener.bind(events), removeEventListener: events.removeEventListener.bind(events),
    setTimeout(handler: TimerHandler) { timer = handler as () => void; return 1; }, clearTimeout() { timer = null; }
  }, { visibilityState: "visible", addEventListener: () => {}, removeEventListener: () => {} });
  Object.assign(f.options, { progressRetry: retry, playerOnScreen: () => true });
  f.options.nativeForegroundSyncGateRef.current.shouldDeferServerAdoption = () => false;
  f.options.restoredProgressBookId.current = "book";
  f.options.playbackTouchedRef.current = true;
  const api = { getFreshProgress: f.dependencies["./api"].getFreshProgress };
  f.dependencies["./api"].getFreshProgress = (book: FixtureBook) => api.getFreshProgress(book);
  let serverKey = "server";
  f.dependencies["./api"].getServerStorageKey = () => serverKey;
  // CarPlay's own effects are not part of these tests.
  const { useEffect } = f.dependencies.react;
  f.dependencies.react.useEffect = () => 0;
  const { sync } = c.open();
  f.dependencies.react.useEffect = useEffect;
  Object.assign(f.options, { progressScope: sync.progressScope, retryProgress: sync.retryProgress,
    previousCheckpoint: sync.previousCheckpoint, storeCanonicalServerProgress: sync.storeCanonicalServerProgress });
  retry.start((save: WaitingProgressSave, ordered: boolean) =>
    sync.foregroundProgressActionsRef.current.resendProgress(save, ordered), async () => orders);
  const settle = async () => { for (let turn = 0; turn < 5; turn += 1) await new Promise(resolve => setImmediate(resolve)); };
  return { ...c, f, server, sync, retry, api,
    /** The server cannot be reached, or answers every save with `error`. */
    fail(error: unknown = new TypeError("Failed to fetch")) { failure = error; },
    /** The listener stops at `seconds`, after a deliberate seek there if `seek` is set. */
    async pauseAt(seconds: number, seek = false) {
      if (seek) {
        const seeks = f.options.intentionalSeekGenerationRef.current;
        seeks.set("book", (seeks.get("book") ?? 0) + 1);
        f.options.intentionalSeekTargetRef.current.set("book", seconds);
        const mark = reliability.finishedMark(f.book.progress);
        f.options.seenFinishedMarkRef.current.set("book", mark);
        seekIntent.recordProgressSeekIntent(f.storage, "server", "reader", "book", seconds, undefined, mark);
      }
      f.options.audioRef.current.currentTime = seconds;
      await sync.persistProgress();
    },
    /** Another device marks the book finished, which leaves the server's revision alone. */
    finishElsewhere(finishedMarkedAt?: number) { server.set({ ...server.get(), finishedOverride: true, finishedMarkedAt }); },
    /** The server is one from before it could order a late save. */
    olderServer() { orders = false; },
    switchServer(key: string) { serverKey = key; },
    waiting: () => timer !== null,
    async recover() { failure = null; const run = timer; timer = null; run?.(); await settle(); },
    /** Another device's save, which moves the server's revision on. */
    async otherDevice(seconds: number) {
      server.set({ ...server.get(), positionSeconds: seconds, bookPositionSeconds: seconds,
        recording: { id: "f".repeat(32), sequence: 1 }, updatedAt: String(Number(server.get().updatedAt) + 1) });
    } };
}

for (const [name, error] of [["was unreachable", undefined], ["answered 500", new ApiError("", 500)],
  ["was still scanning its library", new ApiError("Book not found", 404)]] as const) {
  test(`a pause made while the server ${name} is sent once it answers, with no new save`, async () => {
    const r = retryFixture();
    r.fail(error);
    await r.pauseAt(1100);
    const attempted = r.f.checkpoint();
    assert.equal(r.server.get().bookPositionSeconds, 1000);
    await r.recover();
    assert.equal(r.server.get().bookPositionSeconds, 1100);
    assert.deepEqual(r.f.writes[0].progress.recording, attempted.recording, "the same edit, not a new one");
    assert.equal(r.f.checkpoint().syncStatus, "synced");
    assert.equal(r.waiting(), false);
  });
}

test("a place saved in a sitting that was closed offline is still sent", async () => {
  const r = retryFixture();
  r.fail();
  await r.pauseAt(1100);
  r.sync.clearPlaybackSession();
  await r.recover();
  assert.equal(r.server.get().bookPositionSeconds, 1100);
});

for (const to of [500, 0]) {
  test(`an offline rewind to ${to} s is still deliberate when it is sent again`, async () => {
    const r = retryFixture();
    r.f.options.acknowledgedServerPositionRef.current.set("book", 1000);
    r.fail();
    await r.pauseAt(to, true);
    await r.recover();
    assert.equal(r.server.get().bookPositionSeconds, to);
    assert.deepEqual([r.f.writes[0].options.intentionalSeek, r.f.writes[0].options.intentionalRegression], [true, true]);
    assert.equal(seekIntent.readProgressSeekIntent(r.f.storage, "server", "reader", "book"), null);
  });
}

for (const seek of [false, true]) {
  test(`a late ${seek ? "rewind" : "pause"} never replaces a newer place from another device, and the player follows it`, async () => {
    const r = retryFixture();
    r.fail();
    await r.pauseAt(seek ? 500 : 1100, seek);
    await r.otherDevice(1050);
    await r.recover();
    assert.equal(r.f.writes.length, 1);
    assert.equal(r.server.get().bookPositionSeconds, 1050);
    assert.equal(r.f.seeks.at(-1)?.positionSeconds, 1050);
    assert.equal(r.waiting(), false, "a refusal is an answer");
  });
}

test("a place held only in memory, with every store full, is sent again", async () => {
  const r = retryFixture();
  Object.assign(r.down, { localStorageWrites: true, indexedDB: true });
  r.fail();
  await r.pauseAt(1100);
  await r.recover();
  assert.equal(r.server.get().bookPositionSeconds, 1100);
});

test("a refused pause follows the server even if an older pause is waiting to retry", async () => {
  const r = retryFixture();
  r.fail();
  await r.pauseAt(1100);
  await r.otherDevice(1050);
  r.fail(null);
  await r.pauseAt(1200);
  await r.recover();
  assert.deepEqual(r.f.writes.map(({ progress }) => progress.bookPositionSeconds), [1200]);
  assert.equal(r.server.get().bookPositionSeconds, 1050);
  assert.equal(r.f.seeks.at(-1)?.positionSeconds, 1050);
});

for (const order of ["before the retry", "while the retry is on its way"] as const) {
  test(`coming back ${order} does not move the player off a rewind only memory holds`, async () => {
    const r = retryFixture();
    // This device never stored the book, so nothing else says it has a place.
    r.f.storage.removeItem("operalibre.progressCheckpoint.v1.server.reader.book");
    Object.assign(r.down, { localStorageWrites: true, indexedDB: true });
    r.fail();
    await r.pauseAt(500, true);
    const actions = r.sync.foregroundProgressActionsRef;
    if (order === "before the retry") await actions.current.adoptNewerServerProgress();
    else {
      // The server's old place is read first and arrives last.
      const { getFreshProgress } = r.api;
      const old = r.server.get();
      let arrive!: () => void;
      const late = new Promise<void>(resolve => { arrive = resolve; });
      let reads = 0;
      r.api.getFreshProgress = async (book) => {
        if (reads++ > 0) return getFreshProgress(book);
        await late;
        return old;
      };
      const reading = actions.current.adoptNewerServerProgress();
      const delivering = r.recover();
      arrive();
      await Promise.all([reading, delivering]);
    }
    await r.recover();
    assert.deepEqual(r.f.seeks, [], "the player stays on the rewind");
    await r.pauseAt(510);
    assert.equal(r.server.get().bookPositionSeconds, 510, "listening on from the rewind is saved");
  });
}

test("two tabs send the newer tab's place, and the older tab does not take it back", async () => {
  const r = retryFixture();
  r.fail();
  await r.pauseAt(1100);
  // The other tab pauses later, also offline, and journals over this one.
  const other = await import(`../src/reliability.ts?tab=${Math.random()}`) as typeof reliability;
  const later = other.pendingProgress({ ...r.f.server, positionSeconds: 1400, bookPositionSeconds: 1400,
    updatedAt: new Date(Date.now() + 5000).toISOString() }, null, r.f.server.updatedAt);
  r.f.write(later);
  await r.recover();
  assert.deepEqual(r.f.writes.map(({ progress }) => progress.recording?.editId), [later.recording?.editId]);
  assert.equal(r.server.get().bookPositionSeconds, 1400);
  // The other tab's own retry repeats the same edit, which changes nothing.
  await r.f.dependencies["./api"].saveProgress("book", later, {});
  assert.equal(r.server.get().bookPositionSeconds, 1400);
});

test("a place the shelf's replay already delivered is not sent again", async () => {
  const r = retryFixture();
  r.fail();
  await r.pauseAt(1100);
  r.fail(null);
  await loadHook("useLibrary", r.f.dependencies)(r.f.options).loadBooks();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(r.f.writes.length, 1);
  await r.recover();
  assert.equal(r.f.writes.length, 1);
  assert.equal(r.waiting(), false);
});

test("a waiting place is dropped when the app is pointed at another server or account", async () => {
  const r = retryFixture();
  r.fail();
  await r.pauseAt(1100);
  r.switchServer("another-server");
  await r.recover();
  assert.deepEqual(r.f.writes, []);
  assert.equal(r.waiting(), false);
});

for (const sender of ["shelf replay", "restore"] as const) {
  test(`a place the ${sender} could not deliver after a restart is sent once the server answers`, async () => {
    const r = retryFixture();
    r.f.write(r.f.local);
    r.fail(new ApiError("", 500));
    if (sender === "restore") {
      // Restore hands its save to the retry through the props it was given.
      await r.f.restore();
    } else {
      await loadHook("useLibrary", r.f.dependencies)(r.f.options).loadBooks();
      await new Promise(resolve => setImmediate(resolve));
    }
    assert.equal(r.waiting(), true);
    await r.recover();
    assert.equal(r.server.get().bookPositionSeconds, 1060);
  });
}

/** A rewind made while the server was away, then a finish from another device. */
async function lateRewind(seenMark?: number, newMark = seenMark) {
  const r = retryFixture();
  if (seenMark) Object.assign(r.f.shelf(), { finishedOverride: true, finishedMarkedAt: seenMark });
  r.f.options.acknowledgedServerPositionRef.current.set("book", 1000);
  r.fail();
  await r.pauseAt(5, true);
  r.finishElsewhere(newMark);
  // The shelf can learn of the finish before the rewind goes out.
  r.f.book.progress = { ...r.f.shelf(), finishedOverride: true, finishedMarkedAt: newMark };
  return r;
}

test("a late rewind to the start does not undo a newer finish from another device, on any server", async () => {
  const r = await lateRewind();
  // Hiding the app saves the same place again, dated after the finish.
  await r.sync.persistProgress();
  await r.recover();
  assert.equal(r.server.get().bookPositionSeconds, 5);
  assert.equal(r.server.get().finishedOverride, true);
});

for (const sender of ["shelf replay", "restore"] as const) {
  test(`a late rewind the ${sender} sends after a reload does not undo a newer finish either`, async () => {
    const r = await lateRewind();
    // Nothing in memory survives, the server's last position included.
    r.sync.clearPlaybackSession();
    r.f.options.acknowledgedServerPositionRef.current.clear();
    r.f.options.seenFinishedMarkRef.current.clear();
    r.fail(null);
    if (sender === "restore") await r.f.restore();
    else {
      await loadHook("useLibrary", r.f.dependencies)(r.f.options).loadBooks();
      await new Promise(resolve => setImmediate(resolve));
    }
    assert.equal(r.server.get().bookPositionSeconds, 5);
    assert.equal(r.server.get().finishedOverride, true);
  });
}

test("starting over does not undo a finish another device took off and put back since", async () => {
  const r = await lateRewind(1790769500000, 1790769700000);
  // The listener goes on for a few seconds, so the save is newer than the mark.
  await r.pauseAt(12);
  await r.recover();
  assert.equal(r.server.get().bookPositionSeconds, 12);
  assert.equal(r.server.get().finishedMarkedAt, 1790769700000);
});

test("starting a finished book over while the server is away still begins it again", async () => {
  const r = await lateRewind(1790769500000);
  await r.recover();
  assert.equal(r.server.get().bookPositionSeconds, 5);
  assert.equal(r.server.get().finishedOverride, null);
});

test("a waiting place is not sent on its own to a server that would let it replace a newer one", async () => {
  const r = retryFixture();
  r.olderServer();
  r.fail();
  await r.pauseAt(1100);
  await r.otherDevice(1020);
  await r.recover();
  assert.deepEqual(r.f.writes, []);
  assert.equal(r.server.get().bookPositionSeconds, 1020);
  assert.equal(r.waiting(), false);
  assert.equal(r.f.checkpoint().syncStatus, "pending", "the next save or reopening still has it");
});

test("a stalled IndexedDB read does not hold back the waiting places", async t => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const r = retryFixture();
  r.fail();
  await r.pauseAt(1100);
  r.down.indexedDBStalled = true;
  await r.recover();
  assert.deepEqual(r.f.writes, []);
  t.mock.timers.tick(2_000);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(r.server.get().bookPositionSeconds, 1100);
  assert.equal(r.f.checkpoint().syncStatus, "synced");
});

for (const sender of ["shelf replay", "restore"] as const) {
  for (const movedOn of [false, true]) {
    test(`a journal from before saves had revisions is kept after a failed ${sender}${movedOn ? ", and gives way to a newer place" : ""}`, async () => {
      const r = retryFixture();
      r.f.write({ ...r.f.server, positionSeconds: 1060, bookPositionSeconds: 1060, updatedAt: "2026-09-30T12:01:00Z" });
      r.fail(new ApiError("", 500));
      if (sender === "restore") await r.f.restore();
      else {
        await loadHook("useLibrary", r.f.dependencies)(r.f.options).loadBooks();
        await new Promise(resolve => setImmediate(resolve));
      }
      assert.equal(r.waiting(), true);
      if (movedOn) await r.otherDevice(1040);
      await r.recover();
      assert.equal(r.server.get().bookPositionSeconds, movedOn ? 1040 : 1060);
      assert.equal(r.waiting(), false);
    });
  }
}

test("a stray clock near the start does not get the reset guard lifted by an unaware seek", () => {
  assert.deepEqual(seekIntent.progressSeekFlags(0, { intentionalSeek: true, intentionalRegression: false }),
    { intentionalSeek: true, intentionalRegression: false, seenFinishedMark: 0 });
  assert.deepEqual(seekIntent.progressSeekFlags(5, { intentionalSeek: true, intentionalRegression: true }),
    { intentionalSeek: false, intentionalRegression: true });
  assert.deepEqual(seekIntent.progressSeekFlags(500, { intentionalSeek: true, intentionalRegression: true }),
    { intentionalSeek: true, intentionalRegression: true, seenFinishedMark: 0 });
});

function finishWithRetry(
  r: ReturnType<typeof retryFixture>,
  playbackBookId: string,
  finish: () => void
) {
  const { changeBookCompletion } = loadHook("useBookCompletion", {
    ...r.f.dependencies, react: { ...r.f.dependencies.react, useState: (value: unknown) => [value, () => {}] },
    "./formatting": { errorMessage: () => "" }, "./native": { haptic: () => {} },
    "@capacitor/core": { Capacitor: { isNativePlatform: () => false } },
    "./api": { ...r.f.dependencies["./api"], setBookCompletion: async () => {
      finish();
      return { ...r.f.shelf(), status: "finished" };
    } }
  })({ ...r.f.options, clearPlaybackSession: () => {}, completionPendingBookId: null, onBookFinished: () => {},
    playbackBookId, playbackBookIdRef: { current: playbackBookId }, playbackReportRef: { current: null },
    setCompletionError: () => {}, setCompletionPendingBookId: () => {}, setUnplayedConfirmationBookId: () => {} });
  return changeBookCompletion(r.f.book, true);
}

test("finishing another book waits for its in-flight retry", async () => {
  const order: string[] = [];
  let markSent!: () => void;
  const sent = new Promise<void>(resolve => { markSent = resolve; });
  let reply!: () => void;
  const answer = new Promise<void>(resolve => { reply = resolve; });
  const r = retryFixture(async () => {
    markSent();
    await answer;
    order.push("save");
  });
  r.fail();
  await r.pauseAt(1100);
  const delivery = r.recover();
  await sent;
  const finished = finishWithRetry(r, "another-book", () => { order.push("finish"); });
  reply();
  assert.equal(await finished, true);
  await delivery;
  assert.deepEqual(order, ["save", "finish"]);
});

for (const finished of [true, false]) {
  test(`a waiting place ${finished ? "does not follow a finish that worked" : "is still sent after a finish that failed"}`, async () => {
    const r = retryFixture();
    r.fail();
    await r.pauseAt(1100);
    assert.equal(await finishWithRetry(r, "book", () => {
      if (!finished) throw new TypeError("Failed to fetch");
    }), finished);
    await r.recover();
    assert.deepEqual(r.f.writes.map(({ progress }) => progress.bookPositionSeconds), finished ? [] : [1100]);
  });
}
