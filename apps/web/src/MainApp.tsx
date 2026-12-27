import { readBookPreviewsEnabled, readContinueReadingAutoplay, readRemoveFinishedDownloads, writeBookPreviewsEnabled, writeContinueReadingAutoplay, writeRemoveFinishedDownloads } from "./playbackPreferences";
import { useDeviceFold } from "./deviceFold";
import { progressSeekOptions, progressSeekStorage, readProgressSeekIntent } from "./progressSeekIntent";
import { createPlaybackTransitions, playbackReportPosition } from "./playbackReporting";
import { serverCapabilities } from "./serverCapabilities";
import { Capacitor } from "@capacitor/core";
import { fullShelfMustYield, spreadTab, type StoreSettingsTarget } from "./nativeTabs";
import { PanelLeftOpen } from "lucide-react";
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState
} from "react";
import {
  adoptedProgressBaseline,
  freshestProgress,
  isSuspectProgressReset,
  progressFromBookSummary,
  readProgressCheckpoint,
  resolveProgressLocation
} from "./reliability";
import {
  BOOK_GAIN_DEFAULT,
  createBookGainSync,
  bookGainFromDb,
  mergeServerBookGains,
  normalizeBookGain
} from "./bookVolume";
import { type BookVolumeState, createKeyedQueue, withAutoVolume } from "./autoVolume";
import { PlaybackGainChain, streamCanBeBoosted, webAudioBoostSupported } from "./playbackGain";
import { STREAM_LOAD_FAILED, streamFailureMessage } from "./streamFailure";
import {
  browserPlaysFragmentedStreams, fragmentedStreamPath, isFragmentedStream, lostListeningPlace, placeAskedFor, placeReached, trackSuitsFragmentedStream, trustedMediaClock
} from "./fragmentedStream";
import { useQuickStartAllowed } from "./quickStart";
import { displayBookDescription, enrichBooksFromLibation } from "./bookMetadata";
import { buildChapterSegments, chapterAtBookPosition } from "./chapters";
import {
  getMe,
  getServerStorageKey,
  getServerType,
  playbackReportingSession,
  getStoredMediaToken,
  isLocalMode,
  mediaUrl,
  setBookAutoVolume,
  setBookVolume,
  getAuthStatus
} from "./api";
import { readingQueueKey } from "./readingQueue";
import { useReadingQueue } from "./useReadingQueue";
import {
  cacheLibrary,
  getActiveBookBackgroundDownloads
} from "./offline";
import { haptic } from "./native";
import { useStartupNavigation } from "./useStartupNavigation";
import {
  isIPadNavigator,
  isRotationLockAvailable
} from "./rotationLock";
import {
  releaseNativeAudioSession,
  usesNativeAudioPlayer,
  type NativeAudioQueueTrack
} from "./nativeAudio";
import { NativeForegroundSyncGate } from "./nativeAudioState";
import { createForegroundProgressSync } from "./foregroundProgressSync";
import {
  watchWidgetResume,
  setCarPlaybackOwner
} from "./carPlay";
import { isDemoMode } from "./demo";
import {
  nativeQueueEntryUrl,
  nativeQueueIdentityAfterRestore,
  nativeQueueIsReady
} from "./offlinePlayback";
import { WrappedLaunchGate } from "./WrappedLaunchGate";
import { useBookPauseHandler } from "./immersiveOverlay";
import type { GameName } from "./GameRoom";
import { readGamesEnabled } from "./gamePreferences";
import type {
  AuthUser,
  Book,
  LibationBook,
  Progress,
  Track
} from "./types";
import {
  readStoredBookGains,
  CONNECT_PROMPT_DISMISSED_KEY,
  readStoredBookId,
  readStoredSpeed,
  readStoredValue,
  unsyncedBookGainStore,
  writeStoredBookGains,
  writeStoredBookId,
  writeStoredValue
} from "./appStorage";
import { useWideSpreadWindow } from "./useOrientation";
import { containModalFocus } from "./modalFocus";
import { type LibrarySource } from "./shelfSort";
import { useShelfBooks } from "./shelfBooks";
import {
  currentTrackIndex,
  durationFromTracks,
  trackOffsetSeconds
} from "./formatting";
import { listeningSeconds } from "./playbackSpeed";
import { usePullToRefresh } from "./usePullToRefresh";
import type { NativePlayerSheet } from "./PlayerSheets";
import { clipPreviewFlag, type Clip } from "./clips";
import { CompletionConfirmationDialog, SyncConfirmationDialog, UnplayedConfirmationDialog, type DeviceNotice } from "./ConfirmDialogs";
import { type DeviceDownloadActivity } from "./SettingsCards";
import { useServerAliases } from "./useServerAliases";
import { useFinishFeed } from "./useFinishFeed";
import { useDisplaySettings } from "./useDisplaySettings";
import { useReaderPreferences } from "./useReaderPreferences";
import { useUploads } from "./useUploads";
import { useMetadataEditor } from "./useMetadataEditor";
import { useChapterEndSleep, useSleepTimer } from "./useSleepTimer";
import { useShelf } from "./useShelf";
import { usePurchases } from "./usePurchases";
import { useCarPlay } from "./useCarPlay";
import type { LibraryProgressReplay, PendingSeek, QueuedProgressSave } from "./playbackTypes";
import { useReadalong } from "./useReadalong";
import { useOfflineDownloads } from "./useOfflineDownloads";
import { useBookCompletion } from "./useBookCompletion";
import { useClips } from "./useClips";
import { useMediaSession } from "./useMediaSession";
import { useStartupReveal } from "./useStartupReveal";
import { NativeLaunchCover } from "./LaunchCover";
import { useNativeChrome } from "./useNativeChrome";
import { renderUserMenu } from "./UserMenu";
import { markDuoTabArrival } from "./shelfTransition";
import { SheetPresence } from "./SheetPresence";
import { describeSyncJob } from "./syncJobProgress";
import { renderCompanionTabs, renderEpubReader, renderReadalongPanel, renderReaderSyncActions, renderReaderSyncMessages } from "./ReaderPanel";
import { AgentAccessDialog } from "./AgentAccess";
import { MiniPlayer } from "./MiniPlayer";
import { playerOnScreen, usePopOutPlayer, type PopOutControl } from "./usePopOutPlayer";
import { DeskView, useDeskView } from "./DeskView";
import { PlayerPane } from "./PlayerPane";
import { LibraryPane } from "./LibraryPane";
import { SpineTabBar } from "./SpineTabBar";
import { usePlayerNavigation } from "./usePlayerNavigation";
import { useProgressSync } from "./useProgressSync";
import { type PlaybackControls, usePlaybackControls } from "./usePlaybackControls";

const BookDetailsSheet = lazy(() => import("./PlayerSheets").then((m) => ({ default: m.BookDetailsSheet })));
const ChapterSheet = lazy(() => import("./PlayerSheets").then((m) => ({ default: m.ChapterSheet })));
const SleepTimerSheet = lazy(() => import("./PlayerSheets").then((m) => ({ default: m.SleepTimerSheet })));
const SpeedSheet = lazy(() => import("./PlayerSheets").then((m) => ({ default: m.SpeedSheet })));
const ClipsSheet = lazy(() => import("./ClipsSheet").then((m) => ({ default: m.ClipsSheet })));
const PopOutPlayer = lazy(() => import("./PopOutPlayer").then((m) => ({ default: m.PopOutPlayer })));
const FinishedBookPrompt = lazy(() => import("./FinishedBookPrompt").then((m) => ({ default: m.FinishedBookPrompt })));
const AdminPanel = lazy(() => import("./Admin").then((m) => ({ default: m.AdminPanel })));
const ProfilePage = lazy(() => import("./Profile").then((m) => ({ default: m.ProfilePage })));
const GamesPage = lazy(() => import("./GameRoom").then((m) => ({ default: m.GamesPage })));
const SettingsPage = lazy(() => import("./SettingsPage").then((m) => ({ default: m.SettingsPage })));
const AudiobookUploadDialog = lazy(() => import("./UploadDialogs").then((m) => ({ default: m.AudiobookUploadDialog })));
const EbookUploadDialog = lazy(() => import("./UploadDialogs").then((m) => ({ default: m.EbookUploadDialog })));
const MetadataEditorDialog = lazy(() => import("./MetadataEditorDialog").then((m) => ({ default: m.MetadataEditorDialog })));
// Audible account management needs the server and opens only from the store
// and settings, so the shelf does not wait for it.
const AudibleManagement = lazy(() => import("./AudibleManagement").then((m) => ({ default: m.AudibleManagement })));
import { DeferredView, LazyViewBoundary } from "./LazyViewBoundary";
import { useLibrary } from "./useLibrary";
import { useLibraryRefresh } from "./useLibraryRefresh";
import { useNowPlaying } from "./useNowPlaying";
import { useAudioElement } from "./useAudioElement";
import { usePlaybackRestore } from "./usePlaybackRestore";
import { useAudioSource } from "./useAudioSource";
import { listeningEvents, setListeningEventsEnabled } from "./listeningEvents";

// How long a Play still waiting on the stream shows as loading.
const PLAY_PENDING_LIMIT_MS = 45_000;
const SHELF_EXPANDED_STORAGE_KEY = "operalibre.shelfExpanded";
// Matches the popup's fade-out in the stylesheet.
const SHELF_BOOK_FADE_OUT_MS = 160;


export function MainApp({
  currentUser,
  onCurrentUserChanged,
  onLogout,
  onConnectServer,
  onServerReachable
}: {
  currentUser: AuthUser;
  onCurrentUserChanged: (user: AuthUser) => void;
  onServerReachable: () => void;
  onLogout: () => void | Promise<void>;
  onConnectServer: () => void;
}) {
  const isOperaLibre = getServerType() === "operalibre";
  const demoMode = isDemoMode();
  const localMode = isLocalMode();
  const capabilities = serverCapabilities(getServerType(), currentUser, { local: localMode, demo: demoMode });
  const native = Capacitor.isNativePlatform();
  const ios = native && document.documentElement.classList.contains("platform-ios");
  const ipad = ios && isIPadNavigator(window.navigator);
  // Shared reading is an OperaLibre-server feature: Jellyfin keeps its own user
  // data, and demo/local libraries have no other listeners to compare against.
  const sharedProgressAvailable = capabilities.sharedActivity;
  const rotationLockAvailable = isRotationLockAvailable();
  const { nativeTab, setNativeTab, setStartupTab, startupNavigationOverridden } = useStartupNavigation();
  const playbackFold = useDeviceFold();
  const [gamesEnabled, setGamesEnabled] = useState(readGamesEnabled);
  const readerPreferences = useReaderPreferences();
  const {
    followSyncEnabled,
    readalongEnabled
  } = readerPreferences;
  const [continueReadingAutoplay, setContinueReadingAutoplay] = useState(readContinueReadingAutoplay);
  function toggleContinueReadingAutoplay() {
    const enabled = !continueReadingAutoplay;
    setContinueReadingAutoplay(enabled);
    writeContinueReadingAutoplay(enabled);
  }
  const [removeFinishedDownloads, setRemoveFinishedDownloads] = useState(readRemoveFinishedDownloads);
  function toggleRemoveFinishedDownloads() {
    const enabled = !removeFinishedDownloads;
    setRemoveFinishedDownloads(enabled);
    writeRemoveFinishedDownloads(enabled);
  }
  // Completion runs from playback callbacks that can outlive a render, so
  // the finished-book handler reads the current setting and remover.
  const finishedDownloadRemovalRef = useRef<((book: Book) => Promise<void>) | null>(null);
  const removeFinishedDownloadsRef = useRef(removeFinishedDownloads);
  removeFinishedDownloadsRef.current = removeFinishedDownloads;
  const [bookPreviewsEnabled, setBookPreviewsEnabled] = useState(readBookPreviewsEnabled);
  function toggleBookPreviewsEnabled() {
    const enabled = !bookPreviewsEnabled;
    setBookPreviewsEnabled(enabled);
    writeBookPreviewsEnabled(enabled);
    if (!enabled) setPreviewBook(null);
  }

  const displaySettings = useDisplaySettings({
    ios
  });
  const {
    appearanceMode,
  } = displaySettings;
  const serverAliasesState = useServerAliases();
  const [connectPromptDismissed, setConnectPromptDismissed] = useState(
    () => readStoredValue(CONNECT_PROMPT_DISMISSED_KEY) === "true"
  );

  useEffect(() => {
    if (demoMode || localMode) {
      return;
    }
    let cancelled = false;
    let lastRefreshAt = 0;
    const refreshCurrentUser = (minGapMs = 0) => {
      if (document.hidden) return;
      const now = Date.now();
      if (minGapMs > 0 && now - lastRefreshAt < minGapMs) return;
      lastRefreshAt = now;
      void getMe()
        .then((user) => {
          if (!cancelled) onCurrentUserChanged(user);
        })
        .catch(() => undefined);
    };
    const onForeground = () => refreshCurrentUser(10_000);
    const timer = window.setInterval(() => refreshCurrentUser(), 60_000);
    window.addEventListener("focus", onForeground);
    document.addEventListener("visibilitychange", onForeground);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
      window.removeEventListener("focus", onForeground);
      document.removeEventListener("visibilitychange", onForeground);
    };
  }, [demoMode, localMode, onCurrentUserChanged]);
  const finishFeedState = useFinishFeed({
    capabilities,
    currentUser
  });
  const [nativePlayerView, setNativePlayerView] = useState<"now" | "details" | "chapters">("now");
  const [storeSettingsTarget, setStoreSettingsTarget] = useState<StoreSettingsTarget | null>(null);
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const shellRef = useRef<HTMLElement | null>(null);
  const miniPlayerRef = useRef<HTMLElement | null>(null);
  const playerPaneRef = useRef<HTMLElement | null>(null);
  const libraryPaneRef = useRef<HTMLElement | null>(null);
  const bookDetailsSwipeStartRef = useRef<{ clientX: number; clientY: number } | null>(null);
  const saveStartedAt = useRef(0);
  const playWhenTrackLoads = useRef(false);
  const progressSaveDrainPromiseRef = useRef<Promise<void> | null>(null);
  const libraryProgressReplaysRef = useRef(new Map<string, Promise<LibraryProgressReplay>>());
  const progressSaveAbortController = useRef<AbortController | null>(null);
  const queuedProgressSaves = useRef<Map<string, QueuedProgressSave>>(new Map());
  const progressMutationVersion = useRef(0);
  // Unlike playbackTouchedRef, this advances only for an actual listener
  // action. Shelf Resume starts playback optimistically while reconciliation
  // is still running, and that automatic start must not make a fresher server
  // reply look stale.
  const playbackActionVersionRef = useRef(0);
  const playbackBaselineRef = useRef<Progress | null>(null);
  const restoredProgressBookId = useRef<string | null>(null);
  // Tearing a session down (completion, reset) is not a progress mutation and
  // not a listener action, so neither version above moves. Foreground adoption
  // still has to notice: a continuation that lands after the session was
  // cleared would restore the position it just discarded.
  const playbackSessionVersion = useRef(0);
  // Whether the listener moved playback (play, seek, track change) since the
  // current book was restored. Until then no progress is persisted anywhere:
  // re-stamping the restored — or failed-to-restore — position with a fresh
  // timestamp is exactly how an idle device erases real progress recorded on
  // another one.
  const playbackTouchedRef = useRef(false);
  // Deliberate seeks are numbered per book and acknowledged only after the
  // corresponding server checkpoint succeeds. This keeps an offline seek
  // intentional without permanently disabling reset protection afterward.
  const intentionalSeekGenerationRef = useRef<Map<string, number>>(new Map());
  const acknowledgedSeekGenerationRef = useRef<Map<string, number>>(new Map());
  // The whole-book position each book's latest deliberate seek aimed at, and
  // the position the server last acknowledged for it. Together they decide
  // whether a seek needs the server's reset guard lifted — a forward tap must
  // not hand that authority to whatever stale clock gets persisted next.
  const intentionalSeekTargetRef = useRef<Map<string, number>>(new Map());
  const acknowledgedServerPositionRef = useRef<Map<string, number>>(new Map());
  // Set by startPlayback for an automatic Shelf-Resume start, consumed by the
  // element's `play` event. That event cannot tell an automatic start from a
  // listener's tap, and treating the automatic one as a listener action bumped
  // playbackActionVersionRef — after which the restore effect dropped the
  // /progress reply whenever it landed after loadedmetadata, and the stale
  // optimistic position kept playing.
  const autoResumePlayEventPendingRef = useRef(false);
  const explicitSessionStartBookIdRef = useRef<string | null>(null);
  // A shelf Resume is a request to play the *restored* position. Autoplay is
  // therefore armed by the restore effect rather than by the click, so it can
  // never start the placeholder first track while the real one resolves.
  const resumeAutoplayBookIdRef = useRef<string | null>(null);
  const resumeAutoplayPendingRef = useRef(false);
  const resumeReconciliationBookIdRef = useRef<string | null>(null);
  const foregroundAdoptInFlightRef = useRef(false);
  // Per book, a save the server overruled while the player still sits on it:
  // its healed checkpoint already matches the server, so adoption measures
  // against this instead. Any newer local checkpoint supersedes it.
  const overruledSaveRef = useRef(new Map<string, Progress>());
  const initialLibraryHydrated = useRef(false);
  const startupNavigationResolved = useRef(false);
  // Hooks called before usePlaybackControls reach its functions through this
  // object, which is filled in once that hook has run in the same render, so
  // they call this render's functions just as they would a declaration above.
  const later = {} as Pick<PlaybackControls, "pausePlayback" | "showMediaClock">;
  // Set with the other latest-function refs once usePlaybackControls has run.
  const pausePlaybackRef = useRef<PlaybackControls["pausePlayback"]>(null!);
  const {
    scheduleStartupReveal,
    setStartupViewReady,
    startupProgressAppliedRef,
    startupViewReady,
    startupViewReadyRef
  } = useStartupReveal({
    native
  });
  // The cover can outlast the restore by the rest of its intro. UIKit's tab
  // bar sits above the page, so it waits for the cover rather than the restore.
  const [launchCoverLifted, setLaunchCoverLifted] = useState(!native);
  const liftLaunchCover = useCallback(() => setLaunchCoverLifted(true), []);

  const [books, setBooks] = useState<Book[]>([]);
  const [selectedBookId, setSelectedBookId] = useState<string | null>(() =>
    readStoredBookId(currentUser.id, "selectedBookId")
  );
  const [playbackBookId, setPlaybackBookId] = useState<string | null>(() =>
    readStoredBookId(currentUser.id, "playbackBookId")
  );
  // Queue construction must wait for the async local/native recovery pass.
  // Otherwise a downloaded first track can reach AVPlayer before the saved
  // chapter does and become the apparent cold-start resume position.
  const [restoredPlaybackBookId, setRestoredPlaybackBookId] = useState<string | null>(null);
  const playbackBookIdRef = useRef(playbackBookId);
  playbackBookIdRef.current = playbackBookId;
  const [currentTrackId, setCurrentTrackId] = useState<string | null>(null);
  const [pendingSeek, setPendingSeekState] = useState<PendingSeek | null>(null);
  // Mirrored in a ref so persistProgress (called from pagehide/visibility
  // listeners holding stale closures) always sees the live value.
  const pendingSeekRef = useRef<PendingSeek | null>(null);
  const clipPreviewBookIdRef = useMemo(
    () => clipPreviewFlag(progressSeekStorage(), () => ({ serverKey: getServerStorageKey(), userId: currentUser.id })),
    [currentUser.id]
  );
  const setPendingSeek = (value: PendingSeek | null) => {
    pendingSeekRef.current = value;
    setPendingSeekState(value);
  };
  const [position, setPosition] = useState(0);
  const [scrubPreview, setScrubPreview] = useState<number | null>(null);
  const [duration, setDuration] = useState(0);
  const [isPlaying, setIsPlaying] = useState(false);
  const [previewBook, setPreviewBook] = useState<Book | null>(null);
  const previewBookRef = useRef<Book | null>(null);
  previewBookRef.current = previewBook;
  // Lock-screen and native controls can resume the main book while a sample is open.
  useEffect(() => { if (isPlaying) setPreviewBook(null); }, [isPlaying]);
  // Play was asked for but no audio is coming out yet — a streamed book can
  // take seconds to buffer. The buttons show it so a tap never looks ignored,
  // and a second tap cancels instead of queueing another start.
  const [preparingTrack, setPreparingTrack] = useState<Track | null>(null);
  // Tracks whose fragmented stream failed play the stored file from then on.
  const [plainStreamTrackIds, setPlainStreamTrackIds] = useState<ReadonlySet<string>>(new Set());
  const fragmentedStreamChoices = useRef(new Map<string, boolean>());
  const quickStartAllowed = useQuickStartAllowed();
  /** The failed source an element still reports events for until the stored file replaces it. */
  const abandonedSourceRef = useRef<string | null>(null);
  const preparingAudio = useRef<HTMLAudioElement | null>(null);
  const prepareAudio = useCallback((audio: HTMLAudioElement | null) => {
    if (!audio) return;
    preparingAudio.current = audio;
    return () => {
      // Promotion and Strict Mode both detach refs on a still-connected
      // element. Preserve the metadata handoff in both cases.
      queueMicrotask(() => {
        if (audio.isConnected) return;
        if (preparingAudio.current === audio) preparingAudio.current = null;
        audio.removeAttribute("src");
        audio.load();
      });
    };
  }, []);
  const [playPending, setPlayPendingState] = useState(false);
  const playPendingRef = useRef(false);
  const playPendingBookIdRef = useRef<string | null>(null);
  const playPendingTimerRef = useRef<number | null>(null);
  // Bumped when a waiting Play is taken back, so a restore still running for
  // a shelf Resume does not start the book the listener just cancelled.
  const playCancelGenerationRef = useRef(0);
  const setPlayPending = (pending: boolean, bookId = playbackBookIdRef.current) => {
    if (playPendingTimerRef.current !== null) {
      window.clearTimeout(playPendingTimerRef.current);
      playPendingTimerRef.current = null;
    }
    // A start that never arrives must not leave the ring spinning for good.
    if (pending) {
      playPendingTimerRef.current = window.setTimeout(
        () => cancelPendingPlayback(audioRef.current),
        PLAY_PENDING_LIMIT_MS
      );
    }
    playPendingRef.current = pending;
    playPendingBookIdRef.current = pending ? bookId : null;
    setPlayPendingState(pending);
  };
  const nativePlaybackPlayingRef = useRef(false);
  const [speed, setSpeed] = useState(readStoredSpeed);
  const [volume, setVolume] = useState(0.9);
  const playbackSettingsRef = useRef({ rate: speed, volume });
  playbackSettingsRef.current = { rate: speed, volume };
  // Per-book gain, keyed by book id. The server holds the copy that follows the
  // listener between devices; this is the local mirror that survives an offline
  // launch and covers backends that have no place to store it.
  const [bookGains, setBookGains] = useState<Record<string, number>>(() =>
    readStoredBookGains(currentUser.id)
  );
  // What this device last wrote for a book, until the server echoes it back.
  // A library payload can be older than the adjustment that raced it — a
  // getBooks() already in flight, or a cached shelf served during a network
  // blip — and the merge below would otherwise undo the listener's change.
  const localGainWritesRef = useRef<Map<string, number>>(new Map());
  // Serializes and coalesces the writes behind the gain slider, which reports
  // every step of a drag, and owns the release of the guard above.
  const gainSyncRef = useRef<ReturnType<typeof createBookGainSync> | null>(null);
  // Orders every volume write for a book, manual or automatic, and counts the
  // listener's changes so only the newest one's answer is applied.
  const volumeQueueRef = useRef(createKeyedQueue());
  const volumeChangesRef = useRef(new Map<string, number>());
  if (!gainSyncRef.current) {
    gainSyncRef.current = createBookGainSync(
      (bookId, gain) => volumeQueueRef.current(bookId, () => setBookVolume(bookId, gain)),
      localGainWritesRef.current,
      unsyncedBookGainStore(currentUser.id)
    );
  }
  // Read by the native player at load time, which happens before the effect
  // that pushes the gain across.
  const playbackGainRef = useRef(BOOK_GAIN_DEFAULT);
  const gainChainRef = useRef<PlaybackGainChain | null>(null);
  const [clipSheetBookId, setClipSheetBookId] = useState<string | null>(null);
  const [clipSheetOpenId, setClipSheetOpenId] = useState<string | null>(null);
  const [pendingClipPreview, setPendingClipPreview] = useState<Clip | null>(null);
  const pendingClipPreviewInlineRef = useRef(false);
  const [nativePlayerSheet, setNativePlayerSheet] = useState<NativePlayerSheet>(null);
  const [isLoading, setIsLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  // Serving the cached library because the server is unreachable; books
  // without a local download can't actually play in this state.
  const [isOffline, setIsOffline] = useState(false);
  const [playbackError, setPlaybackError] = useState<string | null>(null);
  const [librarySource, setLibrarySource] = useState<LibrarySource>("local");
  const lastPurchaseSource = useRef<"audible" | "libro" | "all">("all");
  useEffect(() => {
    if (librarySource !== "local") lastPurchaseSource.current = librarySource;
  }, [librarySource]);
  const [libraryOpen, setLibraryOpen] = useState(false);
  useEffect(() => { setPreviewBook(null); }, [selectedBookId, nativePlayerView, nativeTab, libraryOpen]);
  const [userMenuOpen, setUserMenuOpen] = useState(false);
  const [usersModalOpen, setUsersModalOpen] = useState(false);
  const [agentAccessOpen, setAgentAccessOpen] = useState(false);
  const uploads = useUploads({
    books,
    reconcileServerBookGains,
    setBooks,
    setError,
    setIsOffline,
    setLibrarySource,
    setSelectedBookId
  });
  const {
    chooseDeviceEbookUpload,
    chooseEbookUpload,
    chooseUploadFiles,
    ebookUploadBook,
    ebookUploadBusy,
    ebookUploadError,
    ebookUploadFile,
    setEbookUploadBook,
    setUploadBookName,
    setUploadModalOpen,
    submitAudiobookUpload,
    submitEbookUpload,
    uploadBookName,
    uploadBusy,
    uploadError,
    uploadFiles,
    uploadModalOpen
  } = uploads;
  const [profileOpen, setProfileOpen] = useState(false);
  const [chaptersOpen, setChaptersOpen] = useState(false);
  const [showChapterJumpTop, setShowChapterJumpTop] = useState(false);
  const [descriptionExpanded, setDescriptionExpanded] = useState(false);
  // null while the disk lookup for the current track is in flight; url null
  // means the track is not downloaded and should stream.
  const [offlineSource, setOfflineSource] = useState<{ trackId: string; url: string | null } | null>(null);
  const chaptersListRef = useRef<HTMLDivElement | null>(null);
  const trackListSectionRef = useRef<HTMLElement | null>(null);
  const wantsAutoplayRef = useRef(false);
  const [nativeAudioFailedBook, setNativeAudioFailedBook] = useState<string | null>(null);
  const nativeAudio = usesNativeAudioPlayer() && (playbackBookId === null || nativeAudioFailedBook !== playbackBookId);
  const setNativeAudioFailed = (failed: boolean) => setNativeAudioFailedBook(failed ? playbackBookId : null);
  useEffect(() => {
    if (nativeAudioFailedBook !== null && nativeAudioFailedBook !== playbackBookId) setNativeAudioFailedBook(null);
  }, [nativeAudioFailedBook, playbackBookId]);
  const sleepTimer = useSleepTimer({
    audioRef,
    isPlaying,
    nativeAudio,
    pausePlaybackRef,
    setNativePlayerSheet,
    setPlaybackError
  });
  const {
    configureSleepTimer,
    setSleepAtChapterEnd,
    setSleepCustomDraft,
    setSleepCustomOpen,
    setSleepMinutes,
    setSleepRemaining,
    sleepAtChapterEnd,
    sleepAtChapterEndRef,
    sleepChoices,
    sleepCustomDraft,
    sleepCustomMinutes,
    sleepCustomOpen,
    sleepDeadlineRef,
    sleepMinutes,
    sleepRemaining,
    sleepRemainingRef,
    startCustomSleepTimer
  } = sleepTimer;
  // For long-lived callbacks that must see a fallback to web audio without
  // being recreated by it (recreating loadBooks would reload the library).
  const nativeAudioRef = useRef(nativeAudio);
  nativeAudioRef.current = nativeAudio;
  const nativeAudioQueueRef = useRef<NativeAudioQueueTrack[]>([]);
  const [nativeAudioQueueReadyKey, setNativeAudioQueueReadyKey] = useState<string | null>(null);
  // Native AVPlayer sends its definitive clock only after foregrounding. Keep
  // the server-adoption path behind that handoff, otherwise an older server
  // revision can replace a lock-screen rewind before its native event reaches
  // the resumed WebView.
  const nativeForegroundSyncGateRef = useRef(new NativeForegroundSyncGate());
  const foregroundProgressSyncRef = useRef<ReturnType<typeof createForegroundProgressSync> | null>(null);
  const libraryRequestGenerationRef = useRef(0);
  // A listing refused while the server's startup scan runs is asked for
  // again after its Retry-After; the timer and the latest loader live in
  // refs so a scheduled retry always runs the current one and a fresh load
  // (mount, refresh, sign-in) cancels whatever was pending.
  const libraryRetryTimerRef = useRef<number | null>(null);
  const loadBooksRef = useRef<() => Promise<void>>(async () => undefined);
  // Set once native playback has attached, so the effect that sees the
  // player closed can tell that from the app's first render.
  const nativeAudioAttachedRef = useRef(false);
  const [downloadedBookIds, setDownloadedBookIds] = useState<Set<string>>(new Set());
  const [downloadStatus, setDownloadStatus] = useState<DeviceNotice | null>(null);
  const [completionPendingBookId, setCompletionPendingBookId] = useState<string | null>(null);
  const [completionError, setCompletionError] = useState<DeviceNotice | null>(null);
  const [unplayedConfirmationBookId, setUnplayedConfirmationBookId] = useState<string | null>(null);
  const [syncConfirmationBook, setSyncConfirmationBook] = useState<Book | null>(null);
  // Native jobs are persisted and serialized by iOS; this map only mirrors
  // their current queue/progress for the UI.
  const [activeDownloads, setActiveDownloads] = useState<Record<string, DeviceDownloadActivity>>({});
  const [deviceImport, setDeviceImport] = useState<{ completed: number; total: number } | null>(null);
  const [activeGame, setActiveGame] = useState<GameName>("match");

  // The memoized shelf needs a select handler with one identity for the
  // component's lifetime that still reaches the latest selectBook.
  const selectFromShelfRef = useRef<(bookId: string) => void>(() => undefined);
  selectFromShelfRef.current = (bookId) => {
    const book = booksRef.current.find((candidate) => candidate.id === bookId);
    if (!book) return;
    if (shelfExpanded) {
      openShelfBook(book.id);
      return;
    }
    withWebViewTransition(() => {
      selectBook(book);
      setLibraryOpen(false);
    });
  };
  const selectFromShelf = useCallback((bookId: string) => selectFromShelfRef.current(bookId), []);

  const continueReadingBookRef = useRef<(bookId: string, play?: boolean) => void>(() => undefined);
  continueReadingBookRef.current = (bookId, play = continueReadingAutoplay) => {
    const book = booksRef.current.find((candidate) => candidate.id === bookId);
    if (!book) return;
    // A Shelf details transition could commit after the player opens.
    setSelectedBookId(book.id);
    if (play) void playSelectedBook(book);
    else resumeSelectedBook(book, false);
    setLibraryOpen(false);
  };
  const continueReadingBook = useCallback((bookId: string, play?: boolean) => continueReadingBookRef.current(bookId, play), []);

  const selectedBook = useMemo(
    () => books.find((book) => book.id === selectedBookId) ?? books[0] ?? null,
    [books, selectedBookId]
  );
  const metadataEditor = useMetadataEditor({
    books,
    currentUserId: currentUser.id,
    selectedBook,
    setBooks
  });
  const selectedDescription = useMemo(() => selectedBook ? displayBookDescription(selectedBook) : null, [selectedBook]);
  const selectedSharedReaders = useMemo(() => (selectedBook?.sharedProgress ?? []).filter(
    (reader) => reader.status !== "notStarted"
  ), [selectedBook]);
  const descriptionCanExpand = (selectedDescription?.length ?? 0) > 260;
  const selectedDownload = selectedBook ? activeDownloads[selectedBook.id] : undefined;
  const deviceDownloadQueue = useMemo(
    () => Object.values(activeDownloads).sort((a, b) => a.queuedAt - b.queuedAt),
    [activeDownloads]
  );

  const playbackBook = useMemo(
    () => books.find((book) => book.id === playbackBookId) ?? null,
    [books, playbackBookId]
  );
  const playbackDescription = useMemo(() => playbackBook ? displayBookDescription(playbackBook) : null, [playbackBook]);
  const readingQueueStorageKey = readingQueueKey(getServerStorageKey(), currentUser.id);
  const [queueIds, saveQueueIds] = useReadingQueue(readingQueueStorageKey);
  useEffect(() => {
    // A planned book leaves the plan once it has listening progress of its
    // own, which lists it in Up Next anyway. Pressing play is not enough: a
    // stream that never starts must leave the plan as it was.
    if (playbackBook?.progress?.status === "inProgress" && queueIds.includes(playbackBook.id)) {
      saveQueueIds(queueIds.filter(id => id !== playbackBook.id));
    }
  }, [playbackBook, queueIds, saveQueueIds]);
  const unplayedConfirmationBook = unplayedConfirmationBookId
    ? books.find((book) => book.id === unplayedConfirmationBookId) ?? null
    : null;

  // The best position this device knows for a book without asking the
  // server: the synchronous checkpoint, backstopped by the listing summary,
  // distrusting a near-zero checkpoint the same way the restore effect does.
  function lastKnownProgressFor(book: Book): Progress | null {
    const checkpoint = readProgressCheckpoint(
      window.localStorage,
      getServerStorageKey(),
      currentUser.id,
      book.id
    );
    const listed = progressFromBookSummary(book.id, book.progress);
    const intent = readProgressSeekIntent(progressSeekStorage(), getServerStorageKey(), currentUser.id, book.id);
    const intentionalRegression = checkpoint && progressSeekOptions(intent, checkpoint, listed?.bookPositionSeconds).intentionalRegression;
    return !intentionalRegression && isSuspectProgressReset(checkpoint, listed)
      ? listed
      : freshestProgress(checkpoint, listed);
  }

  const currentTrack = useMemo(() => {
    if (!playbackBook) {
      return null;
    }
    const saved = playbackBook.tracks.find((track) => track.id === currentTrackId);
    if (saved) return saved;
    if (currentTrackId) {
      // The track id vanished from the book (a rescan renumbered its files).
      // Falling back to the first track would remount the element at 0:00
      // with no pending seek and let the next tick persist that. Resolve the
      // whole-book offset instead; the effect below stages the matching seek.
      const location = resolveProgressLocation(
        playbackBook.tracks,
        lastKnownProgressFor(playbackBook)
      );
      const resolved = location
        ? playbackBook.tracks.find((track) => track.id === location.trackId)
        : null;
      if (resolved) return resolved;
    }
    return playbackBook.tracks[0] ?? null;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- unknown, needs review: lastKnownProgressFor is left out, so the fallback track does not follow later progress changes
  }, [currentTrackId, playbackBook]);

  const activeTrackIndex = currentTrackIndex(playbackBook, currentTrack);
  const {
    clearPlaybackSession,
    flushProgressSaveQueue,
    foregroundProgressActionsRef,
    persistProgress,
    previousCheckpoint,
    storeCanonicalServerProgress,
    updateBookProgress,
    writeCheckpoint
  } = useProgressSync({
    playbackBaselineRef,
    playbackSettingsRef,
    clipPreviewBookIdRef,
    acknowledgedSeekGenerationRef,
    acknowledgedServerPositionRef,
    activeTrackIndex,
    audioRef,
    books,
    currentTrack,
    currentUser,
    foregroundAdoptInFlightRef,
    intentionalSeekGenerationRef,
    intentionalSeekTargetRef,
    native,
    nativeAudio,
    nativeForegroundSyncGateRef,
    nativePlaybackPlayingRef,
    overruledSaveRef,
    pausePlayback: (audio) => later.pausePlayback(audio),
    pendingSeekRef,
    playWhenTrackLoads,
    playbackActionVersionRef,
    playbackBook,
    playbackSessionVersion,
    playbackTouchedRef,
    position,
    progressMutationVersion,
    progressSaveAbortController,
    playerOnScreen,
    progressSaveDrainPromiseRef,
    queuedProgressSaves,
    restoredProgressBookId,
    resumeAutoplayBookIdRef,
    resumeAutoplayPendingRef,
    resumeReconciliationBookIdRef,
    setBooks,
    setCurrentTrackId,
    setDuration,
    setIsPlaying,
    setNativePlayerSheet,
    setNativePlayerView,
    setNativeTab,
    setPendingSeek,
    setPlaybackBookId,
    setPosition,
    showMediaClock: () => later.showMediaClock(),
    wantsAutoplayRef
  });
  // Like the latest-function refs set after usePlaybackControls below.
  const persistProgressRef = useRef(persistProgress);
  persistProgressRef.current = persistProgress;

  // Stable identity keys: every progress save rebuilds `books` (and with it
  // the playbackBook/currentTrack objects), so effects that manage the audio
  // source or restore progress must key on ids — re-running them on object
  // identity would tear down the <audio> src mid-playback every few seconds.
  const playbackBookKey = playbackBook?.id ?? null;
  const currentTrackKey = currentTrack?.id ?? null;
  const playbackReportRef = useRef<{ stop: () => Promise<unknown> } | null>(null);
  const playbackTransitions = useMemo(createPlaybackTransitions, []);
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio || !currentTrackKey || playbackBook?.source === "device") return;
    const session = playbackReportingSession(currentTrackKey);
    if (!session) return;
    let lastPosition = audio.currentTime;
    let disposed = false;
    let startScheduled = false;
    const positionForReport = () => playbackReportPosition(currentTrackKey, pendingSeekRef.current, lastPosition);
    const rememberPosition = () => {
      if (Number.isFinite(audio.currentTime)) lastPosition = Math.max(0, audio.currentTime);
    };
    const startIfReady = () => {
      rememberPosition();
      if (startScheduled) return;
      startScheduled = true;
      void playbackTransitions.ready().then(async () => {
        // Recheck after the old track drains: this element may have been
        // replaced again, or the listener may have paused while waiting.
        if (disposed || !playbackTouchedRef.current
          || restoredProgressBookId.current !== playbackBookKey
          || resumeReconciliationBookIdRef.current === playbackBookKey
          || (pendingSeekRef.current && pendingSeekRef.current.trackId !== currentTrackKey)
          || (nativeAudio ? !nativePlaybackPlayingRef.current : audio.paused)) return;
        const reportPosition = positionForReport();
        if (reportPosition !== null) await session.start(reportPosition);
      }).finally(() => { startScheduled = false; });
    };
    const reporting = {
      stop: () => {
        const reportPosition = positionForReport();
        return reportPosition === null ? Promise.resolve() : session.stop(reportPosition);
      }
    };
    playbackReportRef.current = reporting;
    audio.addEventListener("play", startIfReady);
    audio.addEventListener("timeupdate", startIfReady);
    audio.addEventListener("seeked", rememberPosition);
    return () => {
      disposed = true;
      audio.removeEventListener("play", startIfReady);
      audio.removeEventListener("timeupdate", startIfReady);
      audio.removeEventListener("seeked", rememberPosition);
      // The application queue can hold a newer checkpoint behind an in-flight
      // request. Drain that queue before stop, and hold the next start behind it.
      // The drain promise is read when the stop runs, deliberately the latest one.
      // eslint-disable-next-line react-hooks/exhaustive-deps -- the cleanup reads the drain promise when the stop runs, deliberately the latest one
      void playbackTransitions.stopAfterProgress(() => progressSaveDrainPromiseRef.current, reporting.stop);
      if (playbackReportRef.current === reporting) playbackReportRef.current = null;
    };
    // Capture the element and credentials for this track. A timeupdate retries a
    // start deferred by restore/reconciliation without reporting optimistic progress.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- captures the element and credentials once per track; playbackBook.source is left out with no stated reason, needs review
  }, [currentTrackKey, playbackBookKey, currentUser.id, nativeAudio, playbackTransitions]);
  const bookIdsKey = useMemo(() => books.map((book) => book.id).join("|"), [books]);
  const booksRef = useRef<Book[]>(books);
  const shelfBooks = useShelfBooks(books);
  const carPlay = useCarPlay({
    acknowledgedServerPositionRef,
    bookGains,
    bookIdsKey,
    books,
    booksRef,
    currentUser,
    downloadedBookIds,
    syncLedger: capabilities.statistics && !localMode && !demoMode,
    flushProgressSaveQueue,
    intentionalSeekGenerationRef,
    previousCheckpoint,
    progressMutationVersion,
    queuedProgressSaves,
    speed,
    updateBookProgress,
    writeCheckpoint
  });
  const {
    adoptCarPlaybackState,
    carEventHandlersRef,
    carPlaybackBookId,
    setCarPlaybackBookId,
    takeOverFromCar,
    stopCarPlaybackForRemoval
  } = carPlay;

  booksRef.current = books;
  const playbackTrackIdsKey = useMemo(
    () => playbackBook?.tracks.map((track) => track.id).join("|") ?? "",
    [playbackBook]
  );
  // Commit the currentTrack fallback resolution once per track-list change:
  // point the saved track id at the resolved track and queue its position as
  // a pending seek, so the remounted element restores it instead of starting
  // at 0:00. Only for a book already restored — while a restore is still
  // running it owns the track id and the pending seek.
  useEffect(() => {
    if (
      !playbackBook ||
      !currentTrackId ||
      restoredProgressBookId.current !== playbackBook.id ||
      playbackBook.tracks.some((track) => track.id === currentTrackId)
    ) {
      return;
    }
    const saved = lastKnownProgressFor(playbackBook);
    const location = resolveProgressLocation(playbackBook.tracks, saved);
    if (!location) return;
    playbackBaselineRef.current = adoptedProgressBaseline(saved, !saved?.trackId);
    const wasPlaying = nativeAudio ? nativePlaybackPlayingRef.current : isPlaying;
    setCurrentTrackId(location.trackId);
    setPendingSeek(location);
    setPosition(location.positionSeconds);
    setDuration(
      playbackBook.tracks.find((track) => track.id === location.trackId)?.durationSeconds ?? 0
    );
    playWhenTrackLoads.current = wasPlaying;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- unknown, needs review: commits the fallback once per track-list change and reads isPlaying, nativeAudio and saved progress at that moment
  }, [playbackBookKey, playbackTrackIdsKey, currentTrackId]);
  const administrableBooks = useMemo(
    () => books.filter((book) => book.source !== "device"),
    [books]
  );
  const gameBooks = useMemo(() => {
    if (currentUser.isAdmin || currentUser.allowedBookIds === null) return books;
    const allowed = new Set(currentUser.allowedBookIds);
    return books.filter((book) => book.source === "device" || allowed.has(book.id));
  }, [books, currentUser.isAdmin, currentUser.allowedBookIds]);
  const playbackBookDownloaded = !!playbackBook && downloadedBookIds.has(playbackBook.id);
  const mediaCredentialReady = !!getStoredMediaToken();
  const requiredNativeAudioQueueKey = nativeQueueIdentityAfterRestore(
    nativeAudio,
    playbackBook?.id ?? null,
    currentTrack?.id ?? null,
    restoredPlaybackBookId,
    playbackBookDownloaded,
    mediaCredentialReady
  );
  const nativeAudioQueueReady = nativeQueueIsReady(
    nativeAudio,
    requiredNativeAudioQueueKey,
    nativeAudioQueueReadyKey
  );
  const offlineSourceUrl =
    offlineSource && offlineSource.trackId === currentTrack?.id ? offlineSource.url : null;
  // On native, keep the audio source empty until the disk lookup answers so a
  // downloaded track plays from its file instead of first hitting the network
  // (which fails offline and can consume the pending resume seek).
  const offlineSourcePending = native && !!currentTrack && offlineSource?.trackId !== currentTrack.id;
  // A multi-file resume initially points at track one until the local
  // checkpoint resolves. Keep that placeholder from starting a second stream.
  const awaitingTrack = !native && playbackBook && playbackBook.tracks.length > 1
    && restoredPlaybackBookId !== playbackBook.id;
  const streamsFragmented = (track: Track, book: Book | null) => {
    if (!isOperaLibre || native || demoMode || !track.streamUrl || plainStreamTrackIds.has(track.id)) return false;
    // Decided once per track: a library refresh that corrects its length must
    // not swap the source, and with it the clock, under a playing book.
    const decided = fragmentedStreamChoices.current.get(track.id);
    if (decided !== undefined) return decided;
    const boosted = !!book && (bookGains[book.id] ?? BOOK_GAIN_DEFAULT) > BOOK_GAIN_DEFAULT;
    const suits = quickStartAllowed && !boosted && trackSuitsFragmentedStream(track) && browserPlaysFragmentedStreams();
    fragmentedStreamChoices.current.set(track.id, suits);
    return suits;
  };
  const trackStreamUrl = (track: Track, book: Book | null) =>
    mediaUrl(streamsFragmented(track, book) ? fragmentedStreamPath(track.streamUrl) : track.streamUrl);
  const streamUrl =
    !currentTrack || offlineSourcePending || awaitingTrack ? "" : offlineSourceUrl ?? trackStreamUrl(currentTrack, playbackBook);
  const nativeAttachmentSource = nativeAudio && nativeAudioQueueReady
    ? nativeQueueEntryUrl(nativeAudioQueueRef.current, streamUrl)
    : streamUrl;
  const sliderMax = duration || currentTrack?.durationSeconds || 0;
  const bookDuration = playbackBook?.durationSeconds ?? (playbackBook ? durationFromTracks(playbackBook) : 0);
  const bookPosition =
    playbackBook && currentTrack
      ? trackOffsetSeconds(playbackBook, activeTrackIndex) + position
      : 0;
  const boundedBookPosition = bookDuration > 0
    ? Math.min(bookDuration, Math.max(0, bookPosition))
    : 0;
  // Skips and stops go to the reading log only for books the server has.
  const reportableBookId = playbackBook && playbackBook.source !== "device" ? playbackBook.id : null;
  useEffect(() => {
    setListeningEventsEnabled(capabilities.clips);
  }, [capabilities.clips]);
  useEffect(() => {
    listeningEvents.update({ bookId: reportableBookId, playing: isPlaying, positionSeconds: bookPosition });
  }, [reportableBookId, isPlaying, bookPosition]);
  useEffect(() => {
    const closing = () => listeningEvents.pageClosing();
    window.addEventListener("pagehide", closing);
    return () => window.removeEventListener("pagehide", closing);
  }, []);
  // Keep every visible playback clock on the same whole-second boundary.
  // The media element reports fractional time at browser-dependent rates;
  // formatting each derived time independently made elapsed and remaining
  // labels appear to tick out of sync whenever offsets or durations had a
  // fractional second.
  const displayTrackPosition = Math.floor(Math.max(0, position));
  const displayBookPosition =
    playbackBook && currentTrack
      ? trackOffsetSeconds(playbackBook, activeTrackIndex) + displayTrackPosition
      : 0;
  const displayBookRemainingSeconds = bookDuration > 0
    ? listeningSeconds(bookDuration - displayBookPosition, speed)
    : null;
  const bookCompletionPercent = bookDuration > 0
    ? Math.min(100, Math.floor((boundedBookPosition / bookDuration) * 100))
    : null;
  const chapterSegments = useMemo(() => {
    if (!playbackBook || !bookDuration || playbackBook.chapters.length === 0) {
      return [];
    }
    return buildChapterSegments(playbackBook.chapters, bookDuration);
  }, [bookDuration, playbackBook]);
  const selectedChapterSegments = useMemo(
    () =>
      selectedBook
        ? buildChapterSegments(
            selectedBook.chapters,
            selectedBook.durationSeconds ?? durationFromTracks(selectedBook)
          )
        : [],
    [selectedBook]
  );
  const activeChapter = chapterAtBookPosition(chapterSegments, bookPosition);
  useChapterEndSleep({
    armed: sleepAtChapterEnd && isPlaying && !nativeAudio,
    audioRef,
    bookId: playbackBookKey,
    bookPosition,
    chapterSegments,
    intentionalSeekGenerationRef,
    pausePlaybackRef,
    setSleepAtChapterEnd
  });
  const chapterElapsed = activeChapter
    ? Math.max(0, bookPosition - activeChapter.startSeconds)
    : position;
  const displayChapterElapsed = activeChapter
    ? Math.max(0, displayBookPosition - activeChapter.startSeconds)
    : displayTrackPosition;
  const scrubbedElapsed = scrubPreview ?? displayChapterElapsed;
  const chapterDuration = activeChapter
    ? Math.max(1, activeChapter.endSeconds - activeChapter.startSeconds)
    : Math.max(1, sliderMax);
  const activeChapterIndex = activeChapter
    ? chapterSegments.findIndex((chapter) => chapter.id === activeChapter.id)
    : -1;
  const currentTrackChapterKey = useMemo(() => currentTrack
    ? JSON.stringify(
        chapterSegments
          .filter((chapter) => chapter.trackId === currentTrack.id)
          .map((chapter) => [
            chapter.id,
            chapter.title,
            chapter.startSeconds,
            chapter.endSeconds
          ])
      )
    : "", [chapterSegments, currentTrack]);
  const hasPreviousChapter = activeChapterIndex > 0 || chapterElapsed > 5;
  const hasNextChapter = activeChapterIndex >= 0 && activeChapterIndex < chapterSegments.length - 1;
  const upcomingChapters = useMemo(
    () => chapterSegments.slice(activeChapterIndex + 1, activeChapterIndex + 4),
    [chapterSegments, activeChapterIndex]
  );
  const isViewingPlayingBook = !!selectedBook && !!playbackBook && selectedBook.id === playbackBook.id;
  const playbackGain = playbackBook ? bookGains[playbackBook.id] ?? BOOK_GAIN_DEFAULT : BOOK_GAIN_DEFAULT;
  // Above unity the boost needs an engine that can supply it: AVPlayer's mixer
  // on iOS, or a Web Audio chain everywhere else — and that chain can only tap
  // a stream this page is allowed to read. That is a property of the book's own
  // source rather than of the server: a downloaded or device-imported book
  // plays from the app's own origin and is boostable even when the remote
  // stream it came from would not be.
  function bookCanBoost(book: Book | null) {
    if (nativeAudio) return true;
    if (!webAudioBoostSupported()) return false;
    if (!book) return false;
    if (book.source === "device" || downloadedBookIds.has(book.id)) return true;
    const [firstTrack] = book.tracks;
    return !!firstTrack && streamCanBeBoosted(mediaUrl(firstTrack.streamUrl));
  }

  const playbackCanBoost = bookCanBoost(playbackBook);

  function closeReadalong() {
    // Removing the full-screen reader before the tab bar returns shows the
    // Reading page at full height, then again as the web view shrinks.
    if (immersiveEpub && nativeTabsReady) {
      setReaderClosing(true);
    } else {
      setReadalongOpen(false);
    }
    if (selectedBook) {
      writeReaderOpenFlag(selectedBook.id, false);
    }
  }

  const hasFinishedBooks = useMemo(() => books.some(book => book.source !== "device" && book.progress?.status === "finished"), [books]);
  const [completedPlaybackBook, setCompletedPlaybackBook] = useState<Book | null>(null);
  const bookCompletion = useBookCompletion({
    audioRef,
    clearPlaybackSession,
    completionPendingBookId,
    currentUser,
    nativePlaybackPlayingRef,
    onBookFinished: (book, fromPlayback) => {
      if (fromPlayback && book.source !== "device") setCompletedPlaybackBook(book);
      if (native && removeFinishedDownloadsRef.current) void finishedDownloadRemovalRef.current?.(book).catch(() => undefined);
    },
    pausePlayback: (audio) => later.pausePlayback(audio),
    playbackBookId,
    playbackBookIdRef,
    playbackReportRef,
    playbackTouchedRef,
    progressMutationVersion,
    progressSaveAbortController,
    progressSaveDrainPromiseRef,
    queuedProgressSaves,
    setBooks,
    setCompletionError,
    setCompletionPendingBookId,
    setIsPlaying,
    setUnplayedConfirmationBookId
  });
  const {
    changeBookCompletion,
    confirmBookUnplayed,
    markBookUnplayed,
    cancelBookCompletion,
    completionConfirmation,
    confirmBookCompletion,
    requestBookCompletion
  } = bookCompletion;
  const {
    applyPlaybackVolume,
    cancelPendingPlayback,
    continuePreview,
    clearPlayPendingForBook,
    engageGainChain,
    gainChain,
    jumpToChapter,
    jumpToChapterFromSheet,
    markPlaybackTouched,
    nextChapter,
    onLoadedMetadata,
    onTimeUpdate,
    pausePlayback,
    playNextTrack,
    playSelectedBook,
    restartOrPreviousChapter,
    resumeSelectedBook,
    seekBookPosition,
    seekBookPositionInBook,
    seekBy,
    seekTo,
    setPlaybackPosition,
    showMediaClock,
    startPlayback,
    togglePlayback,
    updateBookGain,
    updateSpeed
  } = usePlaybackControls({
    playbackBaselineRef,
    listeningEvents,
    clipPreviewBookIdRef,
    activeChapter,
    activeTrackIndex,
    audioRef,
    autoResumePlayEventPendingRef,
    changeBookCompletion,
    chapterElapsed,
    chapterSegments,
    currentTrack,
    currentTrackKey,
    currentUser,
    duration,
    explicitSessionStartBookIdRef,
    gainChainRef,
    gainSyncRef,
    flushProgressSaveQueue,
    lastKnownProgressFor,
    leaveFragmentedStream: (audio) => { fallBackToPlainStream(audio, true); },
    storeCanonicalServerProgress,
    intentionalSeekGenerationRef,
    intentionalSeekTargetRef,
    isOffline,
    localMode,
    native,
    nativeAudio,
    nativeAudioQueueReady,
    nativePlaybackPlayingRef,
    pendingSeekRef,
    persistProgress,
    playCancelGenerationRef,
    playPendingBookIdRef,
    playPendingRef,
    playWhenTrackLoads,
    playbackActionVersionRef,
    playbackBook,
    playbackBookId,
    playbackBookIdRef,
    playbackGain,
    playbackGainRef,
    playbackTouchedRef,
    playerPaneRef,
    position,
    restoredProgressBookId,
    resumeAutoplayBookIdRef,
    resumeAutoplayPendingRef,
    resumeReconciliationBookIdRef,
    saveStartedAt,
    scheduleStartupReveal,
    selectedBook,
    setBookGains,
    setCurrentTrackId,
    setDuration,
    setIsPlaying,
    setNativeAudioFailed,
    setNativePlayerSheet,
    setNativePlayerView,
    setNativeTab,
    setPendingSeek,
    setPlayPending,
    setPreparingTrack,
    setPlaybackBookId,
    setPlaybackError,
    setPosition,
    setRestoredPlaybackBookId,
    setSelectedBookId,
    setSpeed,
    speed,
    startupProgressAppliedRef,
    streamUrl,
    takeOverFromCar,
    updateBookProgress,
    volume,
    wantsAutoplayRef
  });
  // Metadata can arrive while the progress check still owns the decision
  // to play. Deliver it to the real player once, only after promotion.
  useLayoutEffect(() => {
    const audio = audioRef.current;
    if (!audio || audio !== preparingAudio.current || !streamUrl) return;
    preparingAudio.current = null;
    if (audio.error) audio.load();
    else if (audio.readyState >= HTMLMediaElement.HAVE_METADATA) {
      wantsAutoplayRef.current = false;
      onLoadedMetadata();
    }
  });
  /**
   * Swap a failed fragmented stream for the stored file at the same place. The
   * position is staged before the source changes, because the element's clock
   * restarts at zero with the new source and must not be drawn or saved.
   * Returns false when the stored file is what failed.
   */
  function fallBackToPlainStream(
    audio: HTMLAudioElement,
    resume: boolean,
    place = audio.readyState >= HTMLMediaElement.HAVE_METADATA ? trustedMediaClock(audio) : position
  ) {
    if (audio.src && audio.src === abandonedSourceRef.current) return true;
    if (!currentTrack || !streamUrl || offlineSourceUrl || !streamsFragmented(currentTrack, playbackBook)) return false;
    if (!pendingSeekRef.current) {
      setPendingSeek({ trackId: currentTrack.id, positionSeconds: place });
      setPosition(place);
    }
    if (resume) {
      playWhenTrackLoads.current = true;
      // An automatic resume still waiting for the server's copy stays one.
      if (resumeReconciliationBookIdRef.current === playbackBookId) resumeAutoplayPendingRef.current = true;
      setIsPlaying(false);
      setPlayPending(true, playbackBookId);
    }
    abandonedSourceRef.current = audio.src;
    setPlainStreamTrackIds((failed) => new Set(failed).add(currentTrack.id));
    // The swap stops the element without a pause event, which is what saves the
    // place. Save it here in case the stored file cannot be reached either.
    void persistProgress();
    return true;
  }
  /**
   * Runs before anything else reads the clock in a media event. True when the
   * stream lost the listener's place and the stored file is taking over there.
   */
  function recoverLostPlace(audio: HTMLAudioElement) {
    if (audio.src && audio.src === abandonedSourceRef.current) return true;
    const pending = pendingSeekRef.current;
    if (pending) {
      if (pending.trackId === currentTrackKey) placeAskedFor(audio, pending.positionSeconds);
      return false;
    }
    const lost = lostListeningPlace(audio);
    if (lost) return fallBackToPlainStream(audio, lost.playing || !audio.paused, lost.position);
    placeReached(audio);
    return false;
  }
  // Off reaches a book that is loaded but not playing at once, and a playing
  // one when it next pauses, so nothing is interrupted.
  const leaveQuickStart = useEffectEvent(() => {
    const audio = audioRef.current;
    if (audio && isFragmentedStream(audio.src)) fallBackToPlainStream(audio, !audio.paused);
  });
  useEffect(() => {
    if (!quickStartAllowed && !isPlaying) leaveQuickStart();
  }, [quickStartAllowed, isPlaying]);
  // The choice holds while its track is loaded; the next start asks again.
  const preparingTrackKey = preparingTrack?.id;
  useEffect(() => {
    const choices = fragmentedStreamChoices.current;
    for (const id of choices.keys()) if (id !== currentTrackKey && id !== preparingTrackKey) choices.delete(id);
  }, [currentTrackKey, preparingTrackKey]);
  // Wrapped's soundtrack pauses the audiobook rather than playing over it.
  const pauseBookForOverlayRef = useRef(() => {});
  pauseBookForOverlayRef.current = () => {
    if (isPlaying) togglePlayback();
  };
  useBookPauseHandler(useCallback(() => pauseBookForOverlayRef.current(), []));
  const resumeWidgetBookRef = useRef(resumeSelectedBook);
  resumeWidgetBookRef.current = resumeSelectedBook;
  const widgetScope = `${getServerStorageKey()}:${currentUser.id}`;
  useEffect(() => {
    if (!ios || isLoading) return;
    return watchWidgetResume(widgetScope, id => {
      const book = booksRef.current.find(candidate => candidate.id === id);
      if (book && book.progress?.status !== "finished") resumeWidgetBookRef.current(book);
    });
  }, [ios, isLoading, widgetScope]);

  const clipSheetBook = nativePlayerSheet === "clips"
    ? books.find((book) => book.id === clipSheetBookId) ?? playbackBook
    : playbackBook;
  const clipSheetDuration = clipSheetBook?.durationSeconds ?? (clipSheetBook ? durationFromTracks(clipSheetBook) : 0);
  const clips = useClips({
    nativeAudio,
    clipPreviewBookIdRef,
    audioRef,
    book: playbackBook,
    collectionBook: clipSheetBook,
    bookDuration,
    bookPosition,
    enabled: capabilities.clips && readerPreferences.clippingEnabled,
    pausePlayback,
    persistProgress,
    seekBookPosition,
    userId: currentUser.id
  });
  useEffect(() => {
    if (!readerPreferences.clippingEnabled) {
      setPendingClipPreview(null);
      if (nativePlayerSheet === "clips") setNativePlayerSheet(null);
    }
  }, [readerPreferences.clippingEnabled, nativePlayerSheet]);
  function openBookClips(book: Book, clipId?: string) {
    setClipSheetOpenId(clipId ?? null);
    haptic("light");
    setClipSheetBookId(book.id);
    setNativePlayerSheet("clips");
  }

  function previewBookClip(clip: Clip, previewBook = clipSheetBook) {
    if (playbackBook?.id === clip.bookId && restoredPlaybackBookId === clip.bookId && pendingSeek === null) {
      clips.playClip(clip);
    } else if (previewBook) {
      pendingClipPreviewInlineRef.current = nativePlayerSheet !== "clips";
      // Restore this book's listening place before previewing a passage, so
      // stopping the preview returns there even when another book was playing.
      // Its pending media seek must land before the clip can take over.
      resumeSelectedBook(previewBook, false);
      if (nativePlayerSheet !== "clips") {
        setNativePlayerView(nativePlayerView);
        setNativeTab(nativeTab);
      }
      setPendingClipPreview(clip);
    }
  }
  const playClipRef = useRef(clips.playClip);
  playClipRef.current = clips.playClip;
  useEffect(() => {
    if (!pendingClipPreview) return;
    const stillOpen = pendingClipPreviewInlineRef.current
      ? selectedBook?.id === pendingClipPreview.bookId
      : nativePlayerSheet === "clips" && clipSheetBook?.id === pendingClipPreview.bookId;
    if (!stillOpen) {
      setPendingClipPreview(null);
    } else if (playbackBook?.id === pendingClipPreview.bookId && restoredPlaybackBookId === pendingClipPreview.bookId && pendingSeek === null) {
      setPendingClipPreview(null);
      playClipRef.current(pendingClipPreview);
    }
  }, [pendingClipPreview, nativePlayerSheet, selectedBook?.id, clipSheetBook?.id, playbackBook?.id, restoredPlaybackBookId, pendingSeek]);
  later.pausePlayback = pausePlayback;
  later.showMediaClock = showMediaClock;
  // Timer and native-event callbacks run after later renders may have landed;
  // they call the latest version of these functions rather than the one from
  // the render that registered them (a stale persistProgress would save an
  // outdated finished override, for one).
  const startPlaybackRef = useRef(startPlayback);
  startPlaybackRef.current = startPlayback;
  const markPlaybackTouchedRef = useRef(markPlaybackTouched);
  markPlaybackTouchedRef.current = markPlaybackTouched;
  pausePlaybackRef.current = pausePlayback;

  // Held here rather than in usePurchases: loadBooks fills them from the
  // library response, and usePurchases itself needs loadBooks.
  const [libationBooks, setLibationBooks] = useState<LibationBook[]>([]);
  const [libationBooksLoaded, setLibationBooksLoaded] = useState(false);
  const libationBooksRef = useRef(libationBooks);
  libationBooksRef.current = libationBooks;
  const enrichWithLibation = useCallback(
    (loaded: Book[]) => enrichBooksFromLibation(loaded, libationBooksRef.current),
    []
  );
  const {
    loadBooks
  } = useLibrary({
    audioRef,
    currentUser,
    enrichWithLibation,
    initialLibraryHydrated,
    isOperaLibre,
    libraryRequestGenerationRef,
    onServerReachable,
    libraryProgressReplaysRef,
    libraryRetryTimerRef,
    loadBooksRef,
    localMode,
    native,
    nativeAudioRef,
    nativePlaybackPlayingRef,
    reconcileServerBookGains,
    resumeReconciliationBookIdRef,
    setBooks,
    setError,
    setIsLoading,
    setIsOffline,
    setLibationBooks,
    setLibationBooksLoaded,
    setNativeTab: setStartupTab,
    startupNavigationOverridden,
    setPlaybackBookId,
    setSelectedBookId,
    setStartupViewReady,
    startupNavigationResolved,
    startupViewReadyRef,
    storeCanonicalServerProgress
  });

  const readalong = useReadalong({
    capabilities,
    currentUser,
    demoMode,
    followSyncEnabled,
    isOperaLibre,
    isViewingPlayingBook,
    loadBooks,
    localMode,
    native,
    readalongEnabled,
    selectedBook,
    selectedBookId,
    setNativePlayerView,
    setNativeTab,
    setSelectedBookId,
    setSyncConfirmationBook
  });
  const {
    readalongOpen,
    readerClosing,
    setReadalongOpen,
    setReaderClosing,
    startSyncGeneration,
    syncJob,
    updateAlignmentStatus,
    writeReaderOpenFlag
  } = readalong;

  // A wide browser window can give the reading room's place to the Shelf as
  // one page, with the mini player docked beneath it while a book plays. A
  // book opened from it is a popup over the Shelf rather than a page in its
  // place. The browser keeps the choice.
  const wideWebWindow = useWideSpreadWindow();
  const [shelfExpandedChoice, setShelfExpandedChoice] = useState(() => readStoredValue(SHELF_EXPANDED_STORAGE_KEY) === "true");
  const shelfCanExpand = !native && wideWebWindow && books.length > 0;
  const shelfExpanded = shelfCanExpand && shelfExpandedChoice;
  // The reading room opens over the Shelf, so a popup it was opened from
  // steps aside until it closes again.
  const readerShown = readalong.readalongOpen && !!(readalong.activeCompanion || readalong.showGallery);
  const shelfBookOpen = shelfExpanded && nativePlayerView !== "now" && !readerShown;
  // Set for the moment the popup takes to fade out before it closes.
  const [shelfBookClosing, setShelfBookClosing] = useState(false);

  const shelf = useShelf({
    books: shelfBooks,
    demoMode,
    downloadedBookIds,
    ipad,
    librarySource,
    localMode,
    native,
    playbackFold,
    sentenceFollowAvailable: readalong.sentenceFollowAvailable,
    sentenceFollowAvailableForBook: readalong.sentenceFollowAvailableForBook,
    shelfExpanded
  });
  const {
    changeShelfLayout,
    searchQuery,
    shelfFolded,
    shelfLandscape,
    shelfLayout,
    shelfSpread,
    sortMode,
    sortReversed,
  } = shelf;

  const purchases = usePurchases({
    capabilities,
    currentUser,
    demoMode,
    isOperaLibre,
    libationBooks,
    libationBooksLoaded,
    librarySource,
    loadBooks,
    localMode,
    native,
    onCurrentUserChanged,
    searchQuery,
    setLibationBooks,
    setLibationBooksLoaded,
    sortMode,
    sortReversed
  });
  const {
    brokenLibationAccounts,
    canBrowseLibation,
    libroAccounts,
    libroOnDevice,
    loadLibationBooks,
    refreshAudiblePurchases,
    setLibroRefreshKey
  } = purchases;

  loadBooksRef.current = loadBooks;

  // A pending reconnect runs at once when the network returns or the app comes
  // back to the foreground, rather than waiting out its backoff.
  useEffect(() => {
    const reconnectNow = () => {
      if (document.hidden || libraryRetryTimerRef.current === null) return;
      void loadBooksRef.current();
    };
    window.addEventListener("online", reconnectNow);
    document.addEventListener("visibilitychange", reconnectNow);
    return () => {
      window.removeEventListener("online", reconnectNow);
      document.removeEventListener("visibilitychange", reconnectNow);
    };
  }, []);

  useEffect(
    () => () => {
      // A listing still in flight belongs to this session; when it fails it
      // must not schedule a retry that runs under the next account.
      libraryRequestGenerationRef.current += 1;
      if (libraryRetryTimerRef.current !== null) {
        window.clearTimeout(libraryRetryTimerRef.current);
        libraryRetryTimerRef.current = null;
      }
      // Signing out unmounts the player with its session still held (the
      // attach cleanup keeps it for the next track); nothing follows now.
      if (nativeAudioAttachedRef.current) {
        nativeAudioAttachedRef.current = false;
        void releaseNativeAudioSession();
      }
    },
    []
  );

  useEffect(() => {
    if (!libationBooks.length) return;
    setBooks((current) => {
      const enriched = enrichBooksFromLibation(current, libationBooks);
      if (enriched !== current && Capacitor.isNativePlatform()) {
        void cacheLibrary(
          currentUser.id,
          enriched.filter((book) => book.source !== "device")
        );
      }
      return enriched;
    });
  }, [currentUser.id, libationBooks]);

  carEventHandlersRef.current = {
    playbackStarted: (bookId: string) => {
      // The driver started a book on the shared player. Claim it before any
      // state settles: the player teardown that follows checks this flag to
      // decide whether stopping the engine is this app's to do.
      setCarPlaybackOwner(bookId);
      void persistProgress();
      setCarPlaybackBookId(bookId);
      clearPlaybackSession();
    },
    sync: () => {
      void adoptCarPlaybackState();
    }
  };

  // Reattach the UI to persisted native jobs after a relaunch. Enqueueing is
  // idempotent, so this also supplies file metadata needed to recover jobs
  // created by older builds without duplicating their URLSession tasks.
  useEffect(() => {
    if (!Capacitor.isNativePlatform() || !books.length) return;
    let cancelled = false;
    void getActiveBookBackgroundDownloads(books).then((entries) => {
      if (cancelled) return;
      for (const { book, retryMissing } of entries) {
        void downloadForOffline(book, retryMissing);
      }
    }).catch(() => undefined);
    return () => { cancelled = true; };
    // Stable ids prevent progress saves from repeatedly reattaching the queue.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed on stable book ids so progress saves do not reattach the native download queue
  }, [bookIdsKey]);
  useAudioSource({
    activeTrackIndex,
    audioRef,
    chapterSegments,
    currentTrack,
    currentTrackKey,
    mediaCredentialReady,
    nativeAudio,
    nativeAudioQueueReady,
    nativeAudioQueueReadyKey,
    nativeAudioQueueRef,
    nativePlaybackPlayingRef,
    playWhenTrackLoads,
    playbackBook,
    playbackBookDownloaded,
    playbackBookKey,
    requiredNativeAudioQueueKey,
    setNativeAudioQueueReadyKey,
    setOfflineSource,
    setPlayPending,
    startPlaybackRef,
    streamUrl,
    wantsAutoplayRef
  });


  useEffect(() => {
    void loadBooks();
  }, [loadBooks]);

  useEffect(() => {
    writeStoredBookId(currentUser.id, "selectedBookId", selectedBookId);
  }, [currentUser.id, selectedBookId]);

  useEffect(() => {
    setDescriptionExpanded(false);
  }, [selectedBookId]);

  useEffect(() => {
    writeStoredBookId(currentUser.id, "playbackBookId", playbackBookId);
  }, [currentUser.id, playbackBookId]);
  usePlaybackRestore({
    playbackBaselineRef,
    acknowledgedServerPositionRef,
    currentUser,
    libraryProgressReplaysRef,
    explicitSessionStartBookIdRef,
    nativeAudio,
    overruledSaveRef,
    playCancelGenerationRef,
    playWhenTrackLoads,
    playbackActionVersionRef,
    playbackBook,
    playbackBookKey,
    playbackTouchedRef,
    progressMutationVersion,
    restoredProgressBookId,
    resumeAutoplayBookIdRef,
    resumeAutoplayPendingRef,
    resumeReconciliationBookIdRef,
    scheduleStartupReveal,
    setCurrentTrackId,
    setDuration,
    setPendingSeek,
    setPosition,
    setRestoredPlaybackBookId,
    startupProgressAppliedRef,
    startupViewReadyRef,
    previousCheckpoint,
    storeCanonicalServerProgress,
    updateBookProgress
  });

  useAudioElement({
    clipPreviewBookIdRef,
    activeTrackIndex,
    applyPlaybackVolume,
    audioRef,
    carPlaybackBookId,
    currentTrack,
    currentTrackKey,
    currentUser,
    foregroundProgressSyncRef,
    gainChain,
    markPlaybackTouchedRef,
    nativeAttachmentSource,
    nativeAudio,
    nativeAudioAttachedRef,
    nativeAudioQueueReady,
    nativeAudioQueueRef,
    nativePlaybackPlayingRef,
    pendingSeek,
    pendingSeekRef,
    persistProgressRef,
    playPendingBookIdRef,
    playPendingRef,
    playWhenTrackLoads,
    playbackActionVersionRef,
    playbackBook,
    playbackBookKey,
    playbackGain,
    playbackGainRef,
    playbackSettingsRef,
    requiredNativeAudioQueueKey,
    resumeAutoplayPendingRef,
    scheduleStartupReveal,
    setCurrentTrackId,
    setDuration,
    setNativeAudioFailed,
    setPendingSeek,
    setPlayPending,
    setPlaybackError,
    setPlaybackPosition,
    setPosition,
    setSleepAtChapterEnd,
    setSleepMinutes,
    setSleepRemaining,
    sleepAtChapterEndRef,
    sleepDeadlineRef,
    sleepRemainingRef,
    speed,
    startPlayback,
    startupViewReadyRef,
    streamUrl,
    volume,
    wantsAutoplayRef
  });


  // The server's copy is what follows the listener between devices, so a boost
  // set on the phone is already applied the first time the book opens here.
  // Backends with nowhere to store it omit the field entirely and leave the
  // local mirror alone. Only genuinely fresh server payloads take part: the
  // long-lived `books` state keeps whatever volumeGain it arrived with, and
  // re-merging it after a failed write released nothing would still be safe —
  // but merging it after every identity change (a progress tick, a pause) is
  // exactly what used to snap an offline adjustment back mid-chapter.
  function reconcileServerBookGains(payload: readonly Book[]) {
    setBookGains((existing) => {
      const merged = mergeServerBookGains(existing, payload, localGainWritesRef.current);
      if (!merged) return existing;
      writeStoredBookGains(currentUser.id, merged);
      return merged;
    });
    // The server just answered, so anything it missed while unreachable can
    // land now; a no-op whenever nothing is owed.
    gainSyncRef.current?.retry();
  }

  // Applies one book's volume state to both the book and the gain mirror the
  // players read. The guard keeps a library payload fetched before this
  // change from putting the old gain back.
  function applyBookVolumeState(bookId: string, state: BookVolumeState) {
    setBooks((current) =>
      current.map((book) => (book.id === bookId ? { ...book, ...state } : book))
    );
    const gain = normalizeBookGain(state.volumeGain);
    localGainWritesRef.current.set(bookId, gain);
    setBookGains((existing) => {
      if ((existing[bookId] ?? BOOK_GAIN_DEFAULT) === gain) return existing;
      const next = { ...existing };
      if (gain === BOOK_GAIN_DEFAULT) delete next[bookId];
      else next[bookId] = gain;
      writeStoredBookGains(currentUser.id, next);
      return next;
    });
    if (bookId === playbackBookId) engageGainChain(audioRef.current, gain);
  }

  function noteVolumeChange(bookId: string) {
    const change = (volumeChangesRef.current.get(bookId) ?? 0) + 1;
    volumeChangesRef.current.set(bookId, change);
    return change;
  }

  // The switch answers at once with the level the server will choose, then
  // takes the server's answer, or goes back if the server could not be
  // reached. Either is skipped when the listener has changed the book again
  // since: their newer choice stands.
  async function updateAutoVolume(book: Book, enabled: boolean) {
    const change = noteVolumeChange(book.id);
    const previous: BookVolumeState = {
      // The mirror, not the book: it holds a slider move the server has not
      // echoed yet.
      volumeGain: bookGains[book.id] ?? BOOK_GAIN_DEFAULT,
      volumeGainSource: book.volumeGainSource ?? "default",
      autoVolume: book.autoVolume ?? true
    };
    applyBookVolumeState(book.id, withAutoVolume(book, enabled));
    const isLatest = () => volumeChangesRef.current.get(book.id) === change;
    try {
      const updated = await volumeQueueRef.current(book.id, () => setBookAutoVolume(book.id, enabled));
      if (updated && isLatest()) {
        applyBookVolumeState(book.id, {
          volumeGain: updated.volumeGain ?? BOOK_GAIN_DEFAULT,
          volumeGainSource: updated.volumeGainSource ?? "default",
          autoVolume: updated.autoVolume ?? enabled
        });
      }
    } catch {
      if (!isLatest()) return;
      applyBookVolumeState(book.id, previous);
      setPlaybackError("The automatic level could not be changed. Check the connection and try again.");
    }
  }

  // Moving the slider makes the level the listener's own, which the server
  // records the same way; the book follows at once rather than on the next
  // library refresh.
  function adjustBookGain(book: Book, db: number) {
    noteVolumeChange(book.id);
    updateBookGain(book, db);
    if (book.volumeGainSource !== undefined) {
      const volumeGain = bookGainFromDb(db);
      setBooks((current) =>
        current.map((candidate) =>
          candidate.id === book.id
            ? { ...candidate, volumeGain, volumeGainSource: "manual" }
            : candidate
        )
      );
    }
  }
  useNowPlaying({
    activeChapter,
    activeTrackIndex,
    chapterSegments,
    currentTrack,
    currentTrackChapterKey,
    currentTrackKey,
    native,
    nativeAudio,
    playbackBook,
    playbackBookKey,
    setPlaybackError
  });


  const { activeChapterId } = useMediaSession({
    activeChapter,
    audioRef,
    chapterDuration,
    chapterElapsed,
    currentTrackKey,
    nativeAudio,
    nextChapter,
    pausePlayback,
    position,
    restartOrPreviousChapter,
    seekBookPosition,
    seekBy,
    seekTo,
    sliderMax,
    speed,
    startPlayback
  });

  // The chapter list follows playback, but opening a book page leaves its top
  // (the way back, the cover and the actions) in view: the first chapter seen
  // there is only noted, and later chapter changes scroll as before.
  const followedChapterRef = useRef<string | null>(null);
  const followedViewRef = useRef(nativePlayerView);
  useEffect(() => {
    const enteredBookPage = followedViewRef.current !== nativePlayerView;
    followedViewRef.current = nativePlayerView;
    if (!chaptersOpen || !isViewingPlayingBook || activeChapterId === null) {
      followedChapterRef.current = null;
      return;
    }
    const firstOnBookPage = native && nativePlayerView === "details"
      && (enteredBookPage || followedChapterRef.current === null);
    followedChapterRef.current = String(activeChapterId);
    if (firstOnBookPage) return;
    const frame = window.requestAnimationFrame(() => {
      chaptersListRef.current
        ?.querySelector<HTMLElement>(`[data-chapter-id="${activeChapterId}"]`)
        ?.scrollIntoView({ behavior: "smooth", block: "center" });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [activeChapterId, chaptersOpen, isViewingPlayingBook, native, nativePlayerView]);

  useEffect(() => {
    const sync = createForegroundProgressSync(
      nativeForegroundSyncGateRef.current,
      () => foregroundProgressActionsRef.current
    );
    foregroundProgressSyncRef.current = sync;
    return () => {
      sync.dispose();
      foregroundProgressSyncRef.current = null;
    };
  }, [foregroundProgressActionsRef]);

  const offlineDownloads = useOfflineDownloads({
    stopCarPlaybackForRemoval,
    downloadStatus,
    audioRef,
    books,
    booksRef,
    capabilities,
    clearPlaybackSession,
    currentUser,
    loadBooks,
    pausePlayback,
    persistProgress,
    playbackBook,
    setActiveDownloads,
    setBooks,
    setDeviceImport,
    setDownloadStatus,
    setDownloadedBookIds,
    setLibrarySource,
    setNativeTab,
    setPlaybackBookId,
    setSelectedBookId
  });
  const {
    downloadForOffline,
  } = offlineDownloads;
  finishedDownloadRemovalRef.current = offlineDownloads.removeFinishedDownload;
  const {
    beginBookDetailsBackSwipe,
    closeNativePlayerSheet,
    finishBookDetailsBackSwipe,
    handlePlayerPaneScroll,
    jumpToPlayerTop,
    openBookDetails,
    openNativePlayerSheet,
    openNativeTab,
    openPlaybackView,
    returnToLibrary,
    bookPageFromListening,
    scrollToPlayer,
    selectBook,
    showYourLibrary,
    toggleGamesEnabled,
    withWebViewTransition
  } = usePlayerNavigation({
    bookDetailsSwipeStartRef,
    books,
    changeShelfLayout,
    chaptersOpen,
    gamesEnabled,
    isViewingPlayingBook,
    libraryPaneRef,
    librarySource,
    native,
    nativePlayerView,
    nativeTab,
    playbackBook,
    playerPaneRef,
    setChaptersOpen,
    setGamesEnabled,
    setLibrarySource,
    setNativePlayerSheet,
    setNativePlayerView,
    setNativeTab,
    setSelectedBookId,
    setShowChapterJumpTop,
    shelfLayout,
    shelfSpread,
    showChapterJumpTop,
    trackListSectionRef
  });

  function setShelfExpanded(next: boolean, then?: () => void) {
    writeStoredValue(SHELF_EXPANDED_STORAGE_KEY, String(next));
    withWebViewTransition(() => {
      setShelfExpandedChoice(next);
      then?.();
      setNativePlayerView("now");
    }, { shelfResize: next ? "open" : "close" });
  }

  function toggleShelfExpanded() {
    setShelfExpanded(!shelfExpanded);
  }

  function openShelfBook(bookId: string) {
    setSelectedBookId(bookId);
    setNativePlayerView("details");
  }

  // The popup fades in by itself when it opens (see the stylesheet); closing
  // waits out a short fade before the page underneath changes.
  function closeShelfBook() {
    if (shelfBookClosing) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setNativePlayerView("now");
      return;
    }
    setShelfBookClosing(true);
    shelfBookCloseTimer.current = window.setTimeout(() => {
      setShelfBookClosing(false);
      setNativePlayerView("now");
    }, SHELF_BOOK_FADE_OUT_MS);
  }
  const shelfBookCloseTimer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(shelfBookCloseTimer.current), []);

  // The popup keeps keyboard focus while it is open and hands it back to the
  // shelf row it came from; Escape closes it.
  const closeShelfBookRef = useRef(closeShelfBook);
  closeShelfBookRef.current = closeShelfBook;
  useLayoutEffect(() => {
    const pane = playerPaneRef.current;
    if (!shelfBookOpen || !pane) return;
    return containModalFocus(pane, () => closeShelfBookRef.current());
  }, [playerPaneRef, shelfBookOpen]);

  const shownNativeTab = useRef(nativeTab);
  useLayoutEffect(() => {
    if (shownNativeTab.current === nativeTab) return;
    shownNativeTab.current = nativeTab;
    markDuoTabArrival();
  }, [nativeTab]);

  // Starting a book from its popup fades the popup out as playback begins;
  // the mini player beneath the Shelf takes over from there.
  async function playFromShelfBook(book: Book) {
    closeShelfBook();
    await playSelectedBook(book);
  }

  // The playing book's own page lives in the reading room, so reaching for it
  // from the whole-window Shelf gives the reading room back.
  function showPlayerFromShelf() {
    setShelfExpanded(false, () => {
      if (playbackBook) setSelectedBookId(playbackBook.id);
    });
  }
  function openStoreSettings(target: StoreSettingsTarget) {
    setStoreSettingsTarget(target);
    openNativeTab("settings");
  }
  // Playing from the full Shelf, restoring a book at launch, and opening a
  // companion all set the route without going through the tab bar. Under the
  // launch cover the layout changes without motion: the transition's
  // snapshots would be drawn over the cover.
  useEffect(() => {
    if (fullShelfMustYield(nativeTab, nativePlayerView, shelfLayout)) changeShelfLayout("split", launchCoverLifted);
  }, [nativeTab, nativePlayerView, shelfLayout, launchCoverLifted, changeShelfLayout]);

  const {
    applyAdminLibraryChange,
    prepareForAdminLibraryMutation,
    refreshLibrary,
    refreshShelf
  } = useLibraryRefresh({
    audioRef,
    canBrowseLibation,
    currentUser,
    flushProgressSaveQueue,
    isOperaLibre,
    libationBooksLoaded,
    librarySource,
    libroAccounts,
    libroOnDevice,
    loadBooks,
    loadLibationBooks,
    localMode,
    native,
    nativeAudio,
    nativePlaybackPlayingRef,
    pausePlayback,
    persistProgress,
    playbackBookIdRef,
    reconcileServerBookGains,
    refreshAudiblePurchases,
    setBooks,
    setCurrentTrackId,
    setError,
    setIsLoading,
    setIsOffline,
    setLibroRefreshKey,
    setNativeTab,
    setPlaybackBookId,
    setPosition,
    setSelectedBookId
  });

  const deskView = useDeskView(native, ipad, !!(playbackBook && currentTrack), readalongOpen);
  const popOut = usePopOutPlayer(native, !!(playbackBook && currentTrack));
  const popOutControl: PopOutControl | null = popOut.supported ? { open: popOut.current !== null, toggle: popOut.toggle } : null;
  const nativeChrome = useNativeChrome({
    deskView,
    startupViewReady,
    launchCoverLifted,
    appearanceMode,
    brokenLibationAccounts,
    capabilities,
    currentTrack,
    currentUser,
    gamesEnabled,
    miniPlayerRef,
    native,
    nativeTab,
    openNativeTab,
    playbackBook,
    readalongOpen,
    immersiveReaderOpen: native && readalongOpen && readalong.activeCompanion?.extension === "epub" && !readalong.showGallery,
    readerClosing,
    setReadalongOpen,
    setReaderClosing,
    shelfLayout,
    shelfSpread,
    shellRef
  });
  const {
    hasMiniPlayer,
    nativeTabsReady,
    nativeTabsSettled,
    showLedgerTab
  } = nativeChrome;
  const shelfPull = usePullToRefresh(native, refreshShelf);

  const userMenu = renderUserMenu({
    displaySettings,
    continueReadingAutoplay,
    toggleContinueReadingAutoplay,
    bookPreviewsEnabled,
    toggleBookPreviewsEnabled,
    audioRef,
    capabilities,
    currentUser,
    demoMode,
    isOperaLibre,
    localMode,
    native,
    onCurrentUserChanged,
    onLogout,
    openNativeTab,
    pausePlayback,
    purchases,
    readalong,
    readerPreferences,
    setLibraryOpen,
    setLibrarySource,
    setProfileOpen,
    setUserMenuOpen,
    setUsersModalOpen,
    setAgentAccessOpen
  });
  const {
    syncJobForBook,
    syncJobRunning,
    syncProgressNote,
    syncProgressPercent
  } = describeSyncJob({
    selectedBook,
    syncJob
  });

  const readerSyncActions = renderReaderSyncActions({
    readalong,
    selectedBook,
    syncJobRunning
  });
  const readerSyncMessages = renderReaderSyncMessages({
    readalong,
    syncJobForBook,
    syncJobRunning,
    syncProgressNote,
    syncProgressPercent
  });
  const companionTabs = renderCompanionTabs({
    readalong
  });
  const epubReaderElement = renderEpubReader({
    activeChapter,
    bookPosition,
    closeReadalong,
    companionTabs,
    displayBookPosition,
    isPlaying,
    isViewingPlayingBook,
    native,
    openNativePlayerSheet,
    playSelectedBook,
    readalong,
    readerPreferences,
    readerSyncActions,
    readerSyncMessages,
    // A tap on a sentence in the read-along text is its own kind of jump.
    seekBookPositionInBook: (book: Book, value: number, autoPlay?: boolean) => {
      listeningEvents.skipTo(book.id, value, "readAlong");
      seekBookPositionInBook(book, value, autoPlay);
    },
    seekBy,
    selectedBook,
    selectedChapterSegments,
    sleepTimer,
    speed,
    togglePlayback
  });
  // The native ebook reader is a full-screen layer of its own; everything
  // else (extras, pictures, the web reader) lives in the inline panel.
  const immersiveEpub = native && !!epubReaderElement;

  const readalongPanelElement = renderReadalongPanel({
    activeChapter,
    closeReadalong,
    companionTabs,
    displayBookPosition,
    epubReaderElement,
    immersiveEpub,
    native,
    nativeChrome,
    readalong,
    readerSyncActions,
    readerSyncMessages,
    selectedBook
  });

  const audibleManagement = <LazyViewBoundary>
    <Suspense fallback={null}>
      <AudibleManagement currentUser={currentUser} native={native} purchases={purchases} />
    </Suspense>
  </LazyViewBoundary>;

  const shownTab = spreadTab(nativeTab, shelfSpread, shelfLayout);
  // Only explicit Play starts a request alongside the live progress read.
  // Keep an existing player active during the check, but no empty placeholder.
  const preparedAudio = preparingTrack && preparingTrack.id !== currentTrackKey && isOperaLibre && !demoMode && !native
    ? <audio key={preparingTrack.id} ref={prepareAudio} src={trackStreamUrl(preparingTrack, selectedBook)} preload="metadata" />
    : null;

  return (
    <main
      ref={shellRef}
      className={
        native
          ? `shell native-shell tab-${nativeTab} shelf-${shelfLayout}${ipad ? " device-ipad" : ""}${shelfLandscape ? " shelf-landscape" : ""}${shelfFolded ? " shelf-folded" : ""}${nativeTab === "games" ? ` games-${activeGame}` : ""}${nativeTab === "shelf" && nativePlayerView === "details" ? " library-book-open" : ""}${hasMiniPlayer ? " has-mini-player" : ""}`
          : `shell web-shell player-view-${nativePlayerView}${readalongPanelElement ? " reader-open" : ""}${shelfExpanded ? ` shelf-expanded${hasMiniPlayer ? " has-mini-player" : ""}${shelfBookOpen ? ` shelf-book-open${shelfBookClosing ? " shelf-book-closing" : ""}` : ""}` : ""}`
      }
    >
      {native ? <NativeLaunchCover ready={startupViewReady} settled={nativeTabsSettled} onLift={liftLaunchCover} /> : null}
      {native ? <div className="ios-status-veil" aria-hidden="true" /> : null}
      {native && ipad && (nativeTab === "shelf" || nativeTab === "reading") && shelfLayout === "player" ? (
        <button
          type="button"
          className="shelf-reveal-button"
          aria-label="Show the shelf"
          onClick={() => {
            haptic("light");
            changeShelfLayout("split");
          }}
        >
          <PanelLeftOpen size={17} />
          <span>Shelf</span>
        </button>
      ) : null}
      {currentTrackKey || !preparedAudio ? <audio
        key={currentTrackKey ?? "no-track"}
        ref={audioRef}
        src={nativeAudio ? undefined : streamUrl || undefined}
        muted={nativeAudio}
        preload={nativeAudio ? "none" : "metadata"}
        onLoadedMetadata={(event) => { if (!recoverLostPlace(event.currentTarget)) onLoadedMetadata(); }}
        onError={() => {
          const broken = audioRef.current;
          if (broken && fallBackToPlainStream(broken, !broken.paused)) {
            // The owner may have turned quick start off since this page asked.
            void getAuthStatus().catch(() => undefined);
            return;
          }
          const code = audioRef.current?.error?.code;
          const rejected = code === MediaError.MEDIA_ERR_SRC_NOT_SUPPORTED;
          const message = code === MediaError.MEDIA_ERR_DECODE
            ? "This audio file could not be decoded."
            : rejected
              ? isOperaLibre ? STREAM_LOAD_FAILED : "This device cannot play the original Jellyfin audio file. Try an MP3 or AAC version; automatic conversion is not available."
              : code === MediaError.MEDIA_ERR_NETWORK
                ? "Playback lost its connection to the audiobook server."
                : STREAM_LOAD_FAILED;
          setIsPlaying(false);
          clearPlayPendingForBook(playbackBookId);
          setPlaybackError(message);
          // A refused or missing stream raises the same code as a file the
          // browser cannot play; ask the server which it was. The element is
          // keyed per track, so a reply for a track since left is dropped.
          const rejectedElement = audioRef.current;
          if (rejected && isOperaLibre && !nativeAudio && streamUrl && rejectedElement) {
            void streamFailureMessage(streamUrl).then((reason) => {
              if (audioRef.current === rejectedElement && rejectedElement.error) {
                setPlaybackError(reason);
              }
            });
          }
          // The element keeps paused=false after a media error, so the
          // toggle read "playing" and needed two taps. On iOS the element is
          // only the control clock and its own errors say nothing about
          // AVPlayer, so it is left alone there.
          const failed = audioRef.current;
          if (!nativeAudio && failed && !failed.paused) {
            // If metadata never arrived the clock reads 0; stage the shown
            // position so the pause save carries something coherent.
            if (
              failed.readyState < HTMLMediaElement.HAVE_METADATA &&
              !pendingSeekRef.current &&
              currentTrackKey
            ) {
              setPendingSeek({ trackId: currentTrackKey, positionSeconds: position });
            }
            failed.pause();
          }
        }}
        onSeeking={(event) => { recoverLostPlace(event.currentTarget); }}
        // Data running out stops the clock, and a new speed changes how far it can get.
        onWaiting={(event) => { recoverLostPlace(event.currentTarget); }}
        onRateChange={(event) => { recoverLostPlace(event.currentTarget); }}
        onTimeUpdate={(event) => { if (!recoverLostPlace(event.currentTarget)) onTimeUpdate(); }}
        onPlay={(event) => {
          if (recoverLostPlace(event.currentTarget)) return;
          // Playback can also start natively (lock screen, CarPlay) without
          // going through startPlayback; real listening must always count as
          // touched or its progress would never be persisted. Only the
          // automatic Shelf-Resume start (flagged by startPlayback) is kept
          // from counting as a listener action, so a /progress reply that
          // lands after loadedmetadata can still correct the position.
          const automaticResume = autoResumePlayEventPendingRef.current;
          autoResumePlayEventPendingRef.current = false;
          markPlaybackTouched(false, undefined, !automaticResume);
          engageGainChain(audioRef.current);
          if (event.currentTarget.src === abandonedSourceRef.current) return;
          if (nativeAudio) {
            nativePlaybackPlayingRef.current = true;
            // Native's synthetic play event reflects AVPlayer already playing.
            clearPlayPendingForBook(playbackBookId);
          }
          setPlaybackError(null);
          setIsPlaying(true);
        }}
        // Web media emits `play` as soon as paused becomes false; `playing`
        // is the point buffering has ended and audible playback actually began.
        onPlaying={() => clearPlayPendingForBook(playbackBookId)}
        onPause={(event) => {
          // The end of a track pauses it first, and this pause is saved.
          recoverLostPlace(event.currentTarget);
          // Anything that plays after a pause is a fresh action, never the
          // automatic resume that flag was armed for.
          autoResumePlayEventPendingRef.current = false;
          if (nativeAudio) nativePlaybackPlayingRef.current = false;
          setIsPlaying(false);
          void persistProgress();
        }}
        onEnded={(event) => {
          if (recoverLostPlace(event.currentTarget)) return;
          // A chapter that ends with its file stops here, before the next
          // track starts. The book's last track ends the wait either way.
          const nextTrackIndex = activeTrackIndex + 1;
          const sleepNow = sleepAtChapterEndRef.current && (
            !playbackBook
            || nextTrackIndex >= playbackBook.tracks.length
            || chapterAtBookPosition(chapterSegments, trackOffsetSeconds(playbackBook, nextTrackIndex))?.id
              !== activeChapter?.id
          );
          playNextTrack();
          if (!sleepNow) return;
          setSleepAtChapterEnd(false);
          playWhenTrackLoads.current = false;
          wantsAutoplayRef.current = false;
        }}
      /> : null}
      {preparedAudio}

      <button
        type="button"
        className={`library-scrim ${libraryOpen ? "show" : ""}`}
        aria-label="Close library"
        aria-hidden={!libraryOpen}
        tabIndex={-1}
        onClick={() => setLibraryOpen(false)}
      />

      <LibraryPane
        applyAdminLibraryChange={applyAdminLibraryChange}
        audibleManagement={audibleManagement}
        audioRef={audioRef}
        books={books}
        shelfBooks={shelfBooks}
        capabilities={capabilities}
        carPlay={carPlay}
        connectPromptDismissed={connectPromptDismissed}
        currentUser={currentUser}
        demoMode={demoMode}
        deviceImport={deviceImport}
        downloadedBookIds={downloadedBookIds}
        error={error}
        finishFeedState={finishFeedState}
        ipad={ipad}
        isLoading={isLoading}
        isPlaying={isPlaying}
        playPending={playPending}
        togglePlayback={togglePlayback}
        isOffline={isOffline}
        isOperaLibre={isOperaLibre}
        lastPurchaseSource={lastPurchaseSource}
        libraryOpen={libraryOpen}
        libraryBookOpen={nativePlayerView === "details"}
        libraryPaneRef={libraryPaneRef}
        librarySource={librarySource}
        localMode={localMode}
        native={native}
        nativeTab={nativeTab}
        offlineDownloads={offlineDownloads}
        onConnectServer={onConnectServer}
        openBookDetails={shelfExpanded ? openShelfBook : openBookDetails}
        openStoreSettings={openStoreSettings}
        pausePlayback={pausePlayback}
        playbackBook={playbackBook}
        purchases={purchases}
        readerPreferences={readerPreferences}
        refreshLibrary={refreshLibrary}
        refreshShelf={refreshShelf}
        resumeSelectedBook={resumeSelectedBook}
        continueReadingBook={continueReadingBook}
        selectBook={shelfExpanded ? (book: Book) => openShelfBook(book.id) : selectBook}
        selectFromShelf={selectFromShelf}
        selectedBook={selectedBook}
        setBooks={setBooks}
        setConnectPromptDismissed={setConnectPromptDismissed}
        setLibraryOpen={setLibraryOpen}
        setLibrarySource={setLibrarySource}
        setUserMenuOpen={setUserMenuOpen}
        shelf={shelf}
        shelfCanExpand={shelfCanExpand}
        shelfExpanded={shelfExpanded}
        toggleShelfExpanded={toggleShelfExpanded}
        openPlayerFromShelf={shelfExpanded ? showPlayerFromShelf : null}
        shelfPull={shelfPull}
        showYourLibrary={showYourLibrary}
        uploads={uploads}
        userMenu={userMenu}
        userMenuOpen={userMenuOpen}
      />

      <PlayerPane
        activeChapter={activeChapter}
        activeTrackIndex={activeTrackIndex}
        beginBookDetailsBackSwipe={beginBookDetailsBackSwipe}
        bookCompletion={bookCompletion}
        bookCompletionPercent={bookCompletionPercent}
        bookDetailsSwipeStartRef={bookDetailsSwipeStartRef}
        bookDuration={bookDuration}
        bookPosition={bookPosition}
        books={books}
        shelfBooks={shelfBooks}
        capabilities={capabilities}
        chapterDuration={chapterDuration}
        chapterElapsed={chapterElapsed}
        chapterSegments={chapterSegments}
        chaptersListRef={chaptersListRef}
        chaptersOpen={chaptersOpen}
        clips={clips}
        closeReadalong={closeReadalong}
        completionError={completionError}
        completionPendingBookId={completionPendingBookId}
        continueReadingBook={continueReadingBook}
        currentTrack={currentTrack}
        demoMode={demoMode}
        descriptionCanExpand={descriptionCanExpand}
        descriptionExpanded={descriptionExpanded}
        deviceImportBusy={deviceImport !== null}
        displayBookRemainingSeconds={displayBookRemainingSeconds}
        downloadStatus={downloadStatus}
        downloadedBookIds={downloadedBookIds}
        finishBookDetailsBackSwipe={finishBookDetailsBackSwipe}
        handlePlayerPaneScroll={handlePlayerPaneScroll}
        hasNextChapter={hasNextChapter}
        hasPreviousChapter={hasPreviousChapter}
        ios={ios}
        libraryError={error}
        isLoading={isLoading}
        isOperaLibre={isOperaLibre}
        isPlaying={isPlaying}
        isViewingPlayingBook={isViewingPlayingBook}
        jumpToChapter={jumpToChapter}
        jumpToChapterFromSheet={jumpToChapterFromSheet}
        jumpToPlayerTop={jumpToPlayerTop}
        localMode={localMode}
        metadataEditor={metadataEditor}
        native={native}
        nativePlayerView={nativePlayerView}
        nativeTab={nativeTab}
        nextChapter={nextChapter}
        offlineDownloads={offlineDownloads}
        onBrowseLibrary={ios ? () => {
          showYourLibrary();
          openNativeTab("shelf");
        } : () => setLibraryOpen(true)}
        openBookClips={openBookClips}
        previewBookClip={(book, clip) => previewBookClip(clip, book)}
        clipPreviewPending={pendingClipPreview !== null}
        openNativePlayerSheet={openNativePlayerSheet}
        openPlaybackView={openPlaybackView}
        previewBookId={previewBook?.id ?? null}
        stopBookPreview={() => setPreviewBook(null)}
        continueBookPreview={async (book, position) => {
          const started = await continuePreview(book, position, () => previewBookRef.current?.id === book.id);
          if (started) setPreviewBook(current => current?.id === book.id ? null : current);
          return started;
        }}
        openBookPreview={bookPreviewsEnabled && isOperaLibre && !demoMode && !localMode && !isOffline ? (book) => {
          cancelPendingPlayback(audioRef.current);
          pausePlayback(audioRef.current);
          setPreviewBook(book);
        } : null}
        playPending={playPending}
        playSelectedBook={shelfBookOpen ? playFromShelfBook : playSelectedBook}
        playbackBook={playbackBook}
        playbackDescription={playbackDescription}
        playbackError={playbackError}
        playbackFold={playbackFold}
        playerPaneRef={playerPaneRef}
        position={position}
        readalong={readalong}
        readalongPanelElement={native ? readalongPanelElement : null}
        readingQueueStorageKey={readingQueueStorageKey}
        readerPreferences={readerPreferences}
        closeShelfBook={shelfBookOpen ? closeShelfBook : null}
        restartOrPreviousChapter={restartOrPreviousChapter}
        returnToLibrary={returnToLibrary}
        bookPageFromListening={bookPageFromListening}
        scrollToPlayer={shelfExpanded ? showPlayerFromShelf : scrollToPlayer}
        scrubbedElapsed={scrubbedElapsed}
        seekBookPosition={seekBookPosition}
        seekBy={seekBy}
        seekTo={seekTo}
        selectedBook={selectedBook}
        selectedChapterSegments={selectedChapterSegments}
        selectedDescription={selectedDescription}
        selectedDownload={selectedDownload}
        selectedSharedReaders={selectedSharedReaders}
        setChaptersOpen={setChaptersOpen}
        setDescriptionExpanded={setDescriptionExpanded}
        setScrubPreview={setScrubPreview}
        setSelectedBookId={setSelectedBookId}
        setShowChapterJumpTop={setShowChapterJumpTop}
        setVolume={setVolume}
        showChapterJumpTop={showChapterJumpTop}
        sleepTimer={sleepTimer}
        sliderMax={sliderMax}
        speed={speed}
        popOut={popOutControl}
        togglePlayback={togglePlayback}
        trackListSectionRef={trackListSectionRef}
        upcomingChapters={upcomingChapters}
        updateSpeed={updateSpeed}
        uploads={uploads}
        volume={volume}
        withWebViewTransition={withWebViewTransition}
      />
      {shelfBookOpen ? <div className="shelf-book-scrim" aria-hidden="true" onClick={closeShelfBook} /> : null}

      {/* The browser's reader is a room over the whole shell rather than a
          panel in the player, so it survives moving between the book's page
          and Now Playing without opening the ebook twice. */}
      {native ? null : readalongPanelElement}

      {playbackBook && currentTrack ? (
        <MiniPlayer
          activeChapter={activeChapter}
          chapterDuration={chapterDuration}
          chapterElapsed={chapterElapsed}
          currentTrack={currentTrack}
          hasNextChapter={hasNextChapter}
          hasPreviousChapter={hasPreviousChapter}
          isPlaying={isPlaying}
          miniPlayerRef={miniPlayerRef}
          nextChapter={nextChapter}
          playPending={playPending}
          playbackBook={playbackBook}
          popOut={popOutControl}
          position={position}
          readerTools={!native && readalongPanelElement && isViewingPlayingBook ? {
            speed,
            sleepRemaining: sleepTimer.sleepRemaining,
            sleepAtChapterEnd,
            onOpen: openNativePlayerSheet
          } : null}
          restartOrPreviousChapter={restartOrPreviousChapter}
          scrollToPlayer={shelfExpanded ? showPlayerFromShelf : scrollToPlayer}
          scrubbedElapsed={scrubbedElapsed}
          seekBookPosition={seekBookPosition}
          seekBy={seekBy}
          seekTo={seekTo}
          setScrubPreview={setScrubPreview}
          sliderMax={sliderMax}
          togglePlayback={togglePlayback}
        />
      ) : null}

      {popOut.current && playbackBook && currentTrack ? (
        <DeferredView>
          <PopOutPlayer
            activeChapter={activeChapter}
            bookDuration={bookDuration}
            bookPosition={bookPosition}
            chapterDuration={chapterDuration}
            chapterElapsed={chapterElapsed}
            chapterSegments={chapterSegments}
            currentTrack={currentTrack}
            hasNextChapter={hasNextChapter}
            hasPreviousChapter={hasPreviousChapter}
            isPlaying={isPlaying}
            nextChapter={nextChapter}
            onReturn={() => {
              window.focus();
              popOut.close();
            }}
            playPending={playPending}
            playbackBook={playbackBook}
            popOut={popOut.current}
            position={position}
            reconcileBeforeResume={() => foregroundProgressActionsRef.current.adoptNewerServerProgress()}
            restartOrPreviousChapter={restartOrPreviousChapter}
            scrubbedElapsed={scrubbedElapsed}
            seekBookPosition={seekBookPosition}
            seekBy={seekBy}
            seekTo={seekTo}
            setScrubPreview={setScrubPreview}
            sliderMax={sliderMax}
            speed={speed}
            togglePlayback={togglePlayback}
            updateSpeed={updateSpeed}
          />
        </DeferredView>
      ) : null}

      {deskView && playbackBook && currentTrack ? (
        <DeskView
          activeChapter={activeChapter}
          chapterDuration={chapterDuration}
          chapterElapsed={displayChapterElapsed}
          currentTrack={currentTrack}
          isPlaying={isPlaying}
          playPending={playPending}
          playbackBook={playbackBook}
          seekBy={seekBy}
          togglePlayback={togglePlayback}
        />
      ) : null}

      {syncConfirmationBook ? (
        <SyncConfirmationDialog
          setSyncConfirmationBook={setSyncConfirmationBook}
          startSyncGeneration={startSyncGeneration}
          syncConfirmationBook={syncConfirmationBook}
        />
      ) : null}

      {completionConfirmation ? (
        <CompletionConfirmationDialog
          book={completionConfirmation.book}
          finished={completionConfirmation.finished}
          pending={completionPendingBookId === completionConfirmation.book.id}
          error={completionError?.bookId === completionConfirmation.book.id ? completionError.message : null}
          onCancel={cancelBookCompletion}
          onConfirm={confirmBookCompletion}
        />
      ) : null}

      {unplayedConfirmationBook ? (
        <UnplayedConfirmationDialog
          completionError={completionError}
          completionPendingBookId={completionPendingBookId}
          confirmBookUnplayed={confirmBookUnplayed}
          setCompletionError={setCompletionError}
          setUnplayedConfirmationBookId={setUnplayedConfirmationBookId}
          unplayedConfirmationBook={unplayedConfirmationBook}
        />
      ) : null}

      {/* One presence for every player sheet, so moving from one sheet to
          another swaps them rather than playing one sheet's exit. */}
      <DeferredView>
      <SheetPresence>
      {nativePlayerSheet === "details" && playbackBook ? (
        <BookDetailsSheet
          activeChapter={activeChapter}
          bookCompletionPercent={bookCompletionPercent}
          requestBookCompletion={requestBookCompletion}
          closeNativePlayerSheet={closeNativePlayerSheet}
          completionPendingBookId={completionPendingBookId}
          displayBookRemainingSeconds={displayBookRemainingSeconds}
          markBookUnplayed={markBookUnplayed}
          openClips={capabilities.clips && readerPreferences.clippingEnabled && playbackBook.source !== "device" ? () => openBookClips(playbackBook) : undefined}
          clipCount={clips.clips.length}
          openBookDetails={(bookId) => withWebViewTransition(() => openBookDetails(bookId))}
          playbackBook={playbackBook}
          playbackDescription={playbackDescription}
          setNativePlayerSheet={setNativePlayerSheet}
        />
      ) : nativePlayerSheet === "speed" ? (
        <SpeedSheet
          closeNativePlayerSheet={closeNativePlayerSheet}
          playbackBook={playbackBook}
          playbackCanBoost={playbackCanBoost}
          playbackGain={playbackGain}
          setNativePlayerSheet={setNativePlayerSheet}
          speed={speed}
          updateAutoVolume={(book, enabled) => void updateAutoVolume(book, enabled)}
          updateBookGain={adjustBookGain}
          updateSpeed={updateSpeed}
        />
      ) : nativePlayerSheet === "chapters" && playbackBook ? (
        <ChapterSheet
          activeChapter={activeChapter}
          chapterSegments={chapterSegments}
          closeNativePlayerSheet={closeNativePlayerSheet}
          isPlaying={isPlaying}
          jumpToChapterFromSheet={jumpToChapterFromSheet}
          playbackBook={playbackBook}
          setNativePlayerSheet={setNativePlayerSheet}
        />
      ) : nativePlayerSheet === "clips" && clipSheetBook && capabilities.clips && readerPreferences.clippingEnabled ? (
        <ClipsSheet
          key={`${clipSheetBook.id}:${clipSheetOpenId ?? "list"}`}
          initialClipId={clipSheetOpenId}
          book={clipSheetBook}
          bookDuration={clipSheetDuration}
          bookPosition={playbackBook?.id === clipSheetBook.id ? bookPosition : 0}
          chapterSegments={buildChapterSegments(clipSheetBook.chapters, clipSheetDuration)}
          clips={{ ...clips, playClip: previewBookClip }}
          previewPending={pendingClipPreview !== null}
          close={closeNativePlayerSheet}
          saveNow={clips.visible && playbackBook?.id === clipSheetBook.id ? clips.saveMoment : undefined}
          continueFrom={(clip) => {
            haptic("light");
            setPendingClipPreview(null);
            if (playbackBook?.id === clip.bookId) clips.continueFrom(clip);
            else {
              void persistProgress();
              seekBookPositionInBook(clipSheetBook, clip.startSeconds, true);
            }
            setNativePlayerSheet(null);
          }}
        />
      ) : nativePlayerSheet === "sleep" ? (
        <SleepTimerSheet
          canSleepAtChapterEnd={activeChapter !== null}
          closeNativePlayerSheet={closeNativePlayerSheet}
          configureSleepTimer={configureSleepTimer}
          setNativePlayerSheet={setNativePlayerSheet}
          sleepAtChapterEnd={sleepAtChapterEnd}
          setSleepCustomDraft={setSleepCustomDraft}
          setSleepCustomOpen={setSleepCustomOpen}
          sleepChoices={sleepChoices}
          sleepCustomDraft={sleepCustomDraft}
          sleepCustomMinutes={sleepCustomMinutes}
          sleepCustomOpen={sleepCustomOpen}
          sleepMinutes={sleepMinutes}
          sleepRemaining={sleepRemaining}
          startCustomSleepTimer={startCustomSleepTimer}
        />
      ) : null}
      </SheetPresence>
      </DeferredView>

      <LazyViewBoundary>
      <Suspense fallback={null}>
        {metadataEditor.metadataEditOpen && metadataEditor.metadataForm && metadataEditor.metadataBook ? (
          <MetadataEditorDialog books={books} editor={metadataEditor} />
        ) : null}

        {capabilities.statistics && profileOpen ? (
          <ProfilePage
            books={books}
            user={currentUser}
            onClose={() => setProfileOpen(false)}
            onOpenBook={(bookId) => {
              openBookDetails(bookId);
              setProfileOpen(false);
              setLibraryOpen(false);
            }}
            onUserChanged={onCurrentUserChanged}
            onSharingChanged={() => void loadBooks()}
            sharingAvailable={sharedProgressAvailable && !native}
            deviceOnly={localMode}
          />
        ) : null}

        {!native && agentAccessOpen ? <AgentAccessDialog onClose={() => setAgentAccessOpen(false)} /> : null}
      </Suspense>
      </LazyViewBoundary>

      {capabilities.clips && !demoMode && !localMode && (hasFinishedBooks || completedPlaybackBook) ? (
        <DeferredView>
          <FinishedBookPrompt
            books={books}
            userId={currentUser.id}
            quiet={startupViewReady && launchCoverLifted && !isPlaying && !playPending && !completionPendingBookId
              && !readerShown && !nativePlayerSheet
              && !(native && nativeTab === "reading")}
            playing={isPlaying || playPending}
            completedPlaybackBook={completedPlaybackBook}
            hasMiniPlayer={hasMiniPlayer && (!native || nativeTab === "shelf" || nativeTab === "games")}
          />
        </DeferredView>
      ) : null}

      <WrappedLaunchGate
        user={currentUser}
        books={books}
        ready={startupViewReady && launchCoverLifted}
        enabled={!demoMode && !localMode}
      />

      <LazyViewBoundary>
      <Suspense fallback={null}>
        {capabilities.administration && !native && usersModalOpen ? (
          <AdminPanel
            currentUser={currentUser}
            books={administrableBooks}
            onClose={() => setUsersModalOpen(false)}
            onUpload={() => {
              setUsersModalOpen(false);
              setUploadModalOpen(true);
            }}
            onRescan={refreshLibrary}
            onBeforeLibraryMutation={prepareForAdminLibraryMutation}
            onBooksChanged={applyAdminLibraryChange}
            onAlignmentChanged={updateAlignmentStatus}
            onOpenBook={(bookId) => {
              openBookDetails(bookId);
              setUsersModalOpen(false);
            }}
          />
        ) : null}

        {capabilities.uploads && uploadModalOpen ? (
          <AudiobookUploadDialog
            chooseUploadFiles={chooseUploadFiles}
            native={native}
            setUploadBookName={setUploadBookName}
            setUploadModalOpen={setUploadModalOpen}
            submitAudiobookUpload={submitAudiobookUpload}
            uploadBookName={uploadBookName}
            uploadBusy={uploadBusy}
            uploadError={uploadError}
            uploadFiles={uploadFiles}
          />
        ) : null}

        {ebookUploadBook && (capabilities.uploads || (native && ebookUploadBook.source === "device")) ? (
          <EbookUploadDialog
            chooseDeviceEbookUpload={chooseDeviceEbookUpload}
            chooseEbookUpload={chooseEbookUpload}
            ebookUploadBook={ebookUploadBook}
            ebookUploadBusy={ebookUploadBusy}
            ebookUploadError={ebookUploadError}
            ebookUploadFile={ebookUploadFile}
            native={native}
            setEbookUploadBook={setEbookUploadBook}
            submitEbookUpload={submitEbookUpload}
          />
        ) : null}

        {showLedgerTab && nativeTab === "ledger" ? (
          <ProfilePage
            books={books}
            user={currentUser}
            onClose={() => openNativeTab("reading")}
            onOpenBook={(bookId) => {
              openBookDetails(bookId);
            }}
            onUserChanged={onCurrentUserChanged}
            onSharingChanged={() => void loadBooks()}
            sharingAvailable={sharedProgressAvailable && !native}
            deviceOnly={localMode}
          />
        ) : null}

        {native && gamesEnabled && nativeTab === "games" ? <GamesPage books={gameBooks} libraryKey={JSON.stringify([demoMode ? "demo" : getServerStorageKey(), currentUser.id])} libraryReady={!isLoading} onGameChange={setActiveGame} /> : null}

        {native && nativeTab === "settings" ? (
          <SettingsPage
            continueReadingAutoplay={continueReadingAutoplay}
            toggleContinueReadingAutoplay={toggleContinueReadingAutoplay}
            removeFinishedDownloads={removeFinishedDownloads}
            toggleRemoveFinishedDownloads={toggleRemoveFinishedDownloads}
            bookPreviewsEnabled={bookPreviewsEnabled}
            toggleBookPreviewsEnabled={toggleBookPreviewsEnabled}
            applyAdminLibraryChange={applyAdminLibraryChange}
            audibleManagement={audibleManagement}
            audioRef={audioRef}
            books={books}
            capabilities={capabilities}
            currentUser={currentUser}
            demoMode={demoMode}
            deviceDownloadQueue={deviceDownloadQueue}
            deviceImport={deviceImport}
            displaySettings={displaySettings}
            downloadStatus={downloadStatus}
            downloadedBookIds={downloadedBookIds}
            gamesEnabled={gamesEnabled}
            ios={ios}
            isOperaLibre={isOperaLibre}
            loadBooks={loadBooks}
            localMode={localMode}
            nativeTab={nativeTab}
            offlineDownloads={offlineDownloads}
            onConnectServer={onConnectServer}
            onCurrentUserChanged={onCurrentUserChanged}
            onLogout={onLogout}
            onStoreSettingsShown={() => setStoreSettingsTarget(null)}
            openNativeTab={openNativeTab}
            pausePlayback={pausePlayback}
            purchases={purchases}
            readalong={readalong}
            readerPreferences={readerPreferences}
            rotationLockAvailable={rotationLockAvailable}
            serverAliasesState={serverAliasesState}
            storeSettingsTarget={storeSettingsTarget}
            setBooks={setBooks}
            sharedProgressAvailable={sharedProgressAvailable}
            speed={speed}
            toggleGamesEnabled={toggleGamesEnabled}
            updateSpeed={updateSpeed}
            uploads={uploads}
          />
        ) : null}

        {native && capabilities.administration && nativeTab === "admin" ? (
          <AdminPanel
            onBack={() => openNativeTab("settings")}
            currentUser={currentUser}
            books={administrableBooks}
            onUpload={() => setUploadModalOpen(true)}
            onRescan={refreshLibrary}
            onBeforeLibraryMutation={prepareForAdminLibraryMutation}
            onBooksChanged={applyAdminLibraryChange}
            onAlignmentChanged={updateAlignmentStatus}
            onOpenBook={(bookId) => {
              openBookDetails(bookId);
              // On the iPad spread the book opens beside the collection; its
              // Shelf tab would put the page away again.
              if (!shelfSpread) openNativeTab("shelf");
            }}
          />
        ) : null}
      </Suspense>
      </LazyViewBoundary>

      {native && startupViewReady && launchCoverLifted && !nativeTabsReady ? (
        <SpineTabBar
          shownTab={shownTab}
          nativeTab={nativeTab}
          isAdmin={currentUser.isAdmin}
          brokenLibationAccountCount={brokenLibationAccounts.length}
          gamesEnabled={gamesEnabled}
          showLedgerTab={showLedgerTab}
          onOpenNativeTab={openNativeTab}
        />
      ) : null}
    </main>
  );
}
