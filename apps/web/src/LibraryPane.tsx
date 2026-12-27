import { lazy, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { useCarPlay } from "./useCarPlay";
import type { useFinishFeed } from "./useFinishFeed";
import { PurchaseRows } from "./PurchaseRows";
import type { useOfflineDownloads } from "./useOfflineDownloads";
import type { usePurchases } from "./usePurchases";
import type { useReaderPreferences } from "./useReaderPreferences";
import type { ShelfBook } from "./shelfBooks";
import type { useShelf } from "./useShelf";
import type { useUploads } from "./useUploads";
import { PULL_REFRESH_THRESHOLD } from "./usePullToRefresh";
import {
  AlertCircle,
  ArrowDown,
  ArrowUp,
  Bell,
  ChevronDown,
  ChevronRight,
  ChevronsUpDown,
  CircleCheck,
  Cloud,
  CloudDownload,
  ExternalLink,
  FolderOpen,
  Headphones,
  KeyRound,
  LayoutGrid,
  Library,
  List,
  LoaderCircle,
  BookOpen,
  BookHeadphones,
  Network,
  PanelLeftClose,
  PanelRightClose,
  PanelRightOpen,
  Plus,
  RefreshCcw,
  Rows3,
  Search,
  SlidersHorizontal,
  Upload,
  X
} from "lucide-react";
import { haptic } from "./native";
import { finishAnnouncement, finishedAgoLabel } from "./finishFeed";
import { createPortal } from "react-dom";
import { isSortModeSupported, type LibrarySource, SORT_OPTIONS, type SortMode } from "./shelfSort";
import { SHELF_VIEW_MODE_OPTIONS } from "./shelfView";
import { SHELF_STATUS_OPTIONS, SHELF_READING_OPTIONS, toggleShelfFacet } from "./shelfFilters";
import { ShelfBookList, ShelfFacetGroup } from "./ShelfBookList";
import { DeviceImportButton, DeviceImportNotice } from "./DeviceImportNotice";
import { ShelfMark } from "./ShelfMark";
import { readingQueueKey } from "./readingQueue";
import { ContinueReading } from "./ContinueReading";
import { AvatarFace } from "./Avatar";
import { isPendingJob, jobDetailLines, jobStateLabel, jobSummary, jobTitle } from "./jobLabels";
import { formatElapsed, formatMinutes } from "./formatting";
import type { LibroPurchaseCounts } from "./LibroCatalog";
import { StoreHeading } from "./StoreHeading";
import { getDeviceBooks, mergeDeviceAndServerBooks } from "./localLibrary";
import { getServerStorageKey, hasUserConfiguredServer, SERVER_SETUP_GUIDE_URL } from "./api";
import { CONNECT_PROMPT_DISMISSED_KEY, writeStoredValue } from "./appStorage";
import { LibationError } from "./LibationError";
import { isLibationAdding } from "./libationState";
import { LibationCoverArt } from "./CoverArt";
import { DeferredView } from "./LazyViewBoundary";
import { audibleBookFacts } from "./storeBookFacts";
import { audiblePurchaseStatus, type AudibleBook } from "./audibleBooks";
import { ShelfMenuLayer } from "./ShelfMenuLayer";
import type { AuthUser, Book } from "./types";
import type { NativeTab, StoreSettingsTarget } from "./nativeTabs";
import type { Dispatch, ReactNode, RefObject, SetStateAction, TouchEvent } from "react";
import type { ServerCapabilities } from "./serverCapabilities";

const LibroCatalog = lazy(() => import("./LibroCatalog").then((m) => ({ default: m.LibroCatalog })));
const StoreBookDetails = lazy(() => import("./StoreBookDetails").then((m) => ({ default: m.StoreBookDetails })));

export function LibraryPane({
  applyAdminLibraryChange,
  audibleManagement,
  audioRef,
  books,
  shelfBooks,
  capabilities,
  carPlay,
  connectPromptDismissed,
  continueReadingBook,
  currentUser,
  demoMode,
  deviceImport,
  downloadedBookIds,
  error,
  finishFeedState,
  ipad,
  isLoading,
  isPlaying,
  playPending,
  togglePlayback,
  isOffline,
  isOperaLibre,
  lastPurchaseSource,
  libraryOpen,
  libraryBookOpen = false,
  libraryPaneRef,
  librarySource,
  localMode,
  native,
  nativeTab,
  offlineDownloads,
  onConnectServer,
  openBookDetails,
  openStoreSettings,
  pausePlayback,
  playbackBook,
  purchases,
  readerPreferences,
  refreshLibrary,
  refreshShelf,
  resumeSelectedBook,
  selectBook,
  selectFromShelf,
  selectedBook,
  setBooks,
  setConnectPromptDismissed,
  setLibraryOpen,
  setLibrarySource,
  setUserMenuOpen,
  shelf,
  shelfCanExpand,
  shelfExpanded,
  toggleShelfExpanded,
  openPlayerFromShelf,
  shelfPull,
  showYourLibrary,
  uploads,
  userMenu,
  userMenuOpen
}: {
  applyAdminLibraryChange: (nextBooks: Book[]) => void;
  audibleManagement: ReactNode;
  audioRef: RefObject<HTMLAudioElement | null>;
  books: Book[];
  /** `books` as the shelf draws them, without a listening position. */
  shelfBooks: ShelfBook[];
  capabilities: ServerCapabilities;
  carPlay: ReturnType<typeof useCarPlay>;
  connectPromptDismissed: boolean;
  continueReadingBook: (bookId: string, play?: boolean) => void;
  currentUser: AuthUser;
  demoMode: boolean;
  deviceImport: { completed: number; total: number; } | null;
  downloadedBookIds: Set<string>;
  error: string | null;
  finishFeedState: ReturnType<typeof useFinishFeed>;
  ipad: boolean;
  isLoading: boolean;
  isPlaying: boolean;
  playPending: boolean;
  togglePlayback: () => void;
  isOffline: boolean;
  isOperaLibre: boolean;
  lastPurchaseSource: RefObject<"audible" | "libro" | "all">;
  libraryOpen: boolean;
  libraryBookOpen?: boolean;
  libraryPaneRef: RefObject<HTMLElement | null>;
  librarySource: LibrarySource;
  localMode: boolean;
  native: boolean;
  nativeTab: NativeTab;
  offlineDownloads: ReturnType<typeof useOfflineDownloads>;
  onConnectServer: () => void;
  openBookDetails: (bookId: string) => void;
  openStoreSettings: (target: StoreSettingsTarget) => void;
  pausePlayback: (audio: HTMLAudioElement | null | undefined) => void;
  playbackBook: Book | null;
  purchases: ReturnType<typeof usePurchases>;
  readerPreferences: ReturnType<typeof useReaderPreferences>;
  refreshLibrary: () => Promise<void>;
  refreshShelf: () => Promise<void>;
  resumeSelectedBook: (book: Book) => void;
  selectBook: (book: Book) => void;
  selectFromShelf: (bookId: string) => void;
  selectedBook: Book;
  setBooks: Dispatch<SetStateAction<Book[]>>;
  setConnectPromptDismissed: Dispatch<SetStateAction<boolean>>;
  setLibraryOpen: Dispatch<SetStateAction<boolean>>;
  setLibrarySource: Dispatch<SetStateAction<LibrarySource>>;
  setUserMenuOpen: Dispatch<SetStateAction<boolean>>;
  shelf: ReturnType<typeof useShelf>;
  shelfCanExpand: boolean;
  shelfExpanded: boolean;
  toggleShelfExpanded: () => void;
  /** Set while the Shelf has the whole window, to give it back to the player. */
  openPlayerFromShelf: (() => void) | null;
  shelfPull: { pull: number; refreshing: boolean; handlers: { onTouchStart?: undefined; onTouchMove?: undefined; onTouchEnd?: undefined; onTouchCancel?: undefined; }; } | { pull: number; refreshing: boolean; handlers: { onTouchStart: (event: TouchEvent<HTMLElement>) => void; onTouchMove: (event: TouchEvent<HTMLElement>) => void; onTouchEnd: () => void; onTouchCancel: () => void; }; };
  showYourLibrary: () => void;
  uploads: ReturnType<typeof useUploads>;
  userMenu: ReactNode;
  userMenuOpen: boolean;
}) {
  const {
    activeShelfFilterChips,
    activeShelfFilterCount,
    changeShelfLayout,
    clearShelfFilters,
    closeShelfFilters,
    expandAllShelfGroups,
    filterToggleRef,
    filtersOpen,
    hasCollapsedShelfGroups,
    letteredShelf,
    purchaseViewMode,
    reverseSort,
    searchQuery,
    selectPurchaseViewMode,
    selectSortMode,
    selectViewMode,
    setFiltersOpen,
    setSearchQuery,
    setShelfFilters,
    shelfFacets,
    shelfFilters,
    shelfLandscape,
    shelfLayout,
    shelfSearchRef,
    showShelfFilters,
    sortMode,
    sortOrderLabel,
    sortReversed,
    toggleShelfGroup,
    viewMode,
    visibleBookColumns,
    visibleBooks
  } = shelf;
  const {
    allAudibleAccounts,
    audibleAccountFilter,
    audibleAccountLabels,
    brokenLibationAccounts,
    canBrowseLibation,
    displayedLibationJobs,
    isRefreshingAudible,
    downloadAllLibationJob,
    libationAllPending,
    libationBooks,
    libationBooksLoaded,
    libationDownloadRequests,
    libationError,
    libationFinalizationFailures,
    libationFinalizingAsins,
    libationJobs,
    libationLoading,
    libationMessage,
    libationRequests,
    libationStatus,
    libroAccounts,
    libroAvailable,
    libroOnDevice,
    libroRefreshKey,
    pendingLibationJobs,
    purchaseAccountFilter,
    setAudibleAccountFilter,
    setLibroAccounts,
    setPurchaseAccountFilter,
    showAudiblePurchases,
    startLiberation,
    visibleLibationBooks,
    audibleBookCount
  } = purchases;
  const checkingAudible = showAudiblePurchases && isRefreshingAudible;
  const {
    carPlaybackBook,
    takeOverFromCar
  } = carPlay;
  const {
    finishFeed,
    finishFeedAvailable,
    finishFeedOpen,
    setFinishFeedOpen,
    toggleFinishFeed
  } = finishFeedState;
  const {
    importFromDevice,
    downloadStatus
  } = offlineDownloads;
  const {
    readalongEnabled
  } = readerPreferences;
  const {
    setUploadError,
    setUploadModalOpen
  } = uploads;
  // Known only once the status has loaded, so the prompt does not flash first.
  const audibleNeedsAccount = native && !!libationStatus && allAudibleAccounts.length === 0;

  const userMenuWrapRef = useRef<HTMLDivElement>(null);
  // The pull indicator is fixed to the viewport, so on the Duo its left: 50%
  // lands on the hinge. Center it over the shelf pane instead, and over the
  // pane's first leaf when the shelf spreads across a vertical fold.
  const pullActive = shelfPull.pull > 0 || shelfPull.refreshing;
  const [pullIndicatorLeft, setPullIndicatorLeft] = useState<number | null>(null);
  useLayoutEffect(() => {
    if (!pullActive) return;
    const rect = libraryPaneRef.current?.getBoundingClientRect();
    if (!rect) return;
    const root = document.documentElement;
    const foldX = root.dataset.foldAxis === "vertical"
      ? Number.parseFloat(root.style.getPropertyValue("--fold-x"))
      : Number.NaN;
    const right = foldX > rect.left && foldX < rect.right ? foldX : rect.right;
    setPullIndicatorLeft((rect.left + right) / 2);
  }, [pullActive, libraryPaneRef]);
  // The native sheet has its own scrim; the web dropdown closes on a click
  // anywhere else or on Escape, which hands focus back to its button.
  useEffect(() => {
    if (!userMenuOpen || native) return;
    const wrap = userMenuWrapRef.current;
    const onPointerDown = (event: PointerEvent) => {
      if (!wrap?.contains(event.target as Node)) setUserMenuOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setUserMenuOpen(false);
      wrap?.querySelector<HTMLButtonElement>(".account-button")?.focus();
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [native, setUserMenuOpen, userMenuOpen]);
  // Playback state renders App on every media tick; the memoized Up Next
  // only sees these through handlers whose identity never changes.
  const queueActionsRef = useRef({ openBookDetails, setLibraryOpen, togglePlayback });
  queueActionsRef.current = { openBookDetails, setLibraryOpen, togglePlayback };
  const openQueuedBook = useCallback((id: string) => {
    queueActionsRef.current.openBookDetails(id);
    queueActionsRef.current.setLibraryOpen(false);
  }, []);
  const toggleQueuedPlayback = useCallback(() => queueActionsRef.current.togglePlayback(), []);
  // Up Next is the reader's plan, so searching or filtering the shelf below
  // leaves it alone.
  const queueBooks = useMemo(() => isOffline
    ? shelfBooks.filter(book => book.source === "device" || !!book.deviceBookId || downloadedBookIds.has(book.id))
    : shelfBooks, [isOffline, shelfBooks, downloadedBookIds]);

  const [addMenuOpen, setAddMenuOpen] = useState(false);
  const addButtonRef = useRef<HTMLButtonElement>(null);
  const accountButtonRef = useRef<HTMLButtonElement>(null);
  const feedButtonRef = useRef<HTMLButtonElement>(null);
  const ios = native && document.documentElement.classList.contains("platform-ios");
  const firstBook = ios && localMode && !isLoading && !error && books.length === 0;
  const [libroPurchaseCounts, setLibroPurchaseCounts] = useState<LibroPurchaseCounts | null>(null);
  const libroFilterEmail = purchaseAccountFilter.startsWith("libro:") ? purchaseAccountFilter.slice(6) : null;
  const countLibro = libroAvailable && librarySource !== "audible" && !purchaseAccountFilter.startsWith("audible:");
  const validLibroCounts = libroPurchaseCounts?.filterEmail === libroFilterEmail
    && libroPurchaseCounts.search === searchQuery.trim().toLocaleLowerCase();
  const purchaseCountsReady = (!countLibro || validLibroCounts) && (!showAudiblePurchases || libationBooksLoaded);
  const shownPurchases = (countLibro && validLibroCounts ? libroPurchaseCounts.shown : 0)
    + (showAudiblePurchases ? visibleLibationBooks.length : 0);
  const totalPurchases = (countLibro && validLibroCounts ? libroPurchaseCounts.total : 0)
    + (showAudiblePurchases ? audibleBookCount : 0);
  const [audibleDetailsId, setAudibleDetailsId] = useState<string | null>(null);
  const audibleDetailsBook = audibleDetailsId ? visibleLibationBooks.find(book => book.catalogId === audibleDetailsId) ?? null : null;
  // The list row and the details page share one action, so either shows the same download state.
  function audibleAction(book: AudibleBook) {
    const isLocal = !!book.localBookId;
    const catalogIds = new Set(book.accounts.map(account => account.catalogId));
    const downloadRequest = libationDownloadRequests.find(
      (request) => (request.catalogId ? catalogIds.has(request.catalogId) : request.profileId ? catalogIds.has(`${request.profileId}:${request.asin}`) : request.asin === book.asin) && request.status !== "rejected"
    );
    const isAwaitingApproval = downloadRequest?.status === "pending";
    const isApprovedRequest = downloadRequest?.status === "approved" && !!downloadRequest.jobId;
    const pendingDownloadJob =
      pendingLibationJobs.find(
        (job) => job.kind === "libation-liberate" && !!job.targetId && catalogIds.has(job.targetId)
      ) ?? downloadAllLibationJob;
    const latestBookJob = libationJobs.find(
      (job) => job.kind === "libation-liberate" && !!job.targetId && catalogIds.has(job.targetId)
    );
    const isStarting = libationAllPending || book.accounts.some(account => libationRequests.has(account.catalogId));
    const isQueued = pendingDownloadJob?.status === "queued";
    const isDownloading = pendingDownloadJob?.status === "running";
    const finalizationFailed = book.accounts.some(account => libationFinalizationFailures.has(account.catalogId));
    const isFinalizing = isLibationAdding({
      isLocal,
      confirmationPending: book.accounts.some(account => libationFinalizingAsins.has(account.catalogId)),
      confirmationFailed: finalizationFailed
    });
    const didFail = downloadRequest?.status === "failed" || latestBookJob?.status === "failed" || finalizationFailed;
    return isLocal ? (
      <button
        type="button"
        className="local-marker"
        aria-label={`Open ${book.title} from your server library`}
        onClick={() => {
          if (!book.localBookId) {
            return;
          }
          setAudibleDetailsId(null);
          openBookDetails(book.localBookId);
          setLibrarySource("local");
          setLibraryOpen(false);
        }}
      >
        <CircleCheck size={14} />
        <span>On server</span>
      </button>
    ) : isAwaitingApproval ? (
      <span className="audible-download-status queued" role="status" aria-label={`Requested ${book.title}`}>
        <List size={14} />
        <span>Requested</span>
      </span>
    ) : isStarting || isQueued || isDownloading || isFinalizing || (isApprovedRequest && !finalizationFailed) ? (
      <span
        className={`audible-download-status ${
          isQueued ? "queued" : isDownloading ? "downloading" : isFinalizing || isApprovedRequest ? "finalizing" : "starting"
        }`}
        role="status"
        aria-label={`${
          isQueued ? "Queued" : isDownloading ? "Downloading" : isFinalizing || isApprovedRequest ? "Adding to library" : "Starting download"
        } ${book.title}`}
      >
        {isQueued ? <List size={14} /> : <LoaderCircle size={14} className="spin-icon" />}
        <span>{isQueued ? "Queued" : isDownloading ? "Downloading" : isFinalizing || isApprovedRequest ? "Adding" : "Starting"}</span>
      </span>
    ) : (
      <button
        type="button"
        className={`audible-download-action ${didFail ? "retry" : ""}`}
        aria-label={`${didFail ? "Retry" : currentUser.libationAccess === "approval" ? "Request" : "Add to server"} ${book.title}`}
        onClick={() => void startLiberation(book)}
      >
        <CloudDownload size={14} />
        <span>{didFail ? "Retry" : currentUser.libationAccess === "approval" ? "Request" : "Add to server"}</span>
      </button>
    );
  }

  const queueStorageKey = readingQueueKey(getServerStorageKey(), currentUser.id);
  // The filter panel holds these, and the open Duo also sets them out above
  // the collection where its two leaves leave room.
  const statusButtons = SHELF_STATUS_OPTIONS.map((option) => {
    const isSelected = shelfFilters.status === option.value;
    const count = shelfFacets.statusCounts[option.value];
    return (
      <button
        type="button"
        key={option.value}
        className={isSelected ? "selected" : ""}
        aria-pressed={isSelected}
        disabled={count === 0 && !isSelected}
        onClick={() => setShelfFilters({ ...shelfFilters, status: option.value })}
      >
        <span>{option.label}</span>
        <em>{count}</em>
      </button>
    );
  });
  // Where those words stand above the collection, the selected one already
  // says which progress is showing, so the styles there leave it out of the
  // Filters count and the summary of filters that are on.
  const statusFiltered = shelfFilters.status !== "all";
  const otherFilterCount = activeShelfFilterCount - (statusFiltered ? 1 : 0);

  // How much of the window the Shelf takes is a way of seeing it, so the
  // toggle sits with the views rather than the actions: beside Library and
  // Get books in the sidebar, and with the view buttons once it has room.
  const shelfExpandLabel = shelfExpanded ? "Collapse shelf" : "Expand shelf";
  const shelfExpandButton = shelfCanExpand ? (
    <button
      type="button"
      className="shelf-expand-button"
      aria-label={shelfExpandLabel}
      title={shelfExpandLabel}
      onClick={toggleShelfExpanded}
    >
      {shelfExpanded ? <PanelRightOpen size={16} /> : <PanelRightClose size={16} />}
    </button>
  ) : null;

  const feedContent = finishFeedOpen ? (
    <>
      <header>
        <strong>Shared reading</strong>
        <button
          type="button"
          className="icon-button"
          aria-label="Close shared reading"
          onClick={() => setFinishFeedOpen(false)}
        >
          <X size={14} />
        </button>
      </header>
      {finishFeed.entries.length === 0 ? (
        <p className="finish-feed-empty">
          Nobody has finished a book yet. When someone does, it shows up here.
        </p>
      ) : (
        <ul>
          {finishFeed.entries.map((entry) => (
            <li key={entry.id} className={entry.unseen ? "unseen" : ""}>
              <button
                type="button"
                onClick={() => {
                  const book = books.find((candidate) => candidate.id === entry.bookId);
                  if (book) {
                    selectBook(book);
                    setLibraryOpen(false);
                  }
                  setFinishFeedOpen(false);
                }}
              >
                <span className="finish-feed-text">{finishAnnouncement(entry)}</span>
                <span className="finish-feed-when">
                  {finishedAgoLabel(entry.finishedAt)}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </>
  ) : null;

  const addMenuItems = addMenuOpen ? (
    <div className="user-menu add-books-menu" role="menu" aria-label="Add books">
      <button
        type="button"
        role="menuitem"
        disabled={deviceImport !== null}
        onClick={() => { setAddMenuOpen(false); void importFromDevice(); }}
      >
        <FolderOpen size={16} /> Add files to this device
      </button>
      {capabilities.uploads ? (
        <button
          type="button"
          role="menuitem"
          onClick={() => { setAddMenuOpen(false); setUploadError(null); setUploadModalOpen(true); }}
        >
          <Upload size={16} /> Upload to the server
        </button>
      ) : null}
      <button
        type="button"
        role="menuitem"
        onClick={() => { setAddMenuOpen(false); void (librarySource !== "local" ? refreshShelf() : refreshLibrary()); }}
      >
        <RefreshCcw size={16} /> {librarySource !== "local" ? "Refresh purchases" : capabilities.administration ? "Rescan library" : "Refresh library"}
      </button>
    </div>
  ) : null;

  const purchaseAccountPicker = <>
    {librarySource === "all" ? <label className="purchase-account-filter">
      <span className="purchase-control-label">Account</span>
      <select aria-label="Purchase account" value={purchaseAccountFilter} onChange={event => setPurchaseAccountFilter(event.target.value)}>
        <option value="all">All accounts</option>
        {canBrowseLibation && allAudibleAccounts.length > 0 ? <optgroup label="Audible">{allAudibleAccounts.map(account => <option key={account.id} value={`audible:${account.id}`}>Audible · {account.name}</option>)}</optgroup> : null}
        {(libroAccounts?.length ?? 0) > 0 ? <optgroup label="Libro.fm">{libroAccounts!.map(account => <option key={account.email} value={`libro:${account.email}`}>Libro.fm · {account.nickname || account.email}</option>)}</optgroup> : null}
      </select>
    </label> : null}
    {ios && librarySource === "libro" && libroAccounts && libroAccounts.length > 1 ? <label className="purchase-account-filter">
      <span className="purchase-control-label">Account</span>
      <select aria-label="Libro.fm account" value={purchaseAccountFilter} onChange={event => setPurchaseAccountFilter(event.currentTarget.value)}>
        <option value="all">All accounts</option>
        {libroAccounts.map(account => <option key={account.email} value={`libro:${account.email}`}>{account.nickname || account.email}</option>)}
      </select>
    </label> : null}
    {librarySource === "audible" && allAudibleAccounts.length > 1 ? <label className="purchase-account-filter">
      <span className="purchase-control-label">Account</span>
      <select aria-label="Audible account" value={audibleAccountFilter} onChange={event => setAudibleAccountFilter(event.currentTarget.value)}>
        <option value="all">{ios ? "All accounts" : "All Audible accounts"}</option>
        {allAudibleAccounts.map(account => <option key={account.id} value={account.id}>{account.name}</option>)}
      </select>
    </label> : null}
  </>;

  return (
    <aside ref={libraryPaneRef} className={`library-pane ${libraryOpen ? "open" : ""} ${librarySource !== "local" ? "purchase-browsing" : ""}${librarySource === "local" && !isLoading && books.length === 0 ? " shelf-is-empty" : ""}`} {...shelfPull.handlers}>
      {native ? (
        <div
          className={`pull-indicator ${shelfPull.refreshing ? "refreshing" : ""}`}
          style={{
            left: pullIndicatorLeft ?? undefined,
            ...(shelfPull.refreshing
              ? {}
              : {
                  opacity: Math.min(1, shelfPull.pull / PULL_REFRESH_THRESHOLD),
                  transform: `translateX(-50%) rotate(${Math.round(shelfPull.pull * 2.8)}deg)`
                })
          }}
          aria-hidden="true"
        >
          <RefreshCcw size={17} strokeWidth={2} />
        </div>
      ) : null}
      <div className="pane-title">
        <div>
          <h1>OperaLibre</h1>
        </div>
        {native && ipad && shelfLayout !== "library" ? (
          <div className="shelf-layout-controls">
            <button
              type="button"
              className="icon-button"
              aria-label="Hide the shelf"
              title="Hide the shelf"
              onClick={() => {
                haptic("light");
                changeShelfLayout("player");
              }}
            >
              <PanelLeftClose size={16} />
            </button>
          </div>
        ) : null}
        <div className="pane-actions">
          {/* The apps gather the occasional ways to bring books in behind one
              labeled button; pulling the shelf down also refreshes it. */}
          {native ? (
            <button
              type="button"
              ref={addButtonRef}
              className="icon-button add-books-button"
              aria-haspopup={ios ? "dialog" : "menu"}
              aria-expanded={addMenuOpen}
              onClick={() => setAddMenuOpen(true)}
            >
              {deviceImport ? <LoaderCircle size={16} className="spin-icon" /> : <Plus size={16} />}
              <span>Add</span>
            </button>
          ) : null}
          {native && ios ? (
            <ShelfMenuLayer open={addMenuOpen} anchor={addButtonRef.current} label="Add books" onClose={() => setAddMenuOpen(false)}>
              {addMenuItems}
            </ShelfMenuLayer>
          ) : native && addMenuOpen ? createPortal(
            <div className="user-menu-layer">
              <button type="button" className="user-menu-scrim" aria-label="Close menu" onClick={() => setAddMenuOpen(false)} />
              {addMenuItems}
            </div>,
            document.body
          ) : null}
          {!native && capabilities.uploads ? (
            <button
              className="icon-button upload-icon-button"
              aria-label="Upload audiobook"
              onClick={() => {
                setUploadError(null);
                setUploadModalOpen(true);
              }}
            >
              <Upload size={16} />
            </button>
          ) : null}
          {finishFeedAvailable ? (
            <div className="finish-feed-wrap">
              <button
                ref={feedButtonRef}
                className="icon-button finish-feed-button"
                aria-label={
                  finishFeed.unseenCount > 0
                    ? `Shared reading, ${finishFeed.unseenCount} new`
                    : "Shared reading"
                }
                aria-expanded={finishFeedOpen}
                onClick={toggleFinishFeed}
              >
                <Bell size={16} />
                {finishFeed.unseenCount > 0 ? (
                  <span className="finish-feed-badge" aria-hidden="true">
                    {finishFeed.unseenCount > 9 ? "9+" : finishFeed.unseenCount}
                  </span>
                ) : null}
              </button>
              {ios ? (
                <ShelfMenuLayer open={finishFeedOpen} anchor={feedButtonRef.current} label="Shared reading" onClose={() => setFinishFeedOpen(false)} popover>
                  <div className="finish-feed-panel">{feedContent}</div>
                </ShelfMenuLayer>
              ) : finishFeedOpen ? (
                <div className="finish-feed-panel" role="dialog" aria-label="Shared reading">{feedContent}</div>
              ) : null}
            </div>
          ) : null}
          {native ? null : <button
            className="icon-button refresh-icon-button"
            aria-label={librarySource !== "local" ? "Refresh purchases" : capabilities.administration ? "Rescan library" : "Refresh library"}
            aria-busy={checkingAudible}
            onClick={() => void (librarySource !== "local" ? refreshShelf() : refreshLibrary())}
          >
            <RefreshCcw size={16} className={checkingAudible ? "spin-icon" : undefined} />
          </button>}
          <div className="user-menu-wrap" ref={userMenuWrapRef}>
            <button
              ref={accountButtonRef}
              className="icon-button account-button"
              aria-label="Account menu"
              aria-haspopup={ios ? "dialog" : "menu"}
              aria-expanded={userMenuOpen}
              onClick={() => setUserMenuOpen((open) => !open)}
            >
              <span className="user-avatar"><AvatarFace user={currentUser} /></span>
            </button>
            {ios
              ? <ShelfMenuLayer open={userMenuOpen} anchor={accountButtonRef.current} label="Account menu" onClose={() => setUserMenuOpen(false)}>
                  {userMenu}
                </ShelfMenuLayer>
              : userMenuOpen
                ? native ? createPortal(
                    <div className="user-menu-layer">
                      <button
                        type="button"
                        className="user-menu-scrim"
                        aria-label="Close menu"
                        onClick={() => setUserMenuOpen(false)}
                      />
                      {userMenu}
                    </div>,
                    document.body
                  )
                : userMenu
              : null}
          </div>
          <button
            className="icon-button library-close"
            aria-label="Close library"
            onClick={() => setLibraryOpen(false)}
          >
            <X size={16} />
          </button>
        </div>
      </div>

      <div className="library-toolbar">
        {(!demoMode && libroAvailable) || shelfCanExpand ? (
          <>
            <div className={`source-toggle shelf-navigation${shelfCanExpand && !shelfExpanded ? " with-expand-button" : ""}`} role="group" aria-label="Library navigation">
              <button type="button" className={librarySource === "local" ? "selected" : ""} onClick={showYourLibrary} aria-pressed={librarySource === "local"}>
                <Library size={16} /> Library
              </button>
              {!demoMode && libroAvailable ? (
                <button type="button" className={librarySource !== "local" ? "selected" : ""} onClick={() => setLibrarySource(lastPurchaseSource.current === "audible" && !canBrowseLibation ? "libro" : lastPurchaseSource.current)} aria-pressed={librarySource !== "local"}>
                  <Cloud size={16} /> Get books
                  {currentUser.isAdmin && brokenLibationAccounts.length > 0 ? <span className="source-health-badge" aria-label={`${brokenLibationAccounts.length} Audible accounts need attention`}>{brokenLibationAccounts.length}</span> : null}
                </button>
              ) : null}
              {openPlayerFromShelf ? (
                <button type="button" onClick={openPlayerFromShelf}>
                  <Headphones size={16} /> Player
                </button>
              ) : null}
              {shelfExpanded ? null : shelfExpandButton}
            </div>
            {librarySource !== "local" ? (
              <>
              <div className="purchase-source">
                <div className="purchase-tabs" role="tablist" aria-label="Book stores">
                  {(["all", "libro", ...(canBrowseLibation ? ["audible"] : [])] as LibrarySource[]).map(source => (
                    <button key={source} id={`purchase-tab-${source}`} type="button" role="tab"
                      aria-selected={librarySource === source} aria-controls="purchase-results"
                      tabIndex={librarySource === source ? 0 : -1}
                      onClick={() => { setAudibleAccountFilter("all"); setPurchaseAccountFilter("all"); setLibrarySource(source); }}
                      onKeyDown={event => {
                        const tabs = Array.from(event.currentTarget.parentElement!.querySelectorAll<HTMLButtonElement>('[role="tab"]'));
                        const index = tabs.indexOf(event.currentTarget);
                        const next = event.key === "ArrowRight" ? (index + 1) % tabs.length
                          : event.key === "ArrowLeft" ? (index + tabs.length - 1) % tabs.length
                          : event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1 : -1;
                        if (next < 0) return;
                        event.preventDefault();
                        tabs[next].focus();
                        tabs[next].click();
                      }}>
                      {source === "all" ? "All stores" : source === "libro" ? "Libro.fm" : "Audible"}
                      {source === "audible" && brokenLibationAccounts.length > 0 ? <span className="source-health-badge" aria-label={`${brokenLibationAccounts.length} accounts need attention`}>{brokenLibationAccounts.length}</span> : null}
                    </button>
                  ))}
                </div>
              </div>
            </>
            ) : null}
          </>
        ) : null}
        <div className="library-search-row">
          <div className="library-search">
            <Search size={14} aria-hidden="true" />
            <input
              type="search"
              ref={shelfSearchRef}
              placeholder={librarySource === "local" ? ios ? "Search library" : "Search books, authors, tags…" : ios ? "Search purchases" : librarySource === "libro" ? "Search Libro.fm purchases…" : librarySource === "all" ? "Search all purchases…" : "Search Audible titles…"}
              value={searchQuery}
              onChange={(event) => setSearchQuery(event.currentTarget.value)}
              aria-label="Search library"
            />
            {searchQuery ? (
              <button
                type="button"
                className="library-search-clear"
                aria-label="Clear search"
                onClick={() => { setSearchQuery(""); shelfSearchRef.current?.focus(); }}
              >
                <X size={14} aria-hidden="true" />
              </button>
            ) : null}
          </div>
          {showShelfFilters ? (
            <button
              type="button"
              ref={filterToggleRef}
              className={`library-filter-toggle ${filtersOpen ? "open" : ""} ${otherFilterCount > 0 ? "engaged" : ""} ${statusFiltered ? "status-engaged" : ""}`}
              onClick={() => setFiltersOpen(!filtersOpen)}
              aria-label="Filters"
              aria-expanded={filtersOpen}
              aria-controls="library-filter-panel"
            >
              <SlidersHorizontal size={14} aria-hidden="true" />
              <span>Filters</span>
              {activeShelfFilterCount > 0 ? <em className={statusFiltered ? "counts-status" : undefined}>{activeShelfFilterCount}</em> : null}
              {statusFiltered && otherFilterCount > 0 ? <em className="beside-status">{otherFilterCount}</em> : null}
            </button>
          ) : null}
        </div>

        {ios ? purchaseAccountPicker : null}

        <div className="library-controls">
          <label className="library-sort">
            <span>Sort by</span>
            <select
              value={sortMode}
              onChange={(event) => selectSortMode(event.currentTarget.value as SortMode)}
              aria-label="Sort library by"
            >
              {SORT_OPTIONS.filter((option) => isSortModeSupported(librarySource, option.value)).map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </select>
          </label>
          <button
            type="button"
            className="library-sort-direction"
            onClick={reverseSort}
            aria-label={`Reverse sort order (currently ${sortOrderLabel})`}
            title={`Reverse sort order · ${sortOrderLabel}`}
            aria-pressed={sortReversed}
          >
            {sortReversed ? <ArrowUp size={16} /> : <ArrowDown size={16} />}
          </button>
          <div className="view-toggle" role="group" aria-label={librarySource === "local" ? "View mode" : "Purchase view mode"}>
            {SHELF_VIEW_MODE_OPTIONS.map((option) => {
              const Icon = option.value === "list" ? List : option.value === "compact" ? Rows3 : LayoutGrid;
              const chosenViewMode = librarySource === "local" ? viewMode : purchaseViewMode;
              // The upright iPad's shelf column lays its grid out as rows
              // (styles.css), so the toggle shows the rows it draws.
              const activeViewMode = chosenViewMode === "grid" && native && ipad && !shelfLandscape
                && shelfLayout !== "library" ? "list" : chosenViewMode;
              return (
                <button
                  type="button"
                  key={option.value}
                  className={activeViewMode === option.value ? "selected" : ""}
                  onClick={() => librarySource === "local" ? selectViewMode(option.value) : selectPurchaseViewMode(option.value)}
                  aria-label={option.label}
                  title={option.value === "compact" ? "Compact view · more books per screen" : option.label}
                  aria-pressed={activeViewMode === option.value}
                >
                  <Icon size={14} />
                </button>
              );
            })}
          </div>
          {shelfExpanded ? shelfExpandButton : null}
        </div>

        {showShelfFilters && filtersOpen ? (
          <section
            className="library-filters"
            id="library-filter-panel"
            aria-label="Library filters"
            onKeyDown={(event) => {
              if (event.key === "Escape") { event.stopPropagation(); closeShelfFilters(); }
            }}
          >
            <div className="library-filters-heading">
              <strong>Find your next listen</strong>
              <button type="button" className="library-clear-filters" onClick={closeShelfFilters}>Done</button>
            </div>
            <div className="library-filters-body">
              <div className="shelf-facet shelf-facet-status">
                <div className="shelf-facet-heading">
                  <span className="shelf-facet-title">Progress</span>
                </div>
                <div className="shelf-status-row" role="group" aria-label="Filter by reading progress">
                  {statusButtons}
                </div>
              </div>

              <div className="shelf-facet shelf-facet-availability">
                <div className="shelf-facet-heading">
                  <span className="shelf-facet-title">Availability</span>
                </div>
                <div className="shelf-facet-chips" role="group" aria-label="Filter by availability">
                  <button
                    type="button"
                    className={`facet-chip ${shelfFilters.downloadedOnly ? "selected" : ""}`}
                    aria-pressed={shelfFilters.downloadedOnly}
                    disabled={shelfFacets.downloadedCount === 0 && !shelfFilters.downloadedOnly}
                    onClick={() => setShelfFilters({
                      ...shelfFilters,
                      downloadedOnly: !shelfFilters.downloadedOnly
                    })}
                  >
                    <span className="facet-chip-label">On device</span>
                    <em>{shelfFacets.downloadedCount}</em>
                  </button>
                  {readalongEnabled || shelfFilters.reading !== "all" ? SHELF_READING_OPTIONS.map((option) => (
                    <button
                      type="button"
                      key={option.value}
                      className={`facet-chip ${shelfFilters.reading === option.value ? "selected" : ""}`}
                      aria-pressed={shelfFilters.reading === option.value}
                      disabled={shelfFacets.readingCounts[option.value] === 0 && shelfFilters.reading !== option.value}
                      onClick={() => setShelfFilters({
                        ...shelfFilters,
                        reading: shelfFilters.reading === option.value ? "all" : option.value
                      })}
                    >
                      {option.value === "followAlong" ? <BookHeadphones size={13} /> : <BookOpen size={13} />}
                      <span className="facet-chip-label">{option.label}</span>
                      <em>{shelfFacets.readingCounts[option.value]}</em>
                    </button>
                  )) : null}
                </div>
              </div>

              <div className="shelf-facet-groups">
                <ShelfFacetGroup
                  title="Genres"
                  hint="No genres on this shelf yet. Add them when you edit a book’s details."
                  options={shelfFacets.genres}
                  selected={shelfFilters.genres}
                  onToggle={(key) => setShelfFilters(toggleShelfFacet(shelfFilters, "genres", key))}
                />
                <ShelfFacetGroup
                  title="Tags"
                  hint="No tags on this shelf yet. Tag books to gather a wider world or reading order."
                  options={shelfFacets.tags}
                  selected={shelfFilters.tags}
                  onToggle={(key) => setShelfFilters(toggleShelfFacet(shelfFilters, "tags", key))}
                />
              </div>
              <p className="shelf-facet-hint">Choose any in each group. Combine groups to narrow your shelf.</p>
            </div>
          </section>
        ) : null}

        {showShelfFilters ? (
          <div className="library-status-inline" role="group" aria-label="Filter by reading progress">
            {statusButtons}
          </div>
        ) : null}

        {showShelfFilters && activeShelfFilterCount > 0 ? (
          <div className={`library-active-filters${otherFilterCount === 0 ? " status-only" : ""}`}>
            <span className="library-active-filters-caption">Filtering</span>
            {activeShelfFilterChips.map((chip) => (
              <button
                type="button"
                key={chip.id}
                className={`active-filter-chip${chip.id.startsWith("status:") ? " status" : ""}`}
                onClick={chip.clear}
                aria-label={`Remove ${chip.caption.toLowerCase()} filter ${chip.label}`}
              >
                <span className="active-filter-caption">{chip.caption}</span>
                <span className="active-filter-label">{chip.label}</span>
                <X size={11} strokeWidth={2.5} aria-hidden="true" />
              </button>
            ))}
            <button type="button" className="library-clear-filters" onClick={clearShelfFilters}>
              Clear all
            </button>
          </div>
        ) : null}

        {ios && librarySource !== "local" ? <div className="library-results-summary purchase-results-summary">
          <span role="status" aria-live="polite" aria-atomic="true">
            {purchaseCountsReady ? `${shownPurchases} of ${totalPurchases} purchases` : null}
          </span>
          <span>{sortOrderLabel}</span>
        </div> : null}

        {librarySource !== "libro" && librarySource !== "all" && (!ios || librarySource === "local") ? <div className={`library-results-summary${!searchQuery.trim() && !hasCollapsedShelfGroups && (librarySource === "local"
          ? !isLoading && visibleBooks.length === books.length
          : !libationLoading && visibleLibationBooks.length === audibleBookCount) ? " is-unfiltered" : ""}`}>
          <span role="status" aria-live="polite" aria-atomic="true">
            {librarySource === "local"
              ? isLoading ? "Loading books…" : `${visibleBooks.length} of ${books.length} books`
              : libationLoading ? "Loading books…" : `${visibleLibationBooks.length} of ${audibleBookCount} books`}
          </span>
          <span>{sortOrderLabel}</span>
          {librarySource === "local" && hasCollapsedShelfGroups ? (
            <button type="button" className="library-expand-all" onClick={expandAllShelfGroups}>
              <ChevronsUpDown size={14} aria-hidden="true" />
              Expand all
            </button>
          ) : null}
        </div> : null}

      </div>

      {carPlaybackBook ? (
        <section className="carplay-banner">
          <div className="carplay-banner-copy">
            <strong>Audiobook playing</strong>
            <span>{carPlaybackBook.title}</span>
          </div>
          <button
            type="button"
            onClick={() => {
              takeOverFromCar();
              resumeSelectedBook(carPlaybackBook);
            }}
          >
            Open player
          </button>
        </section>
      ) : null}

      <div id="purchase-results" className="purchase-results" role={librarySource !== "local" ? "tabpanel" : undefined} aria-labelledby={librarySource !== "local" ? `purchase-tab-${librarySource}` : undefined}>
      <div className="purchase-settings-pane">
      {!native && showAudiblePurchases && canBrowseLibation ? (
        audibleManagement
      ) : null}
      {!ios ? purchaseAccountPicker : null}
      {showAudiblePurchases && (displayedLibationJobs.length > 0 || libationMessage || brokenLibationAccounts.length > 0) ? (
        <details className="purchase-console">
          <summary>
            <span><CloudDownload size={14} /> Activity</span>
            <strong>{displayedLibationJobs.some(isPendingJob) ? "Working" : brokenLibationAccounts.length > 0 ? "Needs attention" : "Up to date"}</strong>
            <ChevronDown size={15} />
          </summary>
          <div className="purchase-console-body">
            {libationMessage ? <p role="status">{libationMessage}</p> : null}
            {native && brokenLibationAccounts.length > 0 ? <button type="button" className="purchase-settings-link" onClick={() => openStoreSettings("audible")}>
              <AlertCircle size={14} /> {brokenLibationAccounts.length} Audible account{brokenLibationAccounts.length === 1 ? " needs" : "s need"} attention <ChevronRight size={14} />
            </button> : null}
            {displayedLibationJobs.map((job) => {
            const targetTitle = job.targetId
              ? libationBooks.find((book) => book.catalogId === job.targetId)?.title
              : null;
            return (
            <details key={job.id} className={`job-card audible-job ${job.status}`}>
              <summary className="job-card-head">
                <span className="job-state">
                  {job.status === "queued" ? (
                    <List size={13} />
                  ) : job.status === "running" ? (
                    <LoaderCircle size={13} className="spin-icon" />
                  ) : job.status === "failed" ? (
                    <AlertCircle size={13} />
                  ) : (
                    <CloudDownload size={13} />
                  )}
                  {jobStateLabel(job)}
                </span>
                <strong>{targetTitle ?? (job.kind === "libation-sync" && job.status === "completed" ? "Library refreshed" : jobTitle(job))}</strong>
                <ChevronDown size={15} />
              </summary>
              <p>{jobSummary(job)}</p>
              <dl className="job-meta">
                <div>
                  <dt>Elapsed</dt>
                  <dd>{formatElapsed(job.startedAt, job.finishedAt) ?? "Starting"}</dd>
                </div>
                {job.exitCode !== null ? (
                  <div>
                    <dt>Exit</dt>
                    <dd>{job.exitCode}</dd>
                  </div>
                ) : null}
              </dl>
              {!isPendingJob(job) || job.error ? (
                <pre className="job-output">{jobDetailLines(job).join("\n")}</pre>
              ) : null}
            </details>
            );
            })}
          </div>
        </details>
      ) : null}

      </div>
      <div className="purchase-books-pane">
      {error ? <div className="empty-state error" role="alert">{error}</div> : null}
      <DeviceImportNotice notice={downloadStatus} busy={deviceImport !== null} onRetry={importFromDevice} />

      {librarySource === "libro" || librarySource === "all" ? (
        <DeferredView>
          <LibroCatalog
            key={`${currentUser.id}:${libroOnDevice ? "device" : "server"}`}
            mode={native ? "catalog" : "full"}
            polling={!native || nativeTab === "shelf"}
            onOpenSettings={native ? () => openStoreSettings("libro") : undefined}
            onAccountsChanged={setLibroAccounts}
            filterEmail={librarySource === "all" || ios ? libroFilterEmail : undefined}
            iosShelf={ios}
            onPurchaseCountsChanged={ios ? setLibroPurchaseCounts : undefined}
            hidden={librarySource === "all" && purchaseAccountFilter.startsWith("audible:")}
            device={libroOnDevice}
            refreshKey={libroRefreshKey}
            searchQuery={searchQuery}
            sortMode={sortMode}
            reversed={sortReversed}
            viewMode={purchaseViewMode}
            paged={!native}
            onBooksChanged={libroOnDevice
              ? () => setBooks(current => mergeDeviceAndServerBooks(current.filter(book => book.source !== "device"), getDeviceBooks()))
              : applyAdminLibraryChange}
            onOpenBook={(id) => { showYourLibrary(); openBookDetails(id); }}
          />
        </DeferredView>
      ) : null}

      {librarySource === "local" ? (
        <>
          {firstBook ? (
            <section className="device-empty-state first-book">
              <ShelfMark />
              <h2>Add your first audiobook</h2>
              <p>Keep your audiobooks on this device and listen offline.</p>
              <DeviceImportButton busy={deviceImport !== null} onImport={importFromDevice} />
            </section>
          ) : null}
          {localMode && !connectPromptDismissed && !hasUserConfiguredServer() ? (
            <section className="connect-server-card" aria-label="Connect a server">
              {firstBook ? (
                <>
                  <h2>Already have a server?</h2>
                  <p>Stream your library and sync progress across devices.</p>
                </>
              ) : (
                <>
                  <span className="section-label"><Network size={13} /> Listening from this device</span>
                  <p>Books you add stay on this device. Connect a server to stream your library and sync progress.</p>
                </>
              )}
              <a
                className="connect-server-guide"
                href={SERVER_SETUP_GUIDE_URL}
                target="_blank"
                rel="noreferrer"
              >
                <ExternalLink size={12} aria-hidden="true" />
                <span>Server setup guide</span>
              </a>
              <div className="connect-server-actions">
                <button
                  type="button"
                  className="download-btn"
                  onClick={() => {
                    pausePlayback(audioRef.current);
                    onConnectServer();
                  }}
                >
                  <Network size={13} />
                  <span>Connect a server</span>
                </button>
                <button
                  type="button"
                  className="connect-server-dismiss"
                  onClick={() => {
                    writeStoredValue(CONNECT_PROMPT_DISMISSED_KEY, "true");
                    setConnectPromptDismissed(true);
                  }}
                >
                  Maybe later
                </button>
              </div>
            </section>
          ) : null}
          {isLoading ? <div className="empty-state">Loading library…</div> : null}
          {!firstBook && !isLoading && !error && books.length === 0 ? (
            <div className="empty-state device-empty-state">
              <span>{localMode ? "Your shelf is ready. Pick audiobook files from this device to start listening." : !isOperaLibre ? "No audiobooks are available to this account. Add audiobooks to a Books library in Jellyfin and check this account’s library access. Music libraries are not included." : "No audiobooks found in the configured library folder."}</span>
              {native ? (
                <button type="button" className="download-btn" onClick={() => void importFromDevice()}>
                  <FolderOpen size={14} /> Choose audiobook files
                </button>
              ) : null}
            </div>
          ) : null}
          {!isLoading && !error && books.length > 0 && visibleBooks.length === 0 ? (
            <div className="empty-state shelf-empty-state">
              <span>
                {searchQuery.trim()
                  ? `Nothing matches “${searchQuery.trim()}”${activeShelfFilterCount > 0 ? " under these filters" : ""}.`
                  : "No books match these filters."}
              </span>
              {activeShelfFilterCount > 0 ? (
                <button type="button" className="library-clear-filters" onClick={clearShelfFilters}>
                  Clear filters
                </button>
              ) : null}
              {searchQuery ? (
                <button type="button" className="library-clear-filters" onClick={() => setSearchQuery("")}>
                  Clear search
                </button>
              ) : null}
            </div>
          ) : null}

          {/* While searching, the matches lead; the listening cards would
              otherwise push them below the fold. Filters leave the plan up. */}
          {!isLoading && !searchQuery.trim() ? (
            <ContinueReading
              key={queueStorageKey}
              storageKey={queueStorageKey}
              books={queueBooks}
              onOpenBook={openQueuedBook}
              onContinue={continueReadingBook}
              playbackBookId={playbackBook?.id ?? null}
              isPlaying={isPlaying}
              playPending={playPending}
              onTogglePlayback={toggleQueuedPlayback}
            />
          ) : null}

          {/* Compact keeps the list layout and only tightens it, so it carries
              both classes rather than forking every row rule. */}
          <ShelfBookList
            columns={visibleBookColumns}
            shelfExpanded={shelfExpanded}
            viewMode={viewMode}
            sortMode={sortMode}
            lettered={letteredShelf}
            sortReversed={sortReversed}
            shelfTags={shelfFilters.tags}
            selectedBookId={ios && nativeTab === "shelf" && !libraryBookOpen ? null : selectedBook?.id ?? null}
            playbackBookId={playbackBook?.id ?? null}
            downloadedBookIds={downloadedBookIds}
            offlineReadiness={offlineDownloads.readiness}
            isOffline={isOffline}
            demoMode={demoMode}
            localMode={localMode}
            native={native}
            readalongEnabled={readalongEnabled}
            sentenceFollowAvailable={shelf.sentenceFollowAvailable}
            sentenceFollowAvailableForBook={shelf.sentenceFollowAvailableForBook}
            onSelectBook={selectFromShelf}
            onToggleGroup={toggleShelfGroup}
          />
        </>
      ) : showAudiblePurchases ? (
        <>
          {audibleNeedsAccount || native ? <section className="libro-catalog" aria-label="Audible library">
            <header className="libro-catalog-head"><StoreHeading store="Audible" connected={!audibleNeedsAccount} onOpenSettings={() => openStoreSettings("audible")} /></header>
          </section> : librarySource === "all" ? <h2 className="purchase-provider-heading">Audible</h2> : null}
          {libationLoading || (libationStatus?.enabled && !libationBooksLoaded) ? (
            <div className="empty-state">Loading Audible library…</div>
          ) : null}
          {libationError ? <LibationError detail={libationError} /> : null}
          {!audibleNeedsAccount && !libationLoading && !libationError && libationBooksLoaded && libationStatus?.enabled && visibleLibationBooks.length === 0 ? (
            <div className="empty-state">No Libation books loaded yet.</div>
          ) : null}

          <PurchaseRows rows={visibleLibationBooks} total={audibleBookCount} paged={!native && purchaseViewMode !== "grid"} view={purchaseViewMode} list={rows => <div className={`audible-list purchase-book-list purchase-book-list--${purchaseViewMode} audible-list--${purchaseViewMode}${librarySource === "audible" ? " single-store" : ""}`}>
            {rows.map((book) => {
              const isLocal = !!book.localBookId;
              const metaParts = [
                book.authors,
                formatMinutes(book.lengthMinutes),
                audiblePurchaseStatus(book)
              ].filter(part => part);
              return (
                <div key={book.catalogId} className={`audible-row purchase-book-row ${isLocal ? "is-local" : ""}`}>
                  <LibationCoverArt book={book} />
                  <div className="audible-copy">
                    <strong><button type="button" className="purchase-book-open" aria-haspopup="dialog" onClick={() => setAudibleDetailsId(book.catalogId)}>{book.title}</button></strong>
                    {ios ? <span className="audible-row-meta">{metaParts.map((part, index) => <span key={index}>{part}{index < metaParts.length - 1 ? "\u00a0·" : ""}</span>)}</span> : <span>{metaParts.join(" · ")}</span>}
                    <div className="audible-account-tags"><span className="purchase-provider-tag">Audible</span>{book.accounts.map(account => (
                      <small className="audible-account-badge" key={account.profileId}><KeyRound size={10} /> {audibleAccountLabels.get(account.profileId) ?? account.profileName}</small>
                    ))}</div>
                  </div>
                  {audibleAction(book)}
                </div>
              );
            })}
          </div>} />
          {audibleDetailsBook ? <DeferredView><StoreBookDetails
            facts={audibleBookFacts(audibleDetailsBook, id => audibleAccountLabels.get(id))}
            cover={<LibationCoverArt book={audibleDetailsBook} />}
            action={audibleAction(audibleDetailsBook)}
            status={libationError ? <LibationError detail={libationError} /> : null}
            hint={audibleDetailsBook.localBookId ? "This book is on your server. Open it to start listening."
              : currentUser.libationAccess === "approval" ? "Not on your server yet. Request it and an administrator can add it from Audible."
              : "Not on your server yet. Add it from Audible to listen on every device and keep your place in sync."}
            onClose={() => setAudibleDetailsId(null)} /></DeferredView> : null}
        </>
      ) : null}
      </div>
      </div>
    </aside>
  );
}
