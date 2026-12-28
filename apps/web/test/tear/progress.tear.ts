import { assert, choice, host, knownBug, test, type Choice } from "@anomaly/tear/mbt";
import { loadHook } from "../hookHarness.ts";
import * as clips from "../../src/clips.ts";
import * as carLibrary from "../../src/carLibrary.ts";
import * as seekIntent from "../../src/progressSeekIntent.ts";
import { createProgressRetry, type WaitingProgressSave } from "../../src/progressRetry.ts";
import type { CarPlaybackSession } from "../../src/carLibrary.ts";
import type { Progress } from "../../src/types.ts";

// The real useProgressSync, useCarPlay, usePlaybackRestore and useLibrary
// hooks, sharing one journal and one server. tear picks the listener's actions,
// when storage fills up or the connection drops, and which of them overlap.
// A failed save is retried by the app's own timer as soon as the connection is
// back, so it can land in the middle of whatever the listener does next.
// Once the phone is back online, whatever was chosen last must be on the server.
//
// Run it with `npm run test:tear` (needs Bun). Turn a real failure into a plain test in
// progressReconciliation.test.ts, so CI guards against it without tear.

const BOOK_SECONDS = 7200;
const START_MS = Date.parse("2027-01-01T00:00:00Z");
/** Event-loop turns a request spends on the wire before the server sees it, and again before its reply lands. */
const WIRE_TURNS = 1;

type Act =
  | { op: "listen"; seconds: number }
  | { op: "phoneSeek"; to: number }
  | { op: "carSeek"; to: number }
  // These change this many turns into the step, so they can land mid-request.
  | { op: "storage"; full: Full; turns: number }
  | { op: "connection"; online: boolean; sender?: Sender; turns: number }
  // The app comes to the front, which reads CarPlay's sessions again even offline.
  | { op: "foreground" }
  // Another device marks the book finished, or takes the mark off, without moving its place.
  | { op: "mark"; finished: boolean };
/**
 * What sends the phone's saved place when the server is back: the `retry`, when
 * it restarted under an open app; the `shelf`, when the app was reopened and
 * nothing in memory remembers the failed save; or both at once.
 */
const SENDERS = ["retry", "shelf", "both"] as const;
type Sender = typeof SENDERS[number];
/** What refuses writes: nothing, localStorage, or IndexedDB as well. */
type Full = "none" | "local" | "all";
// `kept`: the server, a local store or CarPlay's own storage took the choice when it was made.
type Reply = { chose: number | null; car: boolean; kept: boolean };
type Snap = { server: number; player: number; journal: number | null; full: Full; online: boolean; settled: boolean;
  chainLost: boolean; finished: boolean; finishLost: boolean };
/** The last choice made on each device in a step: a device's own actions never overlap. */
type State = { step: number; phone?: Reply; car?: Reply };

// Bugs this model can find (car-retry only about once in 2,000 trials):
// `--bug-name <name>` puts one back.
const BUGS: Record<string, { hook: string; fixed: string; broken: string }> = {
  // #721: CarPlay built its save on a journal that storage had stopped updating.
  "car-follows-stale-journal": { hook: "useCarPlay",
    fixed: "const latest = previousCheckpoint(book.id);", broken: "const latest = checkpoint;" },
  // #721: a car rewind retried offline took its own last attempt for later phone listening.
  "car-retry-leaves-its-chain": { hook: "useCarPlay",
    fixed: "const ownAttempt = unsaved", broken: "const ownAttempt = false && unsaved" },
  // A pause made offline waited for the listener's next save.
  "failed-save-is-never-retried": { hook: "useProgressSync",
    fixed: "if (!answered) progressRetry?.keep(entry, scope, error);", broken: "" },
  // An offline rewind replayed from IndexedDB without the note that it was deliberate.
  "offline-rewind-loses-its-seek": { hook: "useLibrary",
    fixed: "progressSeekOptions(seekIntent, attempted,", broken: "progressSeekOptions(seekIntent, { ...attempted, unansweredSeek: undefined }," }
};
const DEFAULT_BUG = "car-follows-stale-journal";
// Not a line in a hook: the app reports every seek as one, and the server
// clears a finished mark without asking whether the listener had seen it.
const LATE_SEEK_BUG = "late-rewind-undoes-a-finish";
// The same, but only for a restart of a book that was finished then: the mark
// may since have been taken off and put back.
const OTHER_MARK_BUG = "restart-undoes-another-finish";
function plant(name: string | undefined, hook: string) {
  if (name === LATE_SEEK_BUG || name === OTHER_MARK_BUG) return undefined;
  const bug = name === undefined ? undefined : BUGS[name];
  if (name !== undefined && !bug) throw new Error(`no planted bug is called ${name}`);
  if (bug?.hook !== hook) return undefined;
  return (source: string) => {
    if (source.split(bug.fixed).length !== 2) throw new Error(`${name} no longer matches ${hook}.ts`);
    return source.replace(bug.fixed, bug.broken);
  };
}

const noop = () => {};
const ref = <T>(current: T) => ({ current });
const turns = async (count: number) => {
  for (let turn = 0; turn < count; turn += 1) await new Promise((resolve) => setImmediate(resolve));
};
const RealDate = Date;
const realRandomValues = crypto.getRandomValues;
let loads = 0;

type SaveOptions = { intentionalSeek?: boolean; intentionalRegression?: boolean; seenFinishedMark?: number };
type Recording = NonNullable<Progress["recording"]>;
type ForkBase = { revision: string; seek?: { branchId: string; sequence: number; editId?: string } };
type Stored = Progress & { recording?: Recording & { forkBase?: ForkBase }; finishedMarkedAt?: number };

/** ProgressRecording::observed */
const observed = (incoming: Recording, branch: string, sequence: number, edit?: string) =>
  incoming.sequence > sequence && (incoming.branchId === branch || (!!edit && incoming.parentEditId === edit)
    || (incoming.priorBranches?.[branch] ?? -1) >= sequence);

/**
 * decide_progress_checkpoint in apps/server/src/progress.rs. Returns the
 * stored copy, or null when the server keeps the one it has.
 */
function decide(stored: Stored, progress: Progress, options: SaveOptions, now: number): Stored | null {
  const incoming = progress.recording;
  const prior = incoming && stored.recording?.id === incoming.id ? stored.recording : undefined;
  const intentional = !!options.intentionalSeek || !!options.intentionalRegression;
  const base = progress.baseUpdatedAt;
  const newer = !!prior && incoming!.sequence > prior.sequence;
  const descendant = newer && (!prior.branchId || observed(incoming!, prior.branchId, prior.sequence, prior.editId));
  let forwardFork = false;
  if (!intentional && !descendant && prior && !prior.deliberate && prior.editId && incoming!.editId
    && incoming!.editId !== prior.editId) {
    const siblings = incoming!.sequence === prior.sequence && !!prior.parentEditId
      && incoming!.parentEditId === prior.parentEditId;
    const floor = prior.forkBase;
    const competing = !!prior.branchId && !!incoming!.branchId && prior.branchId !== incoming!.branchId && !!floor
      && ((!!floor.seek && observed(incoming!, floor.seek.branchId, floor.seek.sequence, floor.seek.editId))
        || (base !== undefined && Number(floor.revision) <= Number(base) && Number(base) <= Number(stored.updatedAt)));
    forwardFork = siblings || competing;
  }
  const continues = descendant || forwardFork;
  if (prior && !newer && !forwardFork) return null;
  if (base !== undefined && base !== stored.updatedAt && !continues) return null;
  if (newer && !continues && base === undefined) return null;
  if (!intentional && progress.bookPositionSeconds + 2 < stored.bookPositionSeconds) return null;
  if (!options.intentionalRegression && progress.bookPositionSeconds < 60
    && stored.bookPositionSeconds - progress.bookPositionSeconds > 300) return null;
  if (forwardFork && progress.bookPositionSeconds <= stored.bookPositionSeconds) return null;
  const updatedAt = String(Math.max(now, Number(stored.updatedAt) + 1));
  const baseAt = (recording: Recording, revision: string, deliberate: boolean): ForkBase => ({ revision,
    seek: deliberate && recording.branchId
      ? { branchId: recording.branchId, sequence: recording.sequence, editId: recording.editId } : undefined });
  const recording = incoming && { ...incoming, priorBranches: undefined, deliberate: !!incoming.editId && intentional,
    forkBase: !incoming.branchId ? undefined
      : intentional ? baseAt(incoming, updatedAt, true)
      : prior?.forkBase ?? (prior ? baseAt(prior, stored.updatedAt, !!prior.deliberate) : { revision: stored.updatedAt }) };
  // carried_finished_override, for a seek may_clear_finished_mark lets through.
  const restarts = options.intentionalSeek && progress.bookPositionSeconds < 60 && stored.finishedOverride === true
    && options.seenFinishedMark === (stored.finishedMarkedAt ?? 1);
  return { ...stored, ...(restarts ? { finishedOverride: undefined, finishedMarkedAt: undefined } : {}),
    positionSeconds: progress.positionSeconds, bookPositionSeconds: progress.bookPositionSeconds,
    recording, updatedAt };
}

class Phone {
  now = START_MS;
  full: Full = "none";
  online = true;
  // No request has failed since the last time the app caught up with the server.
  settled = true;
  // The phone reopened offline without the app's latest edit, which only
  // memory held, so its own edits do not follow that one.
  chainLost = false;
  // The marks each seek back to the start was made under. No other may be cleared.
  restartedMarks = new Set<number | undefined>();
  finishLost = false;
  bug: string | undefined;
  values = new Map<string, string>();
  cached: Progress | null = null;
  audio = { currentTime: 1000, duration: BOOK_SECONDS, paused: true };
  native: CarPlaybackSession[] = [];
  // The edits that recorded the phone's latest choice, and whether anything took one.
  phoneEdits = new Set<string | undefined>();
  phoneKept = false;
  books: any[];
  server: Stored;
  slots = new Map<string, unknown[]>();
  rendering = "";
  slot = 0;
  effects: Array<() => unknown> = [];
  // The car closes the phone's session; opening the book again restores it.
  open = true;
  cancelRestore: () => void = noop;
  restored: () => void = noop;
  options: Record<string, any>;
  hooks: { sync: (options: any) => any; car: (options: any) => any; restore: (options: any) => any; library: (options: any) => any };
  reliability: typeof import("../../src/reliability.ts");
  // One listener: their actions on a device happen one after another.
  phoneBusy: Promise<unknown> = Promise.resolve();
  carBusy: Promise<unknown> = Promise.resolve();
  retryTimer: (() => void) | null = null;
  retrying: Promise<void> | null = null;
  stopRetry: () => void = noop;
  retry = createProgressRetry({
    addEventListener: noop, removeEventListener: noop, clearTimeout: () => { this.retryTimer = null; },
    setTimeout: (handler: TimerHandler) => {
      this.retryTimer = handler as () => void;
      if (this.online) void turns(WIRE_TURNS).then(() => this.runRetry());
      return 1;
    }
  }, { visibilityState: "visible", addEventListener: noop, removeEventListener: noop }, () => 0);

  storage = {
    getItem: (key: string) => this.values.get(key) ?? null,
    setItem: (key: string, value: string) => {
      if (this.full !== "none") throw new Error("QuotaExceededError");
      this.values.set(key, value);
    },
    removeItem: (key: string) => { this.values.delete(key); }
  };

  constructor(reliability: Phone["reliability"], bug: string | undefined) {
    this.reliability = reliability;
    this.bug = bug;
    this.server = { bookId: "book", trackId: "track", positionSeconds: 1000, bookPositionSeconds: 1000,
      durationSeconds: BOOK_SECONDS, updatedAt: String(START_MS - 60_000) };
    this.books = [{ id: "book", source: "server", durationSeconds: BOOK_SECONDS,
      tracks: [{ id: "track", durationSeconds: BOOK_SECONDS }], progress: { ...this.server, status: "inProgress" } }];
    const slotted = (initial: () => unknown) => {
      const slots = this.slots.get(this.rendering) ?? [];
      this.slots.set(this.rendering, slots);
      return (slots[this.slot++] ??= initial());
    };
    const dependencies = {
      react: { useEffect: (effect: () => unknown) => { if (this.rendering === "restore") this.effects.push(effect); }, useCallback: (fn: unknown) => fn, useMemo: (fn: () => unknown) => fn(),
        useRef: (initial: unknown) => slotted(() => ({ current: initial })), useState: (initial: unknown) => [initial, noop] },
      "./reliability": reliability, "./progressSeekIntent": seekIntent, "./clips": clips,
      "./nativeAudio": { getNativeAudioRecovery: async () => null },
      "./appStorage": { nativeAudioRecoveryScope: () => "scope", readStoredBookId: () => null,
        withoutCachedBookGains: (books: unknown) => books }, "./carLibrary.ts": carLibrary,
      "./formatting": { trackOffsetSeconds: () => 0 }, "./bookVolume": { BOOK_GAIN_DEFAULT: 1 },
      "./bookCover": { thumbCoverPath: (path: string) => path },
      "./offline": { getCachedProgress: async () => this.cached, warnCacheFailure: () => noop,
        cacheProgress: async (_user: string, progress: Progress) => {
          if (this.full === "all") throw new Error("QuotaExceededError");
          this.cached = progress;
        },
        getCachedLibrary: async () => [], cacheLibrary: async () => {} },
      "./localLibrary": { getDeviceBooks: () => [], getDeviceProgress: () => null, saveDeviceProgress: noop,
        mergeDeviceAndServerBooks: (books: unknown) => books },
      "./api": { getServerStorageKey: () => "server",
        getBooks: () => this.fetchBooks(), getLibationBooks: async () => [], isNetworkError: () => true,
        isServerBusyError: () => false, isServerNotReadyError: () => false,
        getFreshProgress: () => this.fetchProgress(), getProgress: () => this.fetchProgress(),
        saveProgress: (_book: string, progress: Progress, options: any) => this.save(progress, options) },
      "./carPlay": { supportsCarPlay: () => true, setCarPlaybackOwner: noop,
        getCarPlayState: async () => ({ carOwnedBookId: null, sessions: this.native.map((entry) => ({ ...entry })) }),
        acknowledgeCarSessions: async (sessions: CarPlaybackSession[]) => {
          for (const { bookId, updatedAt } of sessions) {
            this.native = this.native.filter((entry) => entry.bookId !== bookId || entry.updatedAt > updatedAt);
          }
        } }
    };
    this.hooks = {
      sync: loadHook("useProgressSync", dependencies, "useProgressSync", plant(bug, "useProgressSync")),
      car: loadHook("useCarPlay", dependencies, "useCarPlay", plant(bug, "useCarPlay")),
      restore: loadHook("usePlaybackRestore", dependencies),
      library: loadHook("useLibrary", { ...dependencies, "./startup": { startupDestinationAfterLoad: () => null },
        "./giftDeviceImport": { recoverNativeGiftImport: async () => {} } }, "useLibrary", plant(bug, "useLibrary"))
    };
    this.options = {
      playbackBaselineRef: ref(null), clipPreviewBookIdRef: ref(null), currentUser: { id: "reader" },
      acknowledgedServerPositionRef: ref(new Map()), acknowledgedSeekGenerationRef: ref(new Map()),
      overruledSaveRef: ref(new Map()), playWhenTrackLoads: ref(false), playbackActionVersionRef: ref(0),
      playbackTouchedRef: ref(false), progressMutationVersion: ref(0), restoredProgressBookId: ref("book"),
      resumeAutoplayBookIdRef: ref(null), resumeAutoplayPendingRef: ref(false), resumeReconciliationBookIdRef: ref(null),
      activeTrackIndex: 0, audioRef: ref(this.audio), foregroundAdoptInFlightRef: ref(false),
      intentionalSeekGenerationRef: ref(new Map()), intentionalSeekTargetRef: ref(new Map()), seenFinishedMarkRef: ref(new Map()),
      native: false, nativeAudio: true, nativePlaybackPlayingRef: ref(false),
      nativeForegroundSyncGateRef: ref({ generation: 0, shouldDeferServerAdoption: () => false }),
      pausePlayback: noop, pendingSeekRef: ref(null), playbackSessionVersion: ref(0), playerOnScreen: () => true,
      progressSaveAbortController: ref(null), progressSaveDrainPromiseRef: ref(null), queuedProgressSaves: ref(new Map()),
      setBooks: (next: any) => { this.books = typeof next === "function" ? next(this.books) : next; },
      setPendingSeek: (seek: { positionSeconds: number } | null) => { if (seek) this.audio.currentTime = seek.positionSeconds; },
      setCurrentTrackId: noop, setDuration: noop, setPosition: noop, setIsPlaying: noop, setNativePlayerSheet: noop,
      setNativePlayerView: noop, setNativeTab: noop, setPlaybackBookId: noop, showMediaClock: noop,
      wantsAutoplayRef: ref(false), libraryProgressReplaysRef: ref(new Map()), explicitSessionStartBookIdRef: ref(null),
      playCancelGenerationRef: ref(0), playbackBookKey: "book", scheduleStartupReveal: noop, setRestoredPlaybackBookId: noop,
      startupProgressAppliedRef: ref(false), startupViewReadyRef: ref(true), downloadedBookIds: new Set(), bookGains: {},
      initialLibraryHydrated: ref(true), isOperaLibre: false, libraryRequestGenerationRef: ref(0),
      libraryRetryTimerRef: ref(null), loadBooksRef: ref(noop), localMode: false, nativeAudioRef: ref(true),
      onServerReachable: noop, reconcileServerBookGains: noop, setError: noop, setIsLoading: noop, setIsOffline: noop,
      setLibationBooks: noop, setLibationBooksLoaded: noop, setSelectedBookId: noop, setStartupViewReady: noop,
      startupNavigationResolved: ref(true), startupNavigationOverridden: ref(false), progressRetry: this.retry
    };
    this.stopRetry = this.startRetry();
  }

  startRetry() {
    return this.retry.start((save: WaitingProgressSave, ordered: boolean) => {
      const sent: Promise<void> = this.render().sync.foregroundProgressActionsRef.current.resendProgress(save, ordered);
      this.retrying = sent.finally(() => { this.retrying = null; });
      return this.retrying;
    }, async () => {
      await this.wire();
      return true;
    });
  }

  /** The retry's timer. Offline tries would only fail, so it waits for the connection. */
  runRetry() {
    const run = this.online ? this.retryTimer : null;
    if (!run) return;
    this.retryTimer = null;
    run();
  }

  /** One way over the network; a dropped connection loses whatever is on the wire. */
  async wire() {
    await turns(WIRE_TURNS);
    if (this.online) return;
    this.settled = false;
    throw new TypeError("Failed to fetch");
  }

  async fetchProgress() {
    await this.wire();
    const copy = { ...this.server };
    await this.wire();
    return copy;
  }

  async fetchBooks() {
    const { recording: _recording, ...progress } = await this.fetchProgress();
    return [{ ...this.books[0], progress: { ...progress, status: progress.finishedOverride ? "finished" : "inProgress" } }];
  }

  async save(progress: Progress, options: SaveOptions) {
    // What saveOperaLibreProgress in api.ts puts in the request.
    const flags: SaveOptions = this.bug === LATE_SEEK_BUG ? options : seekIntent.progressSeekFlags(progress.bookPositionSeconds, options);
    await this.wire();
    const mark = this.server.finishedOverride ? this.server.finishedMarkedAt : undefined;
    const anyMark = this.bug === LATE_SEEK_BUG || (this.bug === OTHER_MARK_BUG && flags.seenFinishedMark);
    const saved = decide(this.server, progress, anyMark ? { ...flags, seenFinishedMark: mark } : flags, this.now);
    if (saved && mark && !saved.finishedOverride && !this.restartedMarks.has(mark)) this.finishLost = true;
    if (saved) {
      this.server = saved;
      if (this.phoneEdits.has(progress.recording?.editId)) {
        this.chainLost = false;
        this.phoneKept = true;
      }
    }
    // Like the server, a repeat of the save it already holds counts as accepted.
    const { recording: stored, trackId, bookPositionSeconds } = this.server;
    const repeat = !!stored && stored.id === progress.recording?.id && stored.sequence === progress.recording.sequence
      && stored.editId === progress.recording.editId && trackId === progress.trackId
      && bookPositionSeconds === progress.bookPositionSeconds;
    const reply = { ...this.server, accepted: saved !== null || repeat };
    await this.wire();
    return reply;
  }

  /** One React render: the hooks see the shelf as it is now. */
  render() {
    const book = this.books[0];
    Object.assign(this.options, { books: this.books, booksRef: { current: this.books }, playbackBook: this.open ? book : null,
      currentTrack: this.open ? book.tracks[0] : null, position: this.audio.currentTime });
    const run = (name: "sync" | "car" | "restore" | "library") => {
      this.rendering = name;
      this.slot = 0;
      return this.hooks[name](this.options);
    };
    const sync = run("sync");
    this.options.flushProgressSaveQueue = sync.flushProgressSaveQueue;
    this.options.updateBookProgress = sync.updateBookProgress;
    this.options.previousCheckpoint = sync.previousCheckpoint;
    this.options.storeCanonicalServerProgress = sync.storeCanonicalServerProgress;
    this.options.writeCheckpoint = sync.writeCheckpoint;
    this.options.progressScope = sync.progressScope;
    this.options.retryProgress = sync.retryProgress;
    return { sync, car: run("car"), restore: () => run("restore"), library: () => run("library") };
  }

  journal() { return this.reliability.readProgressCheckpoint(this.storage, "server", "reader", "book"); }

  async perform(action: Act): Promise<Reply> {
    if (action.op === "storage") {
      await turns(action.turns);
      this.full = action.full;
      return { chose: null, car: false, kept: true };
    }
    if (action.op === "connection") {
      await turns(action.turns);
      this.online = action.online;
      if (this.online) {
        if (action.sender === "shelf") {
          this.stopRetry();
          this.stopRetry = this.startRetry();
        }
        this.runRetry();
        await Promise.all([this.phoneBusy, this.carBusy]);
        await this.catchUp(action.sender !== "retry");
      }
      return { chose: null, car: false, kept: true };
    }
    if (action.op === "mark") {
      // decide_completion_write without a position: the revision and recording stay.
      this.now += 1000;
      this.server = { ...this.server, finishedOverride: action.finished,
        finishedMarkedAt: action.finished ? Math.max(this.now, Number(this.server.updatedAt) + 1) : undefined };
      return { chose: null, car: false, kept: true };
    }
    if (action.op === "foreground") {
      await this.render().car.adoptCarPlaybackState();
      return { chose: null, car: false, kept: true };
    }
    const car = action.op === "carSeek";
    const previous = car ? this.carBusy : this.phoneBusy;
    const mine = previous.then(() => car ? this.seekInCar(action.to) : this.playOnPhone(action));
    if (car) this.carBusy = mine; else this.phoneBusy = mine;
    const chose = await mine;
    // Offline with every store full, the phone has nowhere to keep a position.
    const kept = car || this.phoneKept;
    return { chose, car, kept };
  }

  /** The server answering again: CarPlay's sessions are read again, and the shelf reloads if it should. */
  async catchUp(shelf: boolean) {
    this.settled = true;
    const { car, library } = this.render();
    await Promise.all([shelf ? library().loadBooks() : undefined, car.adoptCarPlaybackState()]);
    while (this.online && (this.retryTimer || this.retrying)) await turns(1);
    await Promise.all(this.options.libraryProgressReplaysRef.current.values());
    await this.options.progressSaveDrainPromiseRef.current;
  }

  async reopen() {
    this.open = true;
    const restored = new Promise<void>((resolve) => { this.restored = resolve; });
    this.render().restore();
    this.cancelRestore = this.effects.splice(0)[0]!() as () => void;
    await restored;
  }

  async playOnPhone(action: Exclude<Act, { op: "carSeek" | "storage" | "connection" | "foreground" | "mark" }>) {
    if (!this.open) {
      await this.reopen();
      const latest = this.render().sync.previousCheckpoint("book")?.recording?.editId;
      const resumed = this.options.playbackBaselineRef.current?.recording?.editId;
      if (!this.online && latest && latest !== resumed) this.chainLost = true;
    } else await this.render().sync.foregroundProgressActionsRef.current.adoptNewerServerProgress();
    // The car took the player before this could start.
    if (!this.open) return null;
    this.now += 1000;
    const o = this.options;
    o.playbackTouchedRef.current = true;
    o.playbackActionVersionRef.current += 1;
    if (action.op === "phoneSeek") {
      // What markPlaybackTouched does.
      const mark = this.reliability.finishedMark(this.books[0].progress);
      o.seenFinishedMarkRef.current.set("book", mark);
      if (action.to < 60) this.restartedMarks.add(mark);
      seekIntent.recordProgressSeekIntent(this.storage, "server", "reader", "book", action.to, this.now, mark);
      o.intentionalSeekGenerationRef.current.set("book", (o.intentionalSeekGenerationRef.current.get("book") ?? 0) + 1);
      o.intentionalSeekTargetRef.current.set("book", action.to);
      this.audio.currentTime = action.to;
    } else {
      this.now += action.seconds * 1000;
      this.audio.currentTime += action.seconds;
    }
    const chose = this.audio.currentTime;
    this.phoneEdits.clear();
    this.phoneKept = false;
    for (const playing of [true, false]) {
      o.nativePlaybackPlayingRef.current = playing;
      const saving = this.render().sync.persistProgress();
      const edit = o.playbackBaselineRef.current?.recording?.editId;
      this.phoneEdits.add(edit);
      // Both stores are written before the request goes out.
      this.phoneKept ||= !!edit && [this.journal(), this.cached].some((copy) => copy?.recording?.editId === edit);
      await saving;
    }
    return chose;
  }

  async seekInCar(to: number) {
    const { serverRevisionFromSummary } = this.reliability;
    // What MainApp's playbackStarted handler does.
    const { sync } = this.render();
    void sync.persistProgress();
    sync.clearPlaybackSession();
    this.cancelRestore();
    this.open = false;
    this.now += 1000;
    // CarPlayCoordinator marks every seek the driver makes, forward ones too.
    this.native = [{ bookId: "book", trackId: "track", positionSeconds: to, bookPositionSeconds: to,
      durationSeconds: BOOK_SECONDS, finished: false, intentionalRegression: true,
      baseUpdatedAt: serverRevisionFromSummary(this.books[0].progress), updatedAt: this.now }];
    await this.render().car.adoptCarPlaybackState();
    return to;
  }
}

const phoneHost = host<Phone, Act, Reply, Snap>({
  async open(ctx) {
    // A page of its own: the module holds the tab's writer identity.
    const reliability = await import(`../../src/reliability.ts?page=${loads++}`) as Phone["reliability"];
    const phone = new Phone(reliability, ctx.bug);
    let state = Number(ctx.seed & 0xffffffffn) || 1;
    crypto.getRandomValues = ((array: any) => {
      for (let i = 0; i < array.length; i += 1) {
        state = Math.imul(state ^ (state >>> 15), 0x2c1b3c6d) + 0x9e3779b9 | 0;
        array[i] = state >>> 8;
      }
      return array;
    }) as typeof crypto.getRandomValues;
    class PhoneDate extends RealDate {
      constructor(...args: any[]) { if (args.length === 0) super(phone.now); else super(...(args as [any])); }
      static now() { return phone.now; }
    }
    Object.assign(globalThis, { window: { localStorage: phone.storage,
      // Restore releases its gate on a zero timer once it has finished.
      setTimeout(callback: () => void, delay: number) {
        callback();
        if (delay === 0) phone.restored();
        return 1;
      } }, document: { visibilityState: "visible" }, Date: PhoneDate });
    return phone;
  },
  act: (phone, action) => phone.perform(action),
  observe: (phone) => ({ server: phone.server.bookPositionSeconds, player: phone.audio.currentTime,
    journal: phone.journal()?.bookPositionSeconds ?? null, full: phone.full,
    online: phone.online, settled: phone.settled,
    chainLost: phone.chainLost, finished: phone.server.finishedOverride === true, finishLost: phone.finishLost }),
  close() {
    crypto.getRandomValues = realRandomValues;
    Object.assign(globalThis, { Date: RealDate });
  }
});

export default test<Act, State, { phone: typeof phoneHost }>({
  id: "progress-phone-and-car",
  description: "The position chosen last, on the phone or in the car, is the one the server keeps, and so is a newer finished mark",
  maxSteps: 10,
  concurrency: 2,
  bug: DEFAULT_BUG,
  hosts: { phone: phoneHost },
  state: () => ({ step: 0, phone: { chose: 1000, car: false, kept: true } }),
  choices(w): Choice<Act>[] {
    const { full, online, settled, finished } = w.snapshots.phone;
    const reconnect = !online || !settled;
    return [
      choice<Act>({ op: "listen", seconds: 10 }, 6),
      choice<Act>({ op: "phoneSeek", to: 5 }, 2),
      choice<Act>({ op: "phoneSeek", to: 500 }, 2),
      choice<Act>({ op: "phoneSeek", to: 2000 }, 2),
      choice<Act>({ op: "carSeek", to: 800 }, 2),
      choice<Act>({ op: "carSeek", to: 3000 }, 2),
      choice<Act>({ op: "foreground" }, 2),
      choice<Act>({ op: "mark", finished: !finished }, 3),
      ...(["none", "local", "all"] as const).filter((next) => next !== full).flatMap((next) =>
        [0, 1, 2].map((wait) => choice<Act>({ op: "storage", full: next, turns: wait }))),
      ...[0, 1, 2].flatMap((wait) => reconnect
        ? SENDERS.map((sender) => choice<Act>({ op: "connection", online: true, sender, turns: wait }))
        : [choice<Act>({ op: "connection", online: false, turns: wait }, 1)])
    ];
  },
  act(w, action) { w.hosts.phone.send(action); },
  reply(w, _sent, reply) {
    const choice = reply as Reply;
    if (choice.chose === null) return;
    if (w.state.step !== w.step) Object.assign(w.state, { step: w.step, phone: undefined, car: undefined });
    w.state[choice.car ? "car" : "phone"] = choice;
  },
  check(w) {
    const { server, online, settled, chainLost, finishLost } = w.snapshots.phone;
    assert(!finishLost, "finish-kept", "another device's finished mark was cleared by a seek made before it was known");
    // The phone and the car can overlap, so either one's last choice may be the later.
    const last = [w.state.phone, w.state.car].filter((choice) => choice !== undefined);
    if (!online || !settled || last.some((choice) => !choice.kept)) return;
    const saved = last.some((choice) => choice.chose === server);
    if (!saved) {
      // Restore reads the stores, not the edit the app still has in memory. Once
      // the server has that edit, it refuses the phone's.
      if (chainLost) knownBug("offline-reopen-ignores-the-car-save-only-memory-holds");
    }
    assert(saved, w.state.car ? "car-choice-saved" : "phone-choice-saved",
      `the server is at ${server} s, and the last choice was ${last.map((choice) => choice.chose).join(" or ")} s`);
  }
});
