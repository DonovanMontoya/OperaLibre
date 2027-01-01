import { BookClips } from "./BookClips";
import { useBookClips } from "./useBookClips";
import type { ShelfBook } from "./shelfBooks";
import type { Clip } from "./clips";
import type { SkipSource } from "./listeningEventsModel";
import { createPortal } from "react-dom";
import type { PopOutControl } from "./usePopOutPlayer";
import { DemoMediaCredits } from "./DemoMediaCredits";
import { DeviceImportButton, DeviceImportNotice } from "./DeviceImportNotice";
import { booksInProgress } from "./readingQueue";
import { BookPreviewBar, type PreviewPosition } from "./BookPreviewBar";
import { BookCredits } from "./BookCredits";
import { DeferredView, LazyViewBoundary } from "./LazyViewBoundary";
import type { useBookCompletion } from "./useBookCompletion";
import type { useClips } from "./useClips";
import type { useMetadataEditor } from "./useMetadataEditor";
import type { useOfflineDownloads } from "./useOfflineDownloads";
import type { useReadalong } from "./useReadalong";
import type { useReaderPreferences } from "./useReaderPreferences";
import type { useSleepTimer } from "./useSleepTimer";
import type { useUploads } from "./useUploads";
import { type DeviceFoldState, usesFoldLayout } from "./deviceFold";
import {
  ArrowUp,
  Bookmark,
  BookOpen,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  CircleCheck,
  Download,
  Ellipsis,
  FolderOpen,
  Gauge,
  Headphones,
  Images,
  Library,
  ListMusic,
  LoaderCircle,
  Pause,
  Pencil,
  PictureInPicture2,
  Play,
  Plus,
  RotateCcw,
  RotateCw,
  ScrollText,
  SkipBack,
  SkipForward,
  Sparkles,
  Square,
  Timer,
  Usb,
  Users,
  Volume2,
  X,
  Scissors
} from "lucide-react";
import { CoverArt, DownloadRing } from "./CoverArt";
import { describeSyncJob } from "./syncJobProgress";
import { jobProblem } from "./syncQuality";
import { PlaybackSpeedControl, ScrubSlider } from "./PlaybackControls";
import { durationFromTracks, formatDurationLabel, formatTime } from "./formatting";
import { listeningSeconds } from "./playbackSpeed";
import { haptic } from "./native";
import { Capacitor } from "@capacitor/core";

import { bookDownloadUrl, retryBookGiftsStatus } from "./api";
import { displayPublishedDate, tagsForBook } from "./bookMetadata";
import { readerStatusLabel } from "./sharedProgress";
import { READ_ALONG_MODE_LABELS } from "./readalong";
import { formatSleepTimerMinutes, SLEEP_TIMER_MAX_MINUTES, SLEEP_TIMER_MIN_MINUTES } from "./sleepTimer";
import type { ChapterSegment } from "./chapters";
import type { Book, Chapter, SharedProgress, Track } from "./types";
import type { DeviceNotice } from "./ConfirmDialogs";
import type { NativeTab } from "./nativeTabs";
import { CompactNavBar } from "./CompactNavBar";
import type { NativePlayerSheet } from "./PlayerSheets";
import type { DeviceDownloadActivity } from "./SettingsCards";
import { OfflineBookReadiness } from "./OfflineBookReadiness";
import { offlineReadinessNeedsAttention } from "./offlineReadiness";
import type { Dispatch, ReactNode, RefObject, SetStateAction, TouchEvent, UIEvent } from "react";
import { lazy, Suspense, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { ServerCapabilities } from "./serverCapabilities";
import { usePhoneWidthWindow } from "./useOrientation";
import { useReadingQueue } from "./useReadingQueue";
import { GiftShareAction, useBookGiftSending } from "./GiftShareAction";
import BookRatingRow from "./BookRatingRow";
import { RATING_LABELS } from "./bookRating";
import { RatingIcon } from "./RatingButtons";
import { GIFT_ALIGNMENT_IMPORT_ENABLED } from "./giftMetadata";

const GiftShareDialog = lazy(() => import("./GiftShareDialog").then((m) => ({ default: m.GiftShareDialog })));
const BookHighlights = lazy(() => import("./BookHighlights"));
const KoboExportDialog = lazy(() => import("./KoboExportDialog").then((m) => ({ default: m.KoboExportDialog })));

// Beyond this the segments are too thin to read or tap, and their fixed
// borders/gaps overflow a phone screen; fall back to one continuous bar.
const MAX_CHAPTER_SEGMENTS = 32;

/** Height the notice above the cover needs: 44px pill, its gap, and the card's rounded corner. A
 * layout can set its own as `--clip-callout-room`. */
const CLIP_CALLOUT_ROOM = 64;
/** Cover width the ribbon is drawn for; a smaller cover scales it down. */
const CLIP_RIBBON_COVER = 180;

type ContentsTab = "chapters" | "clips" | "highlights";
const CONTENTS_TAB_LABELS: Record<ContentsTab, string> = { chapters: "Chapters", clips: "Clips", highlights: "Highlights" };

/** Runs round the Read along button: how far its sync has got, or whole once the book is synced. */
function SyncRing({ percent, state }: { percent: number | null; state: "syncing" | "paused" | "synced" }) {
  return (
    <svg className={`book-action-progress sync-ring is-${state}${percent === null ? " is-waiting" : ""}`} viewBox="0 0 56 56" aria-hidden="true">
      {state !== "synced" ? <circle className="sync-ring-track" cx="28" cy="28" r="27" /> : null}
      <circle cx="28" cy="28" r="27" pathLength={100} strokeDasharray={`${Math.max(2, percent ?? 22)} 100`} />
    </svg>
  );
}

export function PlayerPane({
  activeChapter,
  activeTrackIndex,
  beginBookDetailsBackSwipe,
  bookCompletion,
  bookCompletionPercent,
  bookDetailsSwipeStartRef,
  bookDuration,
  bookPosition,
  books,
  shelfBooks,
  capabilities,
  chapterDuration,
  chapterElapsed,
  chapterSegments,
  chaptersListRef,
  chaptersOpen,
  clips,
  closeReadalong,
  completionError,
  completionPendingBookId,
  continueReadingBook,
  currentTrack,
  demoMode,
  descriptionCanExpand,
  descriptionExpanded,
  deviceImportBusy,
  displayBookRemainingSeconds,
  downloadStatus,
  downloadedBookIds,
  finishBookDetailsBackSwipe,
  handlePlayerPaneScroll,
  hasNextChapter,
  hasPreviousChapter,
  ios,
  isOperaLibre,
  libraryError,
  isLoading,
  isPlaying,
  isViewingPlayingBook,
  jumpToChapter,
  jumpToChapterFromSheet,
  jumpToPlayerTop,
  localMode,
  metadataEditor,
  native,
  nativePlayerView,
  nativeTab,
  nextChapter,
  offlineDownloads,
  onBrowseLibrary,
  openBookClips,
  previewBookClip,
  clipPreviewPending,
  openNativePlayerSheet,
  openPlaybackView,
  openBookPreview,
  previewBookId,
  stopBookPreview,
  continueBookPreview,
  playPending,
  popOut = null,
  playSelectedBook,
  playbackBook,
  playbackDescription,
  playbackError,
  playbackFold,
  playerPaneRef,
  position,
  readalong,
  readalongPanelElement,
  renderChapterNotes,
  readingQueueStorageKey,
  readerPreferences,
  restartOrPreviousChapter,
  closeShelfBook,
  returnToLibrary,
  bookPageFromListening,
  scrollToPlayer,
  scrubbedElapsed,
  seekBookPosition,
  seekBy,
  seekTo,
  selectedBook,
  selectedChapterSegments,
  selectedDescription,
  selectedDownload,
  selectedSharedReaders,
  setChaptersOpen,
  setDescriptionExpanded,
  setScrubPreview,
  setSelectedBookId,
  setShowChapterJumpTop,
  setVolume,
  showChapterJumpTop,
  sleepTimer,
  sliderMax,
  speed,
  togglePlayback,
  trackListSectionRef,
  upcomingChapters,
  updateSpeed,
  uploads,
  volume,
  withWebViewTransition
}: {
  activeChapter: ChapterSegment | null;
  activeTrackIndex: number;
  beginBookDetailsBackSwipe: (event: TouchEvent<HTMLElement>) => void;
  bookCompletion: ReturnType<typeof useBookCompletion>;
  bookCompletionPercent: number | null;
  bookDetailsSwipeStartRef: RefObject<{ clientX: number; clientY: number; } | null>;
  bookDuration: number;
  bookPosition: number;
  books: Book[];
  /** `books` as the shelf draws them, without a listening position. */
  shelfBooks: ShelfBook[];
  capabilities: ServerCapabilities;
  chapterDuration: number;
  chapterElapsed: number;
  chapterSegments: ChapterSegment[];
  chaptersListRef: RefObject<HTMLDivElement | null>;
  chaptersOpen: boolean;
  clips: ReturnType<typeof useClips>;
  closeReadalong: () => void;
  completionError: DeviceNotice | null;
  completionPendingBookId: string | null;
  continueReadingBook: (bookId: string, play?: boolean) => void;
  currentTrack: Track | null;
  demoMode: boolean;
  descriptionCanExpand: boolean;
  descriptionExpanded: boolean;
  deviceImportBusy: boolean;
  displayBookRemainingSeconds: number | null;
  downloadStatus: DeviceNotice | null;
  downloadedBookIds: Set<string>;
  finishBookDetailsBackSwipe: (event: TouchEvent<HTMLElement>) => void;
  handlePlayerPaneScroll: (event: UIEvent<HTMLElement>) => void;
  hasNextChapter: boolean;
  hasPreviousChapter: boolean;
  ios: boolean;
  isOperaLibre: boolean;
  /** Why the shelf could not be loaded, when it could not. */
  libraryError: string | null;
  isLoading: boolean;
  isPlaying: boolean;
  isViewingPlayingBook: boolean;
  jumpToChapter: (chapter: Chapter) => void;
  jumpToChapterFromSheet: (chapter: Chapter) => void;
  jumpToPlayerTop: () => void;
  localMode: boolean;
  metadataEditor: ReturnType<typeof useMetadataEditor>;
  native: boolean;
  nativePlayerView: "now" | "details" | "chapters";
  nativeTab: NativeTab;
  nextChapter: () => void;
  offlineDownloads: ReturnType<typeof useOfflineDownloads>;
  onBrowseLibrary: () => void;
  openBookClips: (book: Book, clipId?: string) => void;
  previewBookClip: (book: Book, clip: Clip) => void;
  clipPreviewPending: boolean;
  openNativePlayerSheet: (sheet: Exclude<NativePlayerSheet, null>) => void;
  openPlaybackView: (view: "now" | "details" | "chapters") => void;
  openBookPreview: ((book: Book) => void) | null;
  previewBookId: string | null;
  stopBookPreview: () => void;
  continueBookPreview: (book: Book, position?: PreviewPosition) => Promise<boolean>;
  playPending: boolean;
  /** The web's pop-out window, where the browser can open one. */
  popOut?: PopOutControl | null;
  playSelectedBook: (book: Book) => Promise<void>;
  playbackBook: Book | null;
  playbackDescription: string | null;
  playbackError: string | null;
  playbackFold: DeviceFoldState;
  playerPaneRef: RefObject<HTMLElement | null>;
  position: number;
  readalong: ReturnType<typeof useReadalong>;
  readalongPanelElement: ReactNode;
  renderChapterNotes: (book: Book) => ReactNode;
  readingQueueStorageKey: string;
  readerPreferences: ReturnType<typeof useReaderPreferences>;
  restartOrPreviousChapter: () => void;
  /** Set while this page is a popup over the whole-window Shelf. */
  closeShelfBook: (() => void) | null;
  returnToLibrary: () => void;
  bookPageFromListening: boolean;
  scrollToPlayer: () => void;
  scrubbedElapsed: number;
  seekBookPosition: (value: number, autoPlay?: boolean, temporary?: boolean, nativePreview?: boolean, source?: SkipSource) => void;
  seekBy: (delta: number) => void;
  seekTo: (value: number) => void;
  selectedBook: Book;
  selectedChapterSegments: ChapterSegment[];
  selectedDescription: string | null;
  selectedDownload: DeviceDownloadActivity | undefined;
  selectedSharedReaders: SharedProgress[];
  setChaptersOpen: Dispatch<SetStateAction<boolean>>;
  setDescriptionExpanded: Dispatch<SetStateAction<boolean>>;
  setScrubPreview: Dispatch<SetStateAction<number | null>>;
  setSelectedBookId: Dispatch<SetStateAction<string | null>>;
  setShowChapterJumpTop: Dispatch<SetStateAction<boolean>>;
  setVolume: Dispatch<SetStateAction<number>>;
  showChapterJumpTop: boolean;
  sleepTimer: ReturnType<typeof useSleepTimer>;
  sliderMax: number;
  speed: number;
  togglePlayback: () => void;
  trackListSectionRef: RefObject<HTMLElement | null>;
  upcomingChapters: ChapterSegment[];
  updateSpeed: (value: number) => void;
  uploads: ReturnType<typeof useUploads>;
  volume: number;
  withWebViewTransition: (update: () => void) => void;
}) {
  const giftSending = useBookGiftSending(isOperaLibre && !demoMode && !localMode);
  const {
    cancelOfflineDownload,
    downloadForOffline,
    online,
    readiness,
    retryMissingFiles,
    removeOfflineDownload
  } = offlineDownloads;
  const {
    requestBookCompletion,
    markBookUnplayed
  } = bookCompletion;
  const {
    configureSleepTimer,
    setSleepCustomDraft,
    setSleepCustomOpen,
    sleepAtChapterEnd,
    sleepChoices,
    sleepCustomDraft,
    sleepCustomMinutes,
    sleepCustomOpen,
    sleepMinutes,
    sleepRemaining,
    startCustomSleepTimer
  } = sleepTimer;
  const {
    openMetadataEditor
  } = metadataEditor;
  const {
    openReadalong,
    readalongAvailable,
    readalongOpen,
    readerScope,
    selectedCompanionGroups,
    selectedCompanionList,
    selectedHasExtras,
    selectedReadAlongMode,
    selectedSyncPrecise,
    canGenerateSync,
    startSyncGeneration,
    syncJob,
    syncJobError
  } = readalong;
  const {
    readalongEnabled
  } = readerPreferences;
  const {
    setEbookUploadBook,
    setEbookUploadError,
    setEbookUploadFile
  } = uploads;

  const nowArtworkRef = useRef<HTMLDivElement>(null);
  const hasTrack = Boolean(currentTrack);
  useLayoutEffect(() => {
    const artwork = nowArtworkRef.current;
    if (!artwork) return;
    const positionRibbon = () => {
      // In the apps the cover first renders as a placeholder while its
      // downloaded copy is looked up, then CoverArt swaps in the image. The
      // ribbon measures whichever cover is mounted now, never a detached one.
      const cover = artwork.querySelector<HTMLElement>(".large-cover");
      if (!cover) return;
      // Layout offsets, unlike client rects, ignore a transform that is still
      // running, which would leave the ribbon off the cover once it ends.
      const { offsetLeft: left, offsetTop: top, offsetWidth: width, offsetHeight: height } = cover;
      const ribbonScale = width > 0 ? Math.min(1, Math.max(0.6, width / CLIP_RIBBON_COVER)) : 1;
      artwork.toggleAttribute("data-clip-small", ribbonScale < 1);
      artwork.style.setProperty("--clip-ribbon-scale", String(ribbonScale));
      artwork.style.setProperty("--cover-left", `${left}px`);
      artwork.style.setProperty("--cover-top", `${top}px`);
      artwork.style.setProperty("--cover-width", `${width}px`);
      artwork.style.setProperty("--cover-height", `${height}px`);
      // The clip notice sits above the cover when the card has room for it
      // there, and otherwise over the cover's foot; the cover never gives up
      // size for it. A phone in landscape has its title beside the cover, and
      // its stylesheet puts the notice at the card's trailing edge.
      const frame = artwork.getBoundingClientRect();
      const card = artwork.closest(".native-now-playing")?.getBoundingClientRect() ?? frame;
      artwork.style.setProperty("--card-right", `${card.right - frame.left}px`);
      const styles = getComputedStyle(artwork);
      const copy = artwork.parentElement?.querySelector(".native-now-copy")?.getBoundingClientRect();
      const beside = styles.getPropertyValue("--clip-placement").trim() === "beside"
        && !!copy && copy.left >= frame.left + left + width;
      artwork.toggleAttribute("data-clip-beside", beside);
      const room = parseFloat(styles.getPropertyValue("--clip-callout-room")) || CLIP_CALLOUT_ROOM;
      artwork.toggleAttribute("data-clip-notice-inside", !beside && frame.top + top - card.top < room);
    };
    const observer = new ResizeObserver(positionRibbon);
    observer.observe(artwork);
    let observedCover: Element | null = null;
    const followCover = () => {
      const cover = artwork.querySelector(".large-cover");
      if (cover !== observedCover) {
        if (observedCover) observer.unobserve(observedCover);
        if (cover) observer.observe(cover);
        observedCover = cover;
      }
      positionRibbon();
    };
    followCover();
    const swaps = new MutationObserver(followCover);
    swaps.observe(artwork, { childList: true, subtree: true });
    window.addEventListener("resize", positionRibbon);
    return () => { observer.disconnect(); swaps.disconnect(); window.removeEventListener("resize", positionRibbon); };
  }, [playbackBook?.id, nativePlayerView, isViewingPlayingBook, hasTrack]);
  const [pickedContentsTab, setContentsTab] = useState<ContentsTab>("chapters");
  const contentsId = useId();
  const clipsTabbed = Boolean(capabilities.clips && readerPreferences.clippingEnabled && selectedBook && selectedBook.source !== "device");
  const highlightsTabbed = readalongAvailable && selectedCompanionList.some((file) => file.extension === "epub");
  /** Chapters, clips and highlights share the book's contents area as tabs. */
  const contentsTabs: ContentsTab[] = ["chapters", ...(clipsTabbed ? ["clips" as const] : []), ...(highlightsTabbed ? ["highlights" as const] : [])];
  const contentsTabbed = contentsTabs.length > 1;
  const contentsTab = contentsTabs.includes(pickedContentsTab) ? pickedContentsTab : "chapters";
  function selectContentsTab(tab: ContentsTab) {
    setContentsTab(tab);
    // Choosing the tab asks for the list; it stays collapsible from its header.
    if (tab === "chapters") setChaptersOpen(true);
  }
  useEffect(() => setContentsTab("chapters"), [selectedBook?.id]);
  const bookClips = useBookClips({ book: clipsTabbed ? selectedBook : null, player: clips });
  const phoneWidth = usePhoneWidthWindow();
  // The books most recently in progress, offered when nothing is open.
  const resumeBooks = useMemo(() => booksInProgress(shelfBooks).slice(0, 3), [shelfBooks]);
  const compactActions = native || phoneWidth;
  const [bookActionsOpen, setBookActionsOpen] = useState(false);
  const [koboBookId, setKoboBookId] = useState<string | null>(null);
  const [giftOpen, setGiftOpen] = useState(false);
  useEffect(() => setGiftOpen(false), [selectedBook?.id, giftSending]);
  const [bookActionsAbove, setBookActionsAbove] = useState(false);
  const bookActionsRef = useRef<HTMLDivElement>(null);
  const bookActionsMenuRef = useRef<HTMLDivElement>(null);
  const bookActionsId = useId();
  const giftWasOpen = useRef(false);
  useLayoutEffect(() => {
    if (giftWasOpen.current && !giftOpen) bookActionsRef.current?.querySelector<HTMLButtonElement>(".book-action-more")?.focus();
    giftWasOpen.current = giftOpen;
  }, [giftOpen]);
  const [queueIds, saveQueueIds] = useReadingQueue(readingQueueStorageKey);
  const selectedBookQueued = !!selectedBook && queueIds.includes(selectedBook.id);
  const [queueSaveFailed, setQueueSaveFailed] = useState(false);
  useEffect(() => setQueueSaveFailed(false), [selectedBook?.id]);
  useEffect(() => setBookActionsOpen(false), [selectedBook?.id, compactActions]);
  useLayoutEffect(() => {
    if (!bookActionsOpen) return;
    const placeMenu = () => {
      const rail = bookActionsRef.current?.querySelector<HTMLElement>(".book-action-rail");
      const menu = bookActionsMenuRef.current;
      const anchor = rail ?? bookActionsRef.current?.querySelector<HTMLElement>(".book-action-more");
      if (!anchor || !menu) return;
      const { top, bottom, left, right } = anchor.getBoundingClientRect();
      // In the apps the mini player and the tab bar float over the page, so
      // the room below ends at whichever of them starts higher. A mini player
      // docked in a side rail does not share the menu's column.
      let floor = window.innerHeight;
      const shell = anchor.closest<HTMLElement>(".native-shell");
      if (shell) {
        const probe = document.createElement("div");
        probe.style.cssText = "position:fixed;visibility:hidden;pointer-events:none;height:var(--tabs-h)";
        shell.append(probe);
        floor -= probe.offsetHeight;
        probe.remove();
        const miniPlayer = shell.querySelector<HTMLElement>(":scope > .mini-player")?.getBoundingClientRect();
        if (miniPlayer?.height && miniPlayer.top > top && miniPlayer.left < right && miniPlayer.right > left) {
          floor = Math.min(floor, miniPlayer.top);
        }
      }
      const spaceBelow = floor - bottom;
      const above = menu.scrollHeight + 8 > spaceBelow && top > spaceBelow;
      setBookActionsAbove(above);
      menu.style.maxHeight = `${Math.max(48, (above ? top : spaceBelow) - 16)}px`;
      if (!compactActions) {
        menu.style.left = `${Math.max(16, Math.min(window.innerWidth - menu.offsetWidth - 16, right - menu.offsetWidth))}px`;
        menu.style.top = `${above ? top - menu.offsetHeight - 8 : bottom + 8}px`;
      }
    };
    placeMenu();
    window.addEventListener("resize", placeMenu);
    window.addEventListener("scroll", placeMenu, true);
    return () => { window.removeEventListener("resize", placeMenu); window.removeEventListener("scroll", placeMenu, true); };
  }, [bookActionsOpen, giftSending, compactActions]);
  useEffect(() => {
    if (!bookActionsOpen) return;
    const closeOutside = (event: Event) => {
      if (event.target instanceof Node && !bookActionsRef.current?.contains(event.target) && !bookActionsMenuRef.current?.contains(event.target)) {
        setBookActionsOpen(false);
      }
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setBookActionsOpen(false);
        bookActionsRef.current?.querySelector<HTMLButtonElement>(".book-action-more")?.focus();
      }
    };
    document.addEventListener("pointerdown", closeOutside);
    document.addEventListener("focusin", closeOutside);
    document.addEventListener("keydown", closeOnEscape);
    return () => {
      document.removeEventListener("pointerdown", closeOutside);
      document.removeEventListener("focusin", closeOutside);
      document.removeEventListener("keydown", closeOnEscape);
    };
  }, [bookActionsOpen]);

  // Phones and the native apps set these actions as a rail of round buttons
  // with fixed places; a wide browser window keeps them as labelled chips.
  const chip = compactActions ? "book-action" : "download-btn";
  const menuItem = compactActions ? "book-action-item" : "download-btn";
  const actionIcon = compactActions ? 20 : 13;
  const actionFace = (icon: ReactNode, label: string, chipLabel = label) => compactActions ? (
    <>
      <span className="book-action-dot">{icon}</span>
      <span className="book-action-label">{label}</span>
    </>
  ) : (
    <>
      {icon}
      <span>{chipLabel}</span>
    </>
  );
  let readAction: ReactNode = null;
  let storageAction: ReactNode = null;
  let completionAction: ReactNode = null;
  let resetAction: ReactNode = null;
  let editAction: ReactNode = null;
  let koboExportAction: ReactNode = null;
  let epubAction: ReactNode = null;
  let syncAction: ReactNode = null;
  let syncFailure: string | null = null;
  if (selectedBook) {
    const downloaded = downloadedBookIds.has(selectedBook.id);
    const finished = selectedBook.progress?.status === "finished";
    const completionPending = completionPendingBookId === selectedBook.id;
    const canEdit = capabilities.metadataEditing && selectedBook.source !== "device";
    const canAddEpub = (capabilities.uploads || (native && selectedBook.source === "device"))
      && selectedBook.readingFile?.extension !== "epub";
    const addEpub = () => {
      haptic("light");
      setEbookUploadBook(selectedBook);
      setEbookUploadFile(null);
      setEbookUploadError(null);
    };
    const { syncJobForBook, syncJobRunning, syncProgressPercent } = describeSyncJob({ selectedBook, syncJob });
    const syncPaused = syncJobForBook?.status === "paused";
    const syncState = syncPaused ? "Paused" : syncJobForBook?.status === "queued" ? "Queued" : "Syncing";
    const syncLabel = syncState !== "Syncing" ? `Sync ${syncState.toLowerCase()}`
      : syncProgressPercent === null ? "Syncing" : `Syncing ${syncProgressPercent}%`;
    const synced = !syncJobRunning && selectedReadAlongMode === "sentence";
    const syncDescription = !selectedBook.readingFile ? "" : syncJobRunning ? `, ${syncLabel.toLowerCase()}` : synced ? ", synced" : "";
    syncFailure = syncJobError ?? (syncJobForBook ? jobProblem(syncJobForBook)?.title ?? null : null);

    readAction = readalongAvailable ? (
      <button
        className={`${chip} book-action-read ${readalongOpen ? "active" : ""}`}
        type="button"
        onClick={() => {
          haptic("light");
          if (readalongOpen) closeReadalong();
          else openReadalong(selectedBook);
        }}
        aria-pressed={readalongOpen}
        aria-label={`${readalongOpen ? "Close" : "Open"} ${selectedBook.readingFile ? "read along" : "extras"} for ${selectedBook.title}${syncDescription}`}
        title={`${readalongOpen ? "Close" : "Open"} ${selectedBook.readingFile ? "ebook reader" : "extras"}${syncDescription}`}
      >
        {selectedBook.readingFile
          ? actionFace(
            <>
              {/* The ring fills as the narration is synced and stays whole once it is. */}
              {compactActions && (syncJobRunning || synced) ? (
                <SyncRing percent={synced ? 100 : syncProgressPercent} state={synced ? "synced" : syncPaused ? "paused" : "syncing"} />
              ) : null}
              {!compactActions && syncJobRunning && !syncPaused
                ? <LoaderCircle size={actionIcon} className="spin-icon" />
                : <BookOpen size={actionIcon} />}
            </>,
            syncJobRunning ? syncState : "Read along",
            syncJobRunning ? `Read along · ${syncLabel}` : "Read along"
          )
          : actionFace(<Images size={actionIcon} />, "Extras")}
      </button>
    ) : compactActions && readalongEnabled && canAddEpub ? (
      <button className="book-action book-action-read is-unavailable" type="button" onClick={addEpub}
        aria-label={`No ebook. Add an EPUB for ${selectedBook.title}`} title="Add a matching EPUB">
        {actionFace(<BookOpen size={actionIcon} />, "No ebook")}
      </button>
    ) : compactActions ? (
      <span className="book-action book-action-read is-unavailable">
        {actionFace(<BookOpen size={actionIcon} />, readalongEnabled ? "No ebook" : "Reader off")}
      </span>
    ) : null;

    storageAction = selectedBook.deviceBookId ? (
      <span className={`${chip} book-action-storage active device-status`} aria-label="Imported from this device" title="Imported from this device">
        {actionFace(<FolderOpen size={actionIcon} />, "On device")}
      </span>
    ) : demoMode ? (
      <span className={`${chip} book-action-storage active device-status`} aria-label="Included with the on-device demo" title="Included with the on-device demo">
        {actionFace(compactActions ? <Check size={actionIcon} /> : <CircleCheck size={actionIcon} />, "On device")}
      </span>
    ) : (Capacitor.isNativePlatform() || downloaded || selectedDownload) && (capabilities.downloads || downloaded || selectedDownload) ? (
      <button
        className={`${chip} book-action-storage ${downloaded ? "active" : ""} ${selectedDownload ? "downloading" : ""}`}
        type="button"
        onClick={() => {
          haptic("light");
          void (selectedDownload
            ? cancelOfflineDownload(selectedBook)
            : downloaded
              ? removeOfflineDownload(selectedBook)
              : downloadForOffline(selectedBook));
        }}
        aria-label={
          selectedDownload
            ? `Cancel device download of ${selectedBook.title}`
            : downloaded
              ? `Remove ${selectedBook.title} from this device`
              : `Download ${selectedBook.title} to this device for offline playback`
        }
        title={selectedDownload
          ? "Cancel device download"
          : downloaded
            ? "Remove from device; keep the server copy"
            : "Download to this device for offline listening"}
      >
        {selectedDownload ? actionFace(
          compactActions ? (
            <>
              {/* The ring runs round the button itself; the square is what a tap does. */}
              {selectedDownload.fraction !== null ? (
                <svg className="book-action-progress" viewBox="0 0 56 56" aria-hidden="true">
                  <circle cx="28" cy="28" r="27" pathLength={100}
                    strokeDasharray={`${Math.max(2, Math.min(100, selectedDownload.fraction * 100))} 100`} />
                </svg>
              ) : null}
              <Square size={14} fill="currentColor" />
            </>
          ) : <DownloadRing fraction={selectedDownload.fraction} />,
          selectedDownload.fraction === null ? "Waiting" : `${Math.round(selectedDownload.fraction * 100)}%`,
          "Cancel download"
        ) : downloaded
          ? actionFace(compactActions ? <Check size={actionIcon} /> : <CircleCheck size={actionIcon} />, "On device")
          : actionFace(<Download size={actionIcon} />, "Download", "Download to device")}
      </button>
    ) : capabilities.bookArchive ? (
      <a
        className={`${chip} book-action-storage`}
        href={bookDownloadUrl(selectedBook.id)}
        download
        aria-label={`Download ${selectedBook.title} as zip`}
        title="Download book as ZIP"
      >
        {actionFace(<Download size={actionIcon} />, "Download", "Download ZIP")}
      </a>
    ) : compactActions ? (
      <span className="book-action book-action-storage is-unavailable" title="Downloads are not available for this book">
        {actionFace(<Download size={actionIcon} />, "Stream only")}
      </span>
    ) : null;

    completionAction = (
      <button
        className={`${menuItem} book-action-completion ${finished ? "active" : ""}`}
        type="button"
        onClick={() => {
          haptic("light");
          requestBookCompletion(selectedBook, !finished);
        }}
        disabled={completionPending}
        aria-pressed={finished}
        aria-label={finished ? `Mark ${selectedBook.title} unfinished` : `Mark ${selectedBook.title} finished`}
        title={finished ? "Mark unfinished" : "Mark finished"}
      >
        {completionPending
          ? <LoaderCircle size={actionIcon} className="spin-icon" />
          : <CircleCheck size={actionIcon} />}
        <span>{finished ? "Mark unfinished" : "Mark finished"}</span>
      </button>
    );

    resetAction = selectedBook.progress && selectedBook.progress.status !== "notStarted" ? (
      <button
        className={`${menuItem} book-action-reset`}
        type="button"
        onClick={() => markBookUnplayed(selectedBook)}
        disabled={completionPending}
        aria-label={`Mark ${selectedBook.title} as unplayed and reset listening progress`}
        title="Mark unplayed and reset listening progress"
      >
        {completionPending ? <LoaderCircle size={actionIcon} className="spin-icon" /> : <RotateCcw size={actionIcon} />}
        <span>Mark unplayed</span>
      </button>
    ) : null;

    editAction = canEdit ? (
      <button
        className={`${chip} book-action-edit`}
        type="button"
        onClick={() => {
          haptic("light");
          openMetadataEditor(selectedBook);
        }}
        aria-label={`Edit info for ${selectedBook.title}`}
        title="Edit book info"
      >
        {actionFace(<Pencil size={actionIcon} />, "Edit", "Edit info")}
      </button>
    ) : compactActions ? (
      <span className="book-action book-action-edit is-unavailable" title="Editing is not available for this book">
        {actionFace(<Pencil size={actionIcon} />, "Edit")}
      </span>
    ) : null;

    if (capabilities.downloads && selectedBook.source !== "device" &&
      selectedBook.readingFile?.extension === "epub" && selectedBook.syncFile?.readalongExportUrl) {
      koboExportAction = (
        <button type="button" className={menuItem} onClick={() => {
          if (compactActions) bookActionsRef.current?.querySelector<HTMLButtonElement>(".book-action-more")?.focus();
          setBookActionsOpen(false);
          setKoboBookId(selectedBook.id);
        }}>
          <Usb size={actionIcon} /><span>Send to Kobo</span>
        </button>
      );
    }

    epubAction = canAddEpub ? (
      <button
        className={`${menuItem} book-action-epub`}
        type="button"
        onClick={addEpub}
        aria-label={`Add matching EPUB for ${selectedBook.title}`}
        title="Add a matching EPUB"
      >
        <BookOpen size={actionIcon} />
        <span>Add EPUB</span>
      </button>
    ) : null;

    // The wide chip already says how far a running sync has got.
    syncAction = readalongEnabled && canGenerateSync && !selectedSyncPrecise && (compactActions || !syncJobRunning) ? (
      <button
        className={`${menuItem} book-action-sync`}
        type="button"
        disabled={syncJobRunning}
        onClick={() => {
          haptic("light");
          void startSyncGeneration(selectedBook);
        }}
        title="Match the narration to the ebook so the text follows along"
      >
        {syncJobRunning && !syncPaused ? <LoaderCircle size={actionIcon} className="spin-icon" /> : <Sparkles size={actionIcon} />}
        <span>{syncJobRunning ? syncLabel : "Sync now"}</span>
      </button>
    ) : null;
  }

  const nativeSubjects = native && selectedBook ? (
    <>
      {selectedBook.metadata.series ? (
        <span>{selectedBook.metadata.series}{selectedBook.metadata.seriesPosition ? ` · #${selectedBook.metadata.seriesPosition}` : ""}</span>
      ) : null}
      {tagsForBook(selectedBook).map((tag) => (
        <span className="metadata-custom-tag" key={tag.name}>
          {tag.name}{tag.position ? ` · #${tag.position}` : ""}
        </span>
      ))}
      {selectedBook.publishedDate ? <span>{displayPublishedDate(selectedBook.publishedDate)}</span> : null}
      {selectedBook.metadata.publisher ? <span>{selectedBook.metadata.publisher}</span> : null}
      {selectedBook.genres.slice(0, 2).map((genre) => <span key={genre}>{genre}</span>)}
    </>
  ) : null;

  const bookPageMasthead = (
    <>
      {/* On the shelf tab the details page is a child page of the library
          list, so it always needs its own way back — even with nothing
          playing. "Back to Now Playing" still requires a playing book. */}
      {nativePlayerView !== "now" && !closeShelfBook && (playbackBook || (native && nativeTab === "shelf")) ? (
        <button
          type="button"
          className="native-player-return"
          onClick={() => {
            if (native && nativeTab === "shelf") {
              returnToLibrary();
              return;
            }
            haptic("light");
            withWebViewTransition(() => openPlaybackView("now"));
          }}
        >
          {native && nativeTab === "shelf" ? (
            <><span className="native-player-return-icon"><ChevronLeft size={21} /></span><span>{bookPageFromListening ? "Back to Listening" : "Back to Library"}</span></>
          ) : (
            <><span className="native-player-return-icon"><ChevronLeft size={21} /></span><span>Back to Now Playing</span></>
          )}
        </button>
      ) : null}
      <div className="folio">
        <span>Vol. I <span className="dot">·</span> The Reading Room</span>
        <span>Folio {String(activeTrackIndex + 1).padStart(3, "0")} / {String(selectedBook?.tracks.length ?? 0).padStart(3, "0")}</span>
      </div>
      {closeShelfBook ? (
        <button type="button" className="icon-button shelf-book-close" aria-label="Close book details" data-modal-initial-focus onClick={closeShelfBook}>
          <X size={18} />
        </button>
      ) : null}
    </>
  );

  return (
    <section
      className={`player-pane native-player-view-${nativePlayerView} ${
        isViewingPlayingBook && currentTrack ? "has-native-player" : ""
      } ${
        nativeTab === "reading" && usesFoldLayout(playbackFold) && playbackFold.fold?.axis === "horizontal"
          ? "" : "fit-playback"
      }`}
      ref={playerPaneRef}
      {...(closeShelfBook ? { role: "dialog", "aria-modal": true, "aria-label": selectedBook?.title } : {})}
      onScroll={handlePlayerPaneScroll}
      onTouchStart={beginBookDetailsBackSwipe}
      onTouchEnd={finishBookDetailsBackSwipe}
      onTouchCancel={() => { bookDetailsSwipeStartRef.current = null; }}
    >
      {native && nativeTab === "shelf" && nativePlayerView === "details" && selectedBook ? (
        <CompactNavBar scroller={playerPaneRef} threshold={90} title={selectedBook.title} backLabel={bookPageFromListening ? "Listening" : "Library"} onBack={returnToLibrary} />
      ) : null}
      <button
        type="button"
        className="library-open-btn"
        aria-label="Open library"
        onClick={onBrowseLibrary}
      >
        <Library size={16} />
        <span>Library</span>
      </button>
      {/* The details view stands on its own: every block that needs a live
          track is already gated on `isViewingPlayingBook`, so a book opened
          from the shelf with nothing playing renders its preview + "Begin
          this reading" instead of falling through to the empty player. The
          empty player stays for the "now" view, which has nothing to show
          until playback starts. */}
      {selectedBook && (currentTrack || nativePlayerView !== "now") ? (
        <>
          {isViewingPlayingBook && nativePlayerView === "now" && playbackBook && currentTrack ? (
            <section className="native-now-playing" aria-label="Now playing">
              {/* The halves group the stack for a foldable phone, which sets
                  them either side of its fold. Everywhere else they take no
                  box and their children lay out in the card's grid. */}
              <div className="native-now-half native-now-lead">
                <div className="native-now-artwork" ref={nowArtworkRef}>
                  <CoverArt book={playbackBook} size="large" />
                  {clips.visible ? (
                    <button type="button" className={`native-cover-clip${clips.lastSavedId && !clips.error ? " saved" : ""}`} aria-label="Save a clip of the last 30 seconds and the next 10" title="Save a clip: the last 30 seconds and the next 10" onClick={clips.saveMoment}>
                      {clips.lastSavedId && !clips.error ? <Check size={17} aria-hidden="true" /> : <Scissors size={17} aria-hidden="true" />}
                      <span aria-hidden="true">{clips.lastSavedId && !clips.error ? "Saved" : "Clip"}</span>
                    </button>
                  ) : null}
                  {clips.visible && (clips.error || clips.lastSavedId) ? (
                    <button type="button" className="native-cover-clip-notice" aria-label={clips.error ? `${clips.error} Open clips` : "Clip saved. Open clips"} onClick={() => openBookClips(playbackBook)}>
                      <span role="status">{clips.error ? "Clip not saved" : "Clip saved"}</span>
                      <span className="native-cover-clip-notice-action" aria-hidden="true">{clips.error ? "Details" : "Edit"} <ChevronRight size={13} /></span>
                    </button>
                  ) : null}
                </div>

                <div className="native-now-copy">
                  {/* Many books name chapters by number, alone or ahead of a
                      name; the kicker then says nothing the title does not. */}
                  <span className="native-now-kicker">
                    {activeChapter && !new RegExp(`^chapter ${activeChapter.chapterNumber}(?!\\d)`).test(activeChapter.title.trim().toLowerCase())
                      ? `Chapter ${activeChapter.chapterNumber}`
                      : "Now playing"}
                  </span>
                  <h2>{activeChapter?.title ?? currentTrack.title}</h2>
                  <p>{playbackBook.title}</p>
                  <span>{playbackBook.author ?? currentTrack.metadata?.album ?? playbackBook.metadata?.album ?? "Audiobook"}</span>
                </div>
              </div>

              {popOut ? (
                <button
                  type="button"
                  className="native-now-popout"
                  aria-label={popOut.open ? "Bring the player back" : "Pop out player"}
                  title={popOut.open ? "Bring the player back" : "Pop out player"}
                  aria-pressed={popOut.open}
                  onClick={popOut.toggle}
                >
                  <PictureInPicture2 size={18} />
                </button>
              ) : null}

              <div className="native-now-half native-now-controls">
                <div className="native-now-timeline">
                  <ScrubSlider
                    ariaLabel={activeChapter ? `Playback position in ${activeChapter.title}` : "Playback position"}
                    max={activeChapter ? chapterDuration : Math.max(1, sliderMax)}
                    value={activeChapter ? Math.min(chapterElapsed, chapterDuration) : Math.min(position, Math.max(1, sliderMax))}
                    onPreview={setScrubPreview}
                    onCommit={(value) => {
                      if (activeChapter) {
                        seekBookPosition(activeChapter.startSeconds + value);
                      } else {
                        seekTo(value);
                      }
                    }}
                  />
                  <div className="native-now-time-row">
                    <span>{formatTime(scrubbedElapsed)}</span>
                    <span>
                      {activeChapter
                        ? `−${formatTime(listeningSeconds(chapterDuration - scrubbedElapsed, speed))}`
                        : `−${formatTime(listeningSeconds(sliderMax - scrubbedElapsed, speed))}`}
                    </span>
                  </div>
                  {displayBookRemainingSeconds !== null && bookCompletionPercent !== null ? (
                    <div
                      className="book-time-row"
                      aria-label={`${formatTime(displayBookRemainingSeconds)} remaining in the book, ${bookCompletionPercent}% complete`}
                    >
                      {/* Book time reads in hours and minutes, as on the shelf;
                          the clock format stays with the chapter above. */}
                      <span>{formatDurationLabel(displayBookRemainingSeconds)} left in book</span>
                      <span>{bookCompletionPercent === 0 && position > 0 ? "<1" : bookCompletionPercent}% complete</span>
                    </div>
                  ) : null}
                </div>

                <div className="native-now-transport">
                  {activeChapter ? (
                    <button
                      type="button"
                      className="native-now-chapter"
                      aria-label={chapterElapsed > 5 ? "Restart chapter" : "Previous chapter"}
                      onClick={restartOrPreviousChapter}
                      disabled={chapterElapsed <= 5 && !hasPreviousChapter}
                    >
                      <SkipBack size={27} strokeWidth={1.65} />
                      <span>{chapterElapsed > 5 ? "Restart" : "Previous"}</span>
                    </button>
                  ) : null}
                  <button
                    type="button"
                    className="native-now-seek"
                    aria-label="Rewind 15 seconds"
                    onClick={() => seekBy(-15)}
                  >
                    <RotateCcw size={24} strokeWidth={1.7} />
                    <span>15s</span>
                  </button>
                  <button
                    type="button"
                    className={`native-now-play${playPending ? " play-pending" : ""}`}
                    aria-label={playPending ? "Cancel play" : isPlaying ? "Pause" : "Play"}
                    aria-busy={playPending}
                    onClick={togglePlayback}
                  >
                    {isPlaying || playPending ? <Pause size={39} fill="currentColor" /> : <Play size={39} fill="currentColor" />}
                    {playPending ? <span className="play-pending-ring" aria-hidden="true" /> : null}
                  </button>
                  <button
                    type="button"
                    className="native-now-seek"
                    aria-label="Forward 30 seconds"
                    onClick={() => seekBy(30)}
                  >
                    <RotateCw size={24} strokeWidth={1.7} />
                    <span>30s</span>
                  </button>
                  {activeChapter ? (
                    <button
                      type="button"
                      className="native-now-chapter"
                      aria-label="Next chapter"
                      onClick={nextChapter}
                      disabled={!hasNextChapter}
                    >
                      <SkipForward size={27} strokeWidth={1.65} />
                      <span>Next</span>
                    </button>
                  ) : null}
                </div>

                <div className="native-now-utility">
                  <button
                    type="button"
                    onClick={() => openNativePlayerSheet("speed")}
                  >
                    <Gauge size={16} /> <span className="native-now-speed">{speed}×</span>
                  </button>
                  <button type="button" onClick={() => {
                    setSleepCustomOpen(false);
                    setSleepCustomDraft("");
                    openNativePlayerSheet("sleep");
                  }}>
                    <Timer size={16} /> <span>{sleepAtChapterEnd ? "End of chapter" : sleepRemaining > 0 ? `${Math.ceil(sleepRemaining / 60)}m left` : "Sleep timer"}</span>
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      if (playbackBook) setSelectedBookId(playbackBook.id);
                      openNativePlayerSheet("details");
                    }}
                  >
                    <Bookmark size={16} /> Details
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      if (playbackBook) setSelectedBookId(playbackBook.id);
                      openNativePlayerSheet("chapters");
                    }}
                  >
                    <ListMusic size={16} /> Chapters
                  </button>
                  {readalongEnabled && playbackBook?.readingFile ? (
                    <button
                      type="button"
                      className={`native-now-read ${readalongOpen ? "active" : ""}`}
                      aria-pressed={readalongOpen}
                      onClick={() => {
                        haptic("light");
                        if (readalongOpen) closeReadalong();
                        else openReadalong(playbackBook);
                      }}
                    >
                      <BookOpen size={16} /> Read along
                    </button>
                  ) : null}
                </div>
              </div>

              {!native ? (
                <div className="web-now-extras">
                  <section className="web-now-panel web-now-about" aria-labelledby="web-now-about-title">
                    <header className="web-now-panel-head">
                      <div>
                        <span className="web-now-panel-kicker"><ScrollText size={13} /> Edition</span>
                        <h3 id="web-now-about-title">About this book</h3>
                      </div>
                      <button type="button" onClick={() => openNativePlayerSheet("details")}>View details</button>
                    </header>
                    <p>
                      {playbackDescription
                        ?? `${playbackBook.title}${playbackBook.author ? ` by ${playbackBook.author}` : ""}${playbackBook.narrator ? `, narrated by ${playbackBook.narrator}` : ""}.`}
                    </p>
                    <div className="web-now-tags" aria-label="Book metadata">
                      {playbackBook.publishedDate ? <span>{displayPublishedDate(playbackBook.publishedDate)}</span> : null}
                      {playbackBook.metadata.publisher ? <span>{playbackBook.metadata.publisher}</span> : null}
                      {playbackBook.genres.slice(0, 3).map((genre) => <span key={genre}>{genre}</span>)}
                    </div>
                  </section>

                  <section className="web-now-panel web-now-session" aria-labelledby="web-now-session-title">
                    <header className="web-now-panel-head">
                      <div>
                        <span className="web-now-panel-kicker"><Headphones size={13} /> Session</span>
                        <h3 id="web-now-session-title">Listening progress</h3>
                      </div>
                      <strong>{bookCompletionPercent ?? 0}%</strong>
                    </header>
                    <div className="web-now-progressbar" role="img" aria-label={`${bookCompletionPercent ?? 0}% complete`}>
                      <span style={{ width: `${bookCompletionPercent ?? 0}%` }} />
                    </div>
                    <dl className="web-now-facts">
                      <div>
                        <dt>Remaining</dt>
                        <dd>{displayBookRemainingSeconds !== null ? formatDurationLabel(displayBookRemainingSeconds) ?? formatTime(displayBookRemainingSeconds) : "—"}</dd>
                      </div>
                      <div>
                        <dt>Runtime</dt>
                        <dd>{formatDurationLabel(bookDuration) ?? formatTime(bookDuration)}</dd>
                      </div>
                      <div>
                        <dt>Chapter</dt>
                        <dd>{activeChapter ? `${activeChapter.chapterNumber} of ${chapterSegments.length}` : "—"}</dd>
                      </div>
                    </dl>
                    <label className="web-now-volume" htmlFor="web-now-volume">
                      <span><Volume2 size={13} /> Volume</span>
                      <input
                        id="web-now-volume"
                        type="range"
                        min="0"
                        max="1"
                        step="0.01"
                        value={volume}
                        onChange={(event) => setVolume(Number(event.currentTarget.value))}
                      />
                      <strong>{Math.round(volume * 100)}%</strong>
                    </label>
                  </section>

                  <section className="web-now-panel web-now-up-next" aria-labelledby="web-now-up-next-title">
                    <header className="web-now-panel-head">
                      <div>
                        <span className="web-now-panel-kicker"><ListMusic size={13} /> Contents</span>
                        <h3 id="web-now-up-next-title">Up next</h3>
                      </div>
                      <button type="button" onClick={() => openNativePlayerSheet("chapters")}>All chapters</button>
                    </header>
                    {upcomingChapters.length > 0 ? (
                      <div className="web-now-chapter-list">
                        {upcomingChapters.map((chapter) => (
                          <button type="button" key={chapter.id} onClick={() => jumpToChapterFromSheet(chapter)}>
                            <span>{String(chapter.chapterNumber).padStart(2, "0")}</span>
                            <strong>{chapter.title}</strong>
                            <em>{formatTime(chapter.durationSeconds)}</em>
                            <ChevronRight size={15} />
                          </button>
                        ))}
                      </div>
                    ) : (
                      <p className="web-now-end-copy">You’re in the final chapter of this book.</p>
                    )}
                  </section>
                </div>
              ) : null}
            </section>
          ) : null}
          {native ? bookPageMasthead : <div className="book-page-masthead">{bookPageMasthead}</div>}

          {koboBookId === selectedBook.id && selectedBook.syncFile?.readalongExportUrl && createPortal(
            <DeferredView>
              <KoboExportDialog bookId={selectedBook.id} title={selectedBook.title} path={selectedBook.syncFile.readalongExportUrl} onClose={() => setKoboBookId(null)} />
            </DeferredView>, document.body
          )}
          {giftOpen && giftSending && selectedBook.source !== "device" ? createPortal(
            <DeferredView>
              <GiftShareDialog key={selectedBook.id} bookId={selectedBook.id} alignmentReady={GIFT_ALIGNMENT_IMPORT_ENABLED} onClose={() => setGiftOpen(false)} />
            </DeferredView>, document.body
          ) : null}
          <div className="book-heading">
            <div className="book-cover-column">
              <CoverArt book={selectedBook} size="large" />
              {openBookPreview && selectedBook.source !== "device" && selectedBook.tracks.length > 0 ? (
                <BookPreviewBar key={selectedBook.id} book={selectedBook} active={previewBookId === selectedBook.id}
                  downloaded={downloadedBookIds.has(selectedBook.id)}
                  onStart={() => openBookPreview(selectedBook)} onStop={stopBookPreview}
                  onContinue={position => continueBookPreview(selectedBook, position)} />
              ) : null}
              {/* The iPad shows the subjects here, where the cover column
                  ended well above the title column (stylesheet). */}
              {native ? <div className="metadata-strip book-cover-subjects">{nativeSubjects}</div> : null}
            </div>
            <div className="meta">
              <div className="heading-top">
                <span className="eyebrow">
                  <Bookmark size={13} /> {isViewingPlayingBook ? "Now Reading" : "Book Details"}
                </span>
                <div className={`heading-actions book-detail-actions ${compactActions ? "is-compact" : ""}`} ref={bookActionsRef}>
                  {compactActions ? (
                    <div className="book-action-bar">
                      <div className="book-action-rail">
                        {readAction}
                        {storageAction}
                        {editAction}
                        <button className="book-action book-action-more" type="button"
                          aria-label="More book actions" aria-expanded={bookActionsOpen} aria-controls={bookActionsId}
                          onClick={() => {
                            if (!bookActionsOpen && selectedBook.source !== "device") void retryBookGiftsStatus();
                            setBookActionsOpen(open => !open);
                          }}>
                          <span className="book-action-dot"><Ellipsis size={actionIcon} /></span>
                          <span className="book-action-label">More</span>
                        </button>
                      </div>
                      <div ref={bookActionsMenuRef} id={bookActionsId} role="group" aria-label="Book actions"
                        className={`book-action-menu ${bookActionsOpen ? "is-open" : ""} ${bookActionsAbove ? "opens-up" : ""}`}
                        onClick={event => {
                          if (event.target instanceof Element && event.target.closest("button")) setBookActionsOpen(false);
                        }}>
                        <GiftShareAction enabled={giftSending && selectedBook.source !== "device"} onOpen={() => {
                          setBookActionsOpen(false);
                          bookActionsRef.current?.querySelector<HTMLButtonElement>(".book-action-more")?.focus();
                          setGiftOpen(true);
                        }} />
                        {koboExportAction}
                        {syncAction}
                        {completionAction}
                        {resetAction}
                        {epubAction}
                      </div>
                    </div>
                  ) : (
                    <>
                      {editAction}
                      {epubAction}
                      {completionAction}
                      {resetAction}
                      {readAction}
                      {syncAction}
                      {storageAction}
                      {koboExportAction}
                      {giftSending && selectedBook.source !== "device" ? <div className="book-action-overflow">
                        <button type="button" className="download-btn book-action-more" aria-label="More book actions" aria-expanded={bookActionsOpen} aria-controls={bookActionsId} onClick={() => setBookActionsOpen(open => !open)}><Ellipsis size={13} /> More</button>
                        {createPortal(<div ref={bookActionsMenuRef} id={bookActionsId} role="group" aria-label="Book actions" className={`book-action-menu is-desktop ${bookActionsOpen ? "is-open" : ""}`}>
                          <GiftShareAction enabled={giftSending} onOpen={() => {
                            setBookActionsOpen(false);
                            bookActionsRef.current?.querySelector<HTMLButtonElement>(".book-action-more")?.focus();
                            setGiftOpen(true);
                          }} />
                        </div>, document.body)}
                      </div> : null}
                    </>
                  )}
                  {playbackError ? <span className="download-status">{playbackError}</span> : null}
                  {syncFailure ? <span className="download-status" role="alert">{syncFailure}</span> : null}
                  {completionError?.bookId === selectedBook.id ? (
                    <span className="download-status" role="alert">
                      {completionError.message}
                    </span>
                  ) : null}
                </div>
              </div>
              {/* The web sets the title in one of three sizes by its length, in
                  a box of fixed height, so a long title neither pushes the rest
                  of the page down nor needs a different layout. */}
              <h2 data-length={titleLengthClass(selectedBook.title)}>
                <span>{selectedBook.title}</span>
              </h2>
              {/* The playing book's page leads back to the player too, so every book
                  page has one clear listening action. */}
              <div className="book-quick-start">
                <button
                  type="button"
                  className="book-quick-play"
                  aria-label={isViewingPlayingBook ? "Return to Now Playing" : `Play ${selectedBook.title}`}
                  onClick={() => {
                    if (isViewingPlayingBook) scrollToPlayer();
                    else void playSelectedBook(selectedBook);
                  }}
                >
                  <span className="book-quick-play-icon">
                    {isViewingPlayingBook ? <Headphones size={20} /> : <Play size={20} fill="currentColor" />}
                  </span>
                  <span className="book-quick-play-copy">
                    <strong>
                      {isViewingPlayingBook
                        ? "Return to Now Playing"
                        : selectedBook.progress?.status === "inProgress"
                        ? "Resume this book"
                        : selectedBook.progress?.status === "finished"
                          ? "Read it again"
                          : "Begin this reading"}
                    </strong>
                    <small>
                      {selectedBook.progress?.status === "inProgress"
                        && formatDurationLabel(selectedBook.progress.remainingSeconds)
                        ? `${formatDurationLabel(selectedBook.progress.remainingSeconds)} left`
                        : formatDurationLabel(selectedBook.durationSeconds ?? durationFromTracks(selectedBook)) ?? "Start from the beginning"}
                    </small>
                  </span>
                </button>
                {/* A book in progress is already in Up Next. */}
                {selectedBook.progress?.status !== "inProgress" ? (
                  <button
                    type="button"
                    className="book-quick-return book-quick-queue"
                    aria-pressed={selectedBookQueued}
                    aria-label={selectedBookQueued ? `Remove ${selectedBook.title} from Up Next` : `Add ${selectedBook.title} to Up Next`}
                    onClick={() => {
                      haptic("light");
                      setQueueSaveFailed(!saveQueueIds(selectedBookQueued
                        ? queueIds.filter(id => id !== selectedBook.id)
                        : [...queueIds, selectedBook.id]));
                    }}
                  >
                    {selectedBookQueued ? <Check size={14} /> : <Plus size={14} />}
                    <span>{selectedBookQueued ? "In Up Next" : "Add to Up Next"}</span>
                    {selectedBookQueued ? <X className="book-quick-queue-remove" size={14} aria-hidden="true" /> : null}
                  </button>
                ) : null}
                {queueSaveFailed ? (
                  <span className="download-status" role="alert">Up Next could not be saved. Check available device storage and try again.</span>
                ) : null}
                {/* The web mini player already shows what is playing. */}
                {native && playbackBook && playbackBook.id !== selectedBook.id ? (
                  <button type="button" className="book-quick-return book-quick-now-playing" onClick={scrollToPlayer}>
                    <Headphones size={14} />
                    <span>Now playing <em>{playbackBook.title}</em></span>
                  </button>
                ) : null}
              </div>
              <BookCredits
                key={selectedBook.id}
                author={selectedBook.author}
                narrator={selectedBook.narrator}
                trackCount={selectedBook.trackCount}
              />
              {native && formatDurationLabel(selectedBook.durationSeconds ?? durationFromTracks(selectedBook)) ? (
                <div className="book-runtime" aria-label="Total runtime">
                  <span className="book-runtime-label">Runtime</span>
                  <span className="book-runtime-value">
                    {formatDurationLabel(selectedBook.durationSeconds ?? durationFromTracks(selectedBook))}
                  </span>
                </div>
              ) : null}
              {/* The foldable shows these with the book's other facts, where the
                  strip below the actions would stand on its own; the stylesheet
                  shows one copy or the other. */}
              {native ? <div className="metadata-strip book-heading-subjects">{nativeSubjects}</div> : null}
              {/* On the web every book gets the same four facts in the same
                  places, blank or not, and the subjects keep to a single
                  scrolling line, so the page holds its shape from one book to
                  the next. */}
              {!native ? (
                <>
                  <div className="book-colophon-frame">
                    <dl className="book-colophon">
                      {[
                        {
                          label: "Series",
                          value: selectedBook.metadata.series
                            ? `${selectedBook.metadata.series}${selectedBook.metadata.seriesPosition ? ` · #${selectedBook.metadata.seriesPosition}` : ""}`
                            : null
                        },
                        { label: "Published", value: displayPublishedDate(selectedBook.publishedDate) },
                        { label: "Publisher", value: selectedBook.metadata.publisher || null },
                        {
                          label: "Runtime",
                          value: formatDurationLabel(selectedBook.durationSeconds ?? durationFromTracks(selectedBook)) ?? null
                        }
                      ].map((fact) => (
                        <div key={fact.label}>
                          <dt>{fact.label}</dt>
                          <dd title={fact.value ?? undefined}>{fact.value ?? "—"}</dd>
                        </div>
                      ))}
                    </dl>
                  </div>
                  <div className="metadata-strip book-subjects">
                    {tagsForBook(selectedBook).map((tag) => (
                      <span className="metadata-custom-tag" key={tag.name}>
                        {tag.name}{tag.position ? ` · #${tag.position}` : ""}
                      </span>
                    ))}
                    {selectedBook.genres.map((genre) => <span key={genre}>{genre}</span>)}
                  </div>
                </>
              ) : null}
            </div>
          </div>

          {/* Only a download with something missing needs a word here; the
              storage action already says the book is on the device. */}
          {selectedBook.source !== "device" && !demoMode && downloadedBookIds.has(selectedBook.id)
            && offlineReadinessNeedsAttention(readiness[selectedBook.id]) ? (
            <section className="book-offline-files" aria-label="Offline files">
              <OfflineBookReadiness book={selectedBook} readiness={readiness[selectedBook.id]} />
              {capabilities.downloads && !!readiness[selectedBook.id]?.missingFiles.length ? (
                <>
                  <button type="button" className="download-btn" disabled={!!selectedDownload || !online}
                    aria-label={`Retry missing files for ${selectedBook.title}`}
                    onClick={() => void retryMissingFiles(selectedBook)}>
                    Retry missing files
                  </button>
                  {!online ? <span className="download-status">Connect to your server to retry missing files.</span> : null}
                </>
              ) : null}
            </section>
          ) : null}
          {downloadStatus?.bookId === selectedBook.id ? (
            <span className="download-status book-download-status" role="status">{downloadStatus.message}</span>
          ) : null}

          {native ? <div className="metadata-strip">{nativeSubjects}</div> : null}

          {/* Your own reaction sits alongside everyone else's. */}
          {(selectedBook.progress?.status === "finished" && capabilities.clips && selectedBook.source !== "device") || selectedSharedReaders.length > 0 ? (
            <div className="book-reactions">
              {selectedBook.progress?.status === "finished" && capabilities.clips && selectedBook.source !== "device" ? (
                <BookRatingRow bookId={selectedBook.id} title={selectedBook.title} />
              ) : null}

              {selectedSharedReaders.length > 0 ? (
                <section className="shared-readers" aria-label="Other listeners">
                  <span className="section-label"><Users size={13} /> Also read by</span>
                  <ul>
                    {selectedSharedReaders.map((reader) => (
                      <li key={reader.userId} className={reader.status}>
                        <span className="shared-reader-name">{reader.username}</span>
                        <span className="shared-reader-status">{readerStatusLabel(reader)}</span>
                        {reader.rating ? (
                          <span className={`shared-reader-rating rating-${reader.rating}`} title={RATING_LABELS[reader.rating]}>
                            <RatingIcon rating={reader.rating} size={13} />
                            <span className="sr-only">{RATING_LABELS[reader.rating]}</span>
                          </span>
                        ) : null}
                      </li>
                    ))}
                  </ul>
                </section>
              ) : null}
            </div>
          ) : null}

          {selectedDescription ? (
            <div className="book-description-wrap">
              <p
                className={`book-description ${descriptionCanExpand && !descriptionExpanded ? "clamped" : ""}`}
                id="selected-book-description"
              >
                {selectedDescription}
              </p>
              {descriptionCanExpand ? (
                <button
                  type="button"
                  className="book-description-toggle"
                  aria-controls="selected-book-description"
                  aria-expanded={descriptionExpanded}
                  onClick={() => {
                    haptic("light");
                    setDescriptionExpanded((expanded) => !expanded);
                  }}
                >
                  {descriptionExpanded ? "Less" : "More"}
                </button>
              ) : null}
            </div>
          ) : null}

          {renderChapterNotes(selectedBook)}

          {demoMode ? <DemoMediaCredits /> : null}

          {!native && !readalongOpen && readalongAvailable ? (
            <section className={`readalong-invite ${selectedBook.readingFile ? "" : "extras"}`} aria-label="Read along">
              <span className="readalong-invite-icon" aria-hidden="true">
                {selectedBook.readingFile ? <BookOpen size={22} strokeWidth={1.4} /> : <Images size={22} strokeWidth={1.4} />}
              </span>
              <div className="readalong-invite-copy">
                <strong>
                  {selectedBook.readingFile
                    ? selectedHasExtras
                      ? "Read along with the ebook — extras included"
                      : "Read along with the ebook"
                    : "Extras included with this book"}
                </strong>
                <span>
                  {selectedBook.readingFile && selectedReadAlongMode
                    ? `${READ_ALONG_MODE_LABELS[selectedReadAlongMode].title}. ${READ_ALONG_MODE_LABELS[selectedReadAlongMode].detail}`
                    : [
                        selectedCompanionGroups.supplements.length > 0
                          ? `${selectedCompanionGroups.supplements.length} picture ${selectedCompanionGroups.supplements.length === 1 ? "document" : "documents"}`
                          : null,
                        selectedCompanionGroups.images.length > 0
                          ? `${selectedCompanionGroups.images.length} ${selectedCompanionGroups.images.length === 1 ? "picture" : "pictures"}`
                          : null
                      ]
                        .filter(Boolean)
                        .join(" · ")}
                </span>
              </div>
              <button
                type="button"
                className="download-btn active"
                onClick={() => {
                  haptic("light");
                  openReadalong(selectedBook);
                }}
              >
                {selectedBook.readingFile ? <BookOpen size={13} /> : <Images size={13} />}
                <span>{selectedBook.readingFile ? "Open reader" : "View extras"}</span>
              </button>
            </section>
          ) : null}

          {readalongPanelElement}

          {isViewingPlayingBook && currentTrack ? (
            <>
              <div className="track-line">
                <span className="title">{currentTrack.title}</span>
                <span className="ordinal">
                  {String(activeTrackIndex + 1).padStart(2, "0")} / {String(selectedBook.tracks.length).padStart(2, "0")}
                </span>
              </div>

              <div className="transport">
                {activeChapter ? (
                  <button
                    className="round-button secondary transport-skip"
                    aria-label={chapterElapsed > 5 ? "Restart chapter" : "Previous chapter"}
                    onClick={restartOrPreviousChapter}
                    disabled={chapterElapsed <= 5 && !hasPreviousChapter}
                  >
                    <SkipBack size={22} strokeWidth={1.7} />
                    <small>{chapterElapsed > 5 ? "Restart" : "Previous"}</small>
                  </button>
                ) : null}
                <button
                  className="round-button secondary transport-skip"
                  aria-label="Rewind 15 seconds"
                  onClick={() => seekBy(-15)}
                >
                  <RotateCcw size={22} strokeWidth={1.7} />
                  <small>15s</small>
                </button>
                <button
                  className={`round-button primary${playPending ? " play-pending" : ""}`}
                  aria-label={playPending ? "Cancel play" : isPlaying ? "Pause" : "Play"}
                  aria-busy={playPending}
                  onClick={togglePlayback}
                >
                  {isPlaying || playPending ? <Pause size={30} fill="currentColor" /> : <Play size={30} fill="currentColor" />}
                  {playPending ? <span className="play-pending-ring" aria-hidden="true" /> : null}
                </button>
                <button
                  className="round-button secondary transport-skip"
                  aria-label="Forward 30 seconds"
                  onClick={() => seekBy(30)}
                >
                  <RotateCw size={22} strokeWidth={1.7} />
                  <small>30s</small>
                </button>
                {activeChapter ? (
                  <button
                    className="round-button secondary transport-skip"
                    aria-label="Next chapter"
                    onClick={nextChapter}
                    disabled={!hasNextChapter}
                  >
                    <SkipForward size={22} strokeWidth={1.7} />
                    <small>Next</small>
                  </button>
                ) : null}
              </div>

              <div className="timeline">
                {activeChapter && chapterSegments.length > 1 ? (
                  <>
                    <div className="chapter-now">
                      <span>{activeChapter.title}</span>
                      <span>
                        Chapter {activeChapter.chapterNumber} / {chapterSegments.length}
                      </span>
                    </div>
                    {chapterSegments.length <= MAX_CHAPTER_SEGMENTS ? (
                      <div className="chapter-segments" aria-label="Book chapter progress">
                        {chapterSegments.map((chapter) => {
                          const isActive = chapter.id === activeChapter.id;
                          const isComplete = bookPosition >= chapter.endSeconds;
                          const fill =
                            isComplete
                              ? 100
                              : isActive
                                ? Math.max(0, Math.min(100, (chapterElapsed / chapterDuration) * 100))
                                : 0;
                          const segmentClass = `chapter-segment ${isActive ? "active" : ""} ${isComplete ? "complete" : ""}`;
                          // On touch the slivers are impossible to hit on
                          // purpose and far too easy to hit by accident —
                          // keep them purely visual there; the chapter list
                          // below handles deliberate jumps.
                          return native ? (
                            <div
                              key={chapter.id}
                              className={segmentClass}
                              style={{ flexGrow: chapter.durationSeconds }}
                              aria-hidden="true"
                            >
                              <span style={{ width: `${fill}%` }} />
                            </div>
                          ) : (
                            <button
                              key={chapter.id}
                              className={segmentClass}
                              style={{ flexGrow: chapter.durationSeconds }}
                              title={`${chapter.title} · ${formatTime(chapter.startSeconds)}`}
                              aria-label={`Jump to ${chapter.title}`}
                              onClick={() => seekBookPosition(chapter.startSeconds, false, false, false, "chapter")}
                            >
                              <span style={{ width: `${fill}%` }} />
                            </button>
                          );
                        })}
                      </div>
                    ) : (
                      <div className="book-progressbar" aria-label="Book progress" role="img">
                        <span
                          style={{
                            width: `${bookDuration > 0 ? Math.min(100, Math.max(0, (bookPosition / bookDuration) * 100)) : 0}%`
                          }}
                        />
                      </div>
                    )}
                  </>
                ) : null}
                {activeChapter ? (
                  <ScrubSlider
                    ariaLabel={`Playback position in ${activeChapter.title}`}
                    max={chapterDuration}
                    value={Math.min(chapterElapsed, chapterDuration)}
                    onPreview={setScrubPreview}
                    onCommit={(value) => seekBookPosition(activeChapter.startSeconds + value)}
                  />
                ) : (
                  <ScrubSlider
                    ariaLabel="Playback position"
                    max={Math.max(1, sliderMax)}
                    value={Math.min(position, Math.max(1, sliderMax))}
                    onPreview={setScrubPreview}
                    onCommit={seekTo}
                  />
                )}
                <div className="time-row">
                  <span className="elapsed">
                    {formatTime(scrubbedElapsed)}
                  </span>
                  <span>
                    {activeChapter ? formatTime(chapterDuration) : formatTime(sliderMax)}
                  </span>
                </div>
                {displayBookRemainingSeconds !== null && bookCompletionPercent !== null ? (
                  <div
                    className="book-time-row"
                    aria-label={`${formatTime(displayBookRemainingSeconds)} remaining in the book, ${bookCompletionPercent}% complete`}
                  >
                    <span>{formatTime(displayBookRemainingSeconds)} left in book</span>
                    <span>{bookCompletionPercent}% complete</span>
                  </div>
                ) : null}
              </div>
            </>
          ) : (
            <div className="book-preview-actions">
              {native ? (
                <button
                  type="button"
                  className="preview-primary"
                  aria-label={`Play ${selectedBook.title}`}
                  onClick={() => void playSelectedBook(selectedBook)}
                >
                  <span className="preview-primary-icon"><Play size={19} fill="currentColor" /></span>
                  <span>
                    {selectedBook.progress?.status === "inProgress"
                      ? `Resume${
                          formatDurationLabel(selectedBook.progress.remainingSeconds)
                            ? ` · ${formatDurationLabel(selectedBook.progress.remainingSeconds)} left`
                            : ""
                        }`
                      : selectedBook.progress?.status === "finished"
                        ? "Read it again"
                        : "Begin this reading"}
                  </span>
                </button>
              ) : (
                <>
                  <button
                    type="button"
                    className="round-button primary"
                    aria-label={`Play ${selectedBook.title}`}
                    onClick={() => void playSelectedBook(selectedBook)}
                  >
                    <Play size={30} fill="currentColor" />
                  </button>
                  <span className="preview-cta">
                    {selectedBook.progress?.status === "inProgress"
                      ? `Resume${
                          formatDurationLabel(selectedBook.progress.remainingSeconds)
                            ? ` · ${formatDurationLabel(selectedBook.progress.remainingSeconds)} left`
                            : ""
                        }`
                      : selectedBook.progress?.status === "finished"
                        ? "Read it again"
                        : "Begin this reading"}
                  </span>
                </>
              )}
              {playbackBook && playbackBook.id !== selectedBook.id ? (
                <button type="button" className="preview-return" onClick={scrollToPlayer}>
                  {native ? (
                    <><Play size={13} fill="currentColor" /><span>Return to <em>{playbackBook.title}</em></span></>
                  ) : (
                    <>Still playing · <em>{playbackBook.title}</em></>
                  )}
                </button>
              ) : null}
            </div>
          )}

          {isViewingPlayingBook ? (
            <div className="controls-grid">
              <section className="control-section">
                <div className="section-label"><Gauge size={13} /> Cadence</div>
                <PlaybackSpeedControl value={speed} onChange={updateSpeed} rotary={native} />
              </section>

              {/* Phones have hardware volume buttons; a second software
                  volume just adds a card. */}
              {!native ? (
                <section className="control-section">
                  <label className="section-label" htmlFor="volume"><Volume2 size={13} /> Volume</label>
                  <input
                    id="volume"
                    type="range"
                    min="0"
                    max="1"
                    step="0.01"
                    value={volume}
                    onChange={(event) => setVolume(Number(event.currentTarget.value))}
                  />
                </section>
              ) : null}

              <section className="control-section">
                <label className="section-label" htmlFor="sleep"><Timer size={13} /> Nightfall</label>
                <select
                  id="sleep"
                  value={sleepCustomOpen ? "custom" : sleepAtChapterEnd ? "chapter" : String(sleepMinutes)}
                  onChange={(event) => {
                    const choice = event.currentTarget.value;
                    if (choice === "custom") {
                      setSleepCustomDraft(sleepMinutes > 0 ? String(sleepMinutes) : "");
                      setSleepCustomOpen(true);
                      return;
                    }
                    if (choice === "chapter") {
                      configureSleepTimer(0, true);
                      return;
                    }
                    configureSleepTimer(Number(choice));
                  }}
                >
                  <option value="0">—</option>
                  {sleepChoices.map((option) => (
                    <option key={option} value={String(option)}>
                      {formatSleepTimerMinutes(option)}
                    </option>
                  ))}
                  {activeChapter || sleepAtChapterEnd ? <option value="chapter">End of chapter</option> : null}
                  <option value="custom">Custom…</option>
                </select>
                {sleepCustomOpen ? (
                  <form className="sleep-custom" onSubmit={startCustomSleepTimer}>
                    <input
                      type="number"
                      autoFocus
                      inputMode="numeric"
                      enterKeyHint="done"
                      min={SLEEP_TIMER_MIN_MINUTES}
                      max={SLEEP_TIMER_MAX_MINUTES}
                      step={1}
                      placeholder="Minutes"
                      aria-label="Custom sleep timer in minutes"
                      value={sleepCustomDraft}
                      onChange={(event) => setSleepCustomDraft(event.currentTarget.value)}
                    />
                    <button type="submit" disabled={sleepCustomMinutes === null}>Set</button>
                    <button type="button" className="sleep-custom-cancel" aria-label="Cancel custom timer" onClick={() => { haptic("light"); setSleepCustomOpen(false); }}><X size={16} /></button>
                  </form>
                ) : null}
                {sleepRemaining > 0 ? <span className="sleep-copy">{formatTime(sleepRemaining)} remaining</span> : null}
                {sleepAtChapterEnd ? <span className="sleep-copy">Stops when this chapter ends</span> : null}
              </section>
            </div>
          ) : null}

          {contentsTabbed ? (
            <div className="book-contents-tabs" role="tablist" aria-label="Book contents">
              {contentsTabs.map((tab, index) => (
                <button type="button" role="tab" key={tab} id={`${contentsId}-${tab}`}
                  aria-selected={contentsTab === tab} aria-controls={`${contentsId}-panel`}
                  tabIndex={contentsTab === tab ? 0 : -1}
                  onKeyDown={(event) => {
                    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
                    event.preventDefault();
                    const count = contentsTabs.length;
                    const next = contentsTabs[event.key === "Home" ? 0 : event.key === "End" ? count - 1
                      : (index + (event.key === "ArrowRight" ? 1 : count - 1)) % count];
                    selectContentsTab(next);
                    document.getElementById(`${contentsId}-${next}`)?.focus();
                  }}
                  onClick={() => { haptic("light"); selectContentsTab(tab); }}>
                  {CONTENTS_TAB_LABELS[tab]}
                  {tab === "clips" && bookClips.clips.length > 0 ? <span className="book-contents-count" aria-hidden="true">{bookClips.clips.length}</span> : null}
                </button>
              ))}
            </div>
          ) : null}
          <div role={contentsTabbed ? "tabpanel" : undefined}
            id={`${contentsId}-panel`} aria-labelledby={`${contentsId}-${contentsTab}`}>
          {contentsTab === "highlights" ? (
            <LazyViewBoundary>
              <Suspense fallback={null}>
                <BookHighlights key={`${readerScope}:${selectedBook.id}`} bookId={selectedBook.id} scope={readerScope}
                  synced={capabilities.highlights && selectedBook.source !== "device"} readerOpen={readalongOpen}
                  files={selectedCompanionList} ownFileId={selectedBook.readingFile?.id ?? null}
                  onOpen={(highlight) => { haptic("light"); openReadalong(selectedBook, highlight.companionId, highlight.cfi); }} />
              </Suspense>
            </LazyViewBoundary>
          ) : contentsTab === "clips" ? (
            <BookClips key={selectedBook.id} book={selectedBook} state={bookClips}
              open={(clipId) => openBookClips(selectedBook, clipId)}
              preview={(clip) => previewBookClip(selectedBook, clip)} stop={clips.stopAudition}
              playingClipId={clips.playingClipId} previewPending={clipPreviewPending} />
          ) : selectedChapterSegments.length > 0 ? (
            <section className="track-list-section" ref={trackListSectionRef}>
              <button
                type="button"
                className="track-list-header track-list-toggle"
                aria-expanded={chaptersOpen}
                onClick={() => {
                  haptic("light");
                  setChaptersOpen((open) => {
                    if (open) setShowChapterJumpTop(false);
                    return !open;
                  });
                }}
              >
                <span className="title-of-contents">Chapters</span>
                <span className="section-label">
                  <ListMusic size={13} /> {selectedChapterSegments.length} Markers
                  <ChevronDown size={14} className={`toggle-chevron ${chaptersOpen ? "open" : ""}`} />
                </span>
              </button>
              {chaptersOpen ? (
                <div className="track-list" ref={chaptersListRef}>
                  {selectedChapterSegments.map((chapter, index) => (
                    <button
                      key={chapter.id}
                      data-chapter-id={chapter.id}
                      className={`track-row ${isViewingPlayingBook && chapter.id === activeChapter?.id ? "active" : ""}`}
                      onClick={() => jumpToChapter(chapter)}
                    >
                      <span className="num">{String(index + 1).padStart(2, "0")}</span>
                      <strong>{chapter.title}</strong>
                      <em>{formatTime(chapter.durationSeconds)}</em>
                    </button>
                  ))}
                </div>
              ) : null}
            </section>
          ) : contentsTabbed ? <p className="book-no-chapters">This book has no chapter markers.</p> : null}
          </div>
          {native && nativeTab === "shelf" && nativePlayerView === "details" && showChapterJumpTop ? (
            <button type="button" className="chapter-jump-top" onClick={jumpToPlayerTop} aria-label="Jump to top of book details">
              <ArrowUp size={16} />
              <span>Top</span>
            </button>
          ) : null}
        </>
      ) : (
        <div className="empty-player">
          {(!ios || !resumeBooks.length) && <Headphones size={48} strokeWidth={1.25} />}
          {books.length > 0 ? (
            <>
              {ios ? (
                <h2>{resumeBooks.length ? "Continue listening" : "Choose a book"}</h2>
              ) : <h2>Nothing <em>playing</em></h2>}
              {resumeBooks.length ? (
                <>
                  {!ios && <p>Pick up where you left off.</p>}
                  <div className="empty-player-books">
                    {resumeBooks.map(book => (
                      <button key={book.id} type="button" className="empty-player-book" onClick={() => continueReadingBook(book.id)}>
                        <CoverArt book={book} size="small" />
                        <span className="empty-player-book-copy">
                          <strong>{book.title}</strong>
                          {book.author ? <em>{book.author}</em> : null}
                          {book.progress?.percentComplete != null ? (
                            <small>{Math.round(book.progress.percentComplete)}% listened</small>
                          ) : null}
                        </span>
                      </button>
                    ))}
                  </div>
                </>
              ) : (
                !ios && <p>Choose a book from your shelf to begin listening.</p>
              )}
              <button type="button" className="empty-player-browse" onClick={onBrowseLibrary}>
                <Library size={15} />
                <span>Browse the library</span>
              </button>
            </>
          ) : isLoading ? (
            <p role="status">Loading library…</p>
          ) : localMode && ios ? (
            <>
              <h2>Start listening</h2>
              <p>Add an audiobook from this device to your shelf.</p>
              {downloadStatus?.source === "deviceImport" ? (
                <DeviceImportNotice notice={downloadStatus} busy={deviceImportBusy} onRetry={offlineDownloads.importFromDevice} />
              ) : (
                <DeviceImportButton busy={deviceImportBusy} onImport={offlineDownloads.importFromDevice} />
              )}
            </>
          ) : libraryError ? (
            <p role="status">{libraryError}</p>
          ) : (
            <>
              <h2>An empty <em>shelf</em></h2>
              <p>{localMode
                ? "Choose audiobook files from this device to start listening."
                : isOperaLibre
                  ? "Add audiobook files to your server’s library folder, then refresh the library."
                  : "Check your Jellyfin Books library and this account’s access, then refresh the library."}</p>
            </>
          )}
        </div>
      )}
    </section>
  );
}

function titleLengthClass(title: string) {
  if (title.length <= 22) return "short";
  if (title.length <= 44) return "medium";
  return "long";
}
