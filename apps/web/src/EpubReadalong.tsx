import { EpubAssetLimitError } from "./epub/zip.ts";
import { useColorVision } from "./useColorVision";
import { sentenceHighlightStyle } from "./readerTheme";
import { isBookPosture, isFlatSidePosture, useDeviceFold } from "./deviceFold";
import { prepareEpubRead } from "./streamingEpub";
import { restrictEpubContent } from "./readerContentPolicy";
import { Capacitor } from "@capacitor/core";
import { holdNativeReveal } from "./useNativeTabs";
import { readerPageDrawn, readerPageReset } from "./readerHandoff";
import { classifyPageGesture, narrationTextOffset, pageTurnAtEdge } from "./readerPagination";
import { chaptersNeedingWords, loadChapterWords, sentenceWithWords, type LoadChapterWords } from "./syncWords";
import { beginPageTurnDrag, cancelPageTurn, pageTurnAnimates, runPageTurn, type PageTurnDirection, type PageTurnDrag } from "./readerPageTurn";
import { LocateFixed } from "lucide-react";
import type { EpubBook, EpubCFI, EpubContents as Contents, EpubLocation as Location, EpubRendition as Rendition } from "./epub/index.ts";
import {
  anchorAfterRelocation,
  anchorOnPage,
  findActiveFragmentIndex,
  hrefsMatch,
  inSyncRecoveryGap,
  normalizeSyncNeedle,
  readerStorageKey,
  repeatedNarratedPageTurn,
  shouldTurnToIllustration
} from "./readalong";
import {
  applyReaderThemeColors,
  currentAppPrefersDark,
  type ReaderThemeChoice,
  readReaderThemeChoice,
  resolveReaderTheme,
  watchAppPrefersDark,
  writeReaderThemeChoice
} from "./readerTheme";
import {
  readerFontScaleBucket,
  readStoredFontScale
} from "./readerFontScale";
import { canCatchUp, resolveListeningCfi } from "./readerCatchUp";
import { illustrationGapAt, imageCfiOnPage, watchIllustrationGaps, type IllustrationGap } from "./readerIllustrationGaps";
import { type ReactNode, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { Chapter, SyncFragment, SyncRecoveryGap } from "./types";
import { readStoredValue, writeStoredValue } from "./appStorage";
import {
  readFlatSpreadEnabled,
  readReaderFollowEnabled,
  writeFlatSpreadEnabled,
  writeReaderFollowEnabled
} from "./readalongPreferences";
import { useLandscapeOrientation, useReadingRoomWindow, useWideSpreadWindow } from "./useOrientation";
import { errorMessage } from "./formatting";
import {
  buildDocumentSearchIndex,
  caretAtPoint,
  type DocumentSearchIndex,
  findRangeInSearchIndex,
  type FlattenedTocItem,
  flattenToc,
  fragmentAtIndexPosition,
  type FragmentRange,
  indexPositionForCaret,
  locateFragments,
  pointOnText
} from "./epubDocumentIndex";
import { useEpubOverlayGestures } from "./useEpubOverlayGestures";
import {
  EpubCatchUpControls,
  type EpubPlaybackControls,
  EpubReaderAside,
  EpubReaderFooter,
  EpubReaderHeader,
  EpubReaderRail,
  EpubReaderSheet,
  type EpubSheetKind
} from "./EpubReadalongChrome";

const EMPTY_ILLUSTRATION_GAPS: IllustrationGap[] = [];

export function EpubReadalong({
  bookId,
  storageScope,
  title,
  url,
  loadSource,
  loadCachedSource,
  loadWholeFile,
  listeningChapter,
  syncFragments,
  loadSyncWords,
  syncRecoveryGaps,
  audioChapters,
  positionSeconds,
  followLeadSeconds = 0,
  pageTurnAnimation = false,
  onSeekTo,
  immersive = false,
  onClose,
  chapterTitle = null,
  positionLabel = null,
  playback = null,
  onListen,
  syncTools = null,
  companionSwitcher = null,
  fileUrl
}: {
  bookId: string;
  storageScope: string;
  title: string;
  url: string;
  /** Reads the ebook, from the device when a copy is already there. */
  loadSource?: (url: string, signal: AbortSignal) => Promise<ArrayBuffer | string>;
  loadCachedSource?: (signal?: AbortSignal) => Promise<ArrayBuffer | null>;
  loadWholeFile?: (url: string, signal: AbortSignal) => Promise<ArrayBuffer>;
  listeningChapter: string | null;
  syncFragments: SyncFragment[] | null;
  /** Fetches a chapter's word timings, when the sentences came without them. */
  loadSyncWords?: LoadChapterWords;
  syncRecoveryGaps?: SyncRecoveryGap[];
  audioChapters?: Chapter[];
  positionSeconds: number;
  /** A small optional lead for switching to the next narrated sentence. */
  followLeadSeconds?: number;
  /** Animate a page turned by hand. */
  pageTurnAnimation?: boolean;
  onSeekTo?: (seconds: number) => void;
  /** A full-screen reading surface with its own bars and sheets (the native app). */
  immersive?: boolean;
  onClose?: () => void;
  chapterTitle?: string | null;
  positionLabel?: string | null;
  /** Transport for the book being read, when it is the one playing. */
  playback?: EpubPlaybackControls | null;
  /** Start playing this book, offered when it is not the one playing. */
  onListen?: () => void;
  /** App-level sync actions and notices, shown in the appearance sheet. */
  syncTools?: ReactNode;
  /** Switcher for the book's other files, shown in the contents sheet. */
  companionSwitcher?: ReactNode;
  /** The ebook file itself, offered as a link beside the web reader. */
  fileUrl?: string;
}) {
  const viewerRef = useRef<HTMLDivElement | null>(null);
  const pageTurnAnimationRef = useRef(pageTurnAnimation);
  pageTurnAnimationRef.current = pageTurnAnimation;
  const bookRef = useRef<EpubBook | null>(null);
  const renditionRef = useRef<Rendition | null>(null);
  const epubCfiClassRef = useRef<typeof EpubCFI | null>(null);
  const searchIndexRef = useRef<DocumentSearchIndex | null>(null);
  const searchCursorRef = useRef(0);
  const fragmentRangesRef = useRef<{ doc: Document; href: string; ranges: FragmentRange[] } | null>(null);
  const highlightCfiRef = useRef<string | null>(null);
  const narratedRangeRef = useRef<{ index: DocumentSearchIndex; start: number; length: number; contents: Contents } | null>(null);
  const highlightStyleRef = useRef("");
  const highlightedFragmentRef = useRef(-1);
  const narratedFragmentRef = useRef<SyncFragment | null>(null);
  const autoNavHrefRef = useRef<string | null>(null);
  const followFailuresRef = useRef(0);
  const lastLocationRef = useRef<Location | null>(null);
  const locationRef = useRef<Location | null>(null);
  // The place being read, as a CFI: what the reader reopens to and turns
  // back to after a resize or reflow. It only moves once its page has gone
  // off screen, so a relayout that starts the same page a few words earlier
  // does not walk the remembered place backwards on every reopen.
  const anchorCfiRef = useRef<string | null>(null);
  const pendingFollowTargetRef = useRef<{
    target: { href: string } | { cfi: string };
    retried: boolean;
  } | null>(null);
  // While the reader is putting the page back where it was — opening the
  // book, or laying it out again after a resize or a text-size change — it
  // passes through the pages between the top of the chapter and the
  // remembered place. Until it arrives, those pages must not be mistaken
  // for somewhere the listener turned to.
  const restoringUntilRef = useRef(0);
  // Set once the listener turns a page themselves: the reader stops putting
  // the page back and follows them instead.
  const handNavigatedRef = useRef(false);
  const readerNavigationVersionRef = useRef(0);
  const beginRestore = useCallback(() => {
    // A deadline, so a place that never resolves cannot freeze the anchor.
    restoringUntilRef.current = performance.now() + 5000;
  }, []);
  const syncFragmentsRef = useRef<SyncFragment[] | null>(syncFragments);
  const onSeekToRef = useRef(onSeekTo);
  const loadSourceRef = useRef(loadSource);
  const loadCachedSourceRef = useRef(loadCachedSource);
  const loadWholeFileRef = useRef(loadWholeFile);
  // Bumped whenever the page reflows (text size, zoom, window resize): the
  // markers were measured against the old layout and the narrated sentence
  // may have moved to another page.
  const [relayoutTick, setRelayoutTick] = useState(0);
  const handledRelayoutRef = useRef(0);
  const attachedDocsRef = useRef<WeakSet<Document>>(new WeakSet());
  const touchStartRef = useRef<{ x: number; y: number; at: number } | null>(null);
  // When a tap was handled on touchend, the click iOS may still send for it
  // must not be handled again.
  const lastTouchTapRef = useRef(0);
  const readerUrlRef = useRef(url);
  if (readerUrlRef.current !== url) {
    readerUrlRef.current = url;
    lastLocationRef.current = null;
    anchorCfiRef.current = null;
    pendingFollowTargetRef.current = null;
    restoringUntilRef.current = 0;
    handNavigatedRef.current = false;
  }
  syncFragmentsRef.current = syncFragments;
  onSeekToRef.current = onSeekTo;
  loadSourceRef.current = loadSource;
  loadCachedSourceRef.current = loadCachedSource;
  loadWholeFileRef.current = loadWholeFile;
  const [toc, setToc] = useState<FlattenedTocItem[]>([]);
  const [location, setLocation] = useState<Location | null>(null);
  const [activeHref, setActiveHref] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [errorDetail, setErrorDetail] = useState<string | null>(null);
  const [isReady, setIsReady] = useState(false);
  const [illustrationResult, setIllustrationResult] = useState<{
    url: string;
    fragments: SyncFragment[];
    audioChapters: Chapter[] | undefined;
    toc: FlattenedTocItem[];
    gaps: IllustrationGap[];
  } | null>(null);
  // The book is still downloading or unpacking after a while: worth a word
  // to the listener, never a reason to give up on a slow connection.
  const [slowToOpen, setSlowToOpen] = useState(false);
  // The full-screen reader opens under the native cover. Keep the cover up
  // until the first page has drawn, so the reader arrives once.
  const firstPageDrawnRef = useRef(() => {});
  useLayoutEffect(() => {
    if (!immersive) return;
    readerPageReset();
    holdNativeReveal(new Promise<void>((resolve) => { firstPageDrawnRef.current = resolve; }));
  }, [immersive]);
  useEffect(() => {
    if (!isReady && !error) return;
    firstPageDrawnRef.current();
  }, [error, isReady]);
  // The iPad shows the reader once its page has a place in the book, so its
  // footer opens on that place rather than on the interim "Ready".
  const placed = !!location;
  useEffect(() => {
    if (immersive && ((isReady && placed) || error)) readerPageDrawn();
  }, [error, immersive, isReady, placed]);
  const [follow, setFollowState] = useState(readReaderFollowEnabled);
  // Bumped when the listener explicitly asks to return. Follow may already be
  // on, so setting the same boolean is not enough to rerun navigation.
  const [followRequest, setFollowRequest] = useState(0);
  // Follow as of the latest decision rather than the latest render. A page
  // turned by hand stops following at once; an effect still holding the
  // rendered value must not move the page back before React catches up.
  const followRef = useRef(follow);
  // The page a narration turn last left from, and where it was sent. When
  // epub.js lands on that same page again the sentence sits on a page
  // boundary it cannot show, and asking again would only redraw the page on
  // every position update.
  const lastKeepRef = useRef<{ cfi: string; from: string; layout: number } | null>(null);
  const setFollow = useCallback((value: boolean | ((prev: boolean) => boolean)) => {
    if (typeof value === "boolean") {
      followRef.current = value;
    }
    setFollowState((prev) => {
      const next = typeof value === "function" ? value(prev) : value;
      followRef.current = next;
      writeReaderFollowEnabled(next);
      return next;
    });
  }, []);
  const { mode: colorVision, strongerCues } = useColorVision();
  const [readerThemeChoice, setReaderThemeChoice] = useState<ReaderThemeChoice>(() =>
    readReaderThemeChoice()
  );
  // Whether the app is in its dark look, for the auto theme; follows the
  // system theme and the iOS appearance setting while the reader is open.
  const [appDark, setAppDark] = useState(currentAppPrefersDark);
  useEffect(() => watchAppPrefersDark(setAppDark), []);
  const readerTheme = resolveReaderTheme(readerThemeChoice, appDark);
  // Held open like a book, the reader sets a page on each half, the gap
  // between them on the fold. Laid flat on its side it does the same unless
  // the reader chose a single page. The change re-lays the chapter out, so it turns
  // back to the remembered place the way a resize does.
  const deviceFold = useDeviceFold();
  const readerLandscape = useLandscapeOrientation();
  const fontScaleBucket = readerFontScaleBucket(
    deviceFold.posture,
    readerLandscape ? "landscape" : "portrait"
  );
  const [fontScale, setFontScale] = useState(() => readStoredFontScale(fontScaleBucket, readStoredValue));
  // The look a freshly opened book is styled with, and what the open one has
  // been given so far, so a change re-styles it exactly once.
  const colorVisionRef = useRef(colorVision);
  colorVisionRef.current = colorVision;
  const readerThemeRef = useRef(readerTheme);
  readerThemeRef.current = readerTheme;
  const fontScaleRef = useRef(fontScale);
  fontScaleRef.current = fontScale;
  const appliedReaderColorsRef = useRef("");
  const appliedFontScaleRef = useRef<number | null>(null);
  const fontScaleBucketRef = useRef(fontScaleBucket);
  const fontScaleBucketChanged = fontScaleBucketRef.current !== fontScaleBucket;
  // Closing, opening, or rotating swaps to that layout's remembered size,
  // rather than carrying whatever size the other layout was left at.
  useEffect(() => {
    if (fontScaleBucketRef.current === fontScaleBucket) return;
    fontScaleBucketRef.current = fontScaleBucket;
    setFontScale(readStoredFontScale(fontScaleBucket, readStoredValue));
  }, [fontScaleBucket]);
  const [focusMode, setFocusMode] = useState(false);
  // The web reader is a reading room: contents down one side, the page in
  // the middle, narration and sync down the other. A window too narrow for
  // the contents rail reads full screen instead, and one too narrow for the
  // third column keeps those controls in the appearance sheet.
  const roomWindow = useReadingRoomWindow();
  const roomFits = roomWindow !== "narrow";
  const roomAside = roomWindow === "wide";
  // Full screen: the native reader always, the web reader in focus mode or a
  // narrow window. The bars fade out for reading and a tap on blank page
  // brings them back.
  const fullscreen = immersive || focusMode || !roomFits;
  const iosReader = immersive && document.documentElement.classList.contains("platform-ios");
  // Immersive is the native reader; only the web reader's focus mode borrows
  // the spread from a wide window.
  const webSpreadWindow = useWideSpreadWindow() && !immersive && !Capacitor.isNativePlatform();
  const [flatSpread, setFlatSpreadState] = useState(readFlatSpreadEnabled);
  const setFlatSpread = useCallback((enabled: boolean) => {
    setFlatSpreadState(enabled);
    writeFlatSpreadEnabled(enabled);
  }, []);
  const flatSide = isFlatSidePosture(deviceFold);
  const bookSpread = fullscreen
    && (isBookPosture(deviceFold) || (flatSide && flatSpread) || webSpreadWindow);
  useEffect(() => {
    const rendition = renditionRef.current;
    if (!isReady || !rendition) return;
    const mode = bookSpread ? "always" : "none";
    if ((rendition.settings as { spread?: string }).spread === mode) return;
    const applySpread = () => {
      const anchor = anchorCfiRef.current;
      if (anchor) beginRestore();
      rendition.spread(mode, 0);
      // spread() takes the stage's new size but leaves the page it already
      // laid out at the old height. A fold changes both at once, and the
      // resize that follows then finds nothing to do, so the page would
      // overflow the stage. Lay it out again instead.
      rendition.clear();
      void rendition.display(anchor ?? undefined).catch(() => undefined);
      setRelayoutTick((tick) => tick + 1);
    };
    if (!webSpreadWindow) {
      applySpread();
      return;
    }
    // On the web the spread arrives with focus mode itself. Let the stage take
    // its full-screen size first, or the columns keep the old page height.
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(applySpread);
    });
    return () => cancelAnimationFrame(frame);
  }, [beginRestore, bookSpread, isReady, webSpreadWindow]);
  const fullscreenRef = useRef(fullscreen);
  fullscreenRef.current = fullscreen;
  const [chromeHidden, setChromeHidden] = useState(false);
  const [sheet, setSheet] = useState<EpubSheetKind>(null);
  const sheetRef = useRef(sheet);
  sheetRef.current = sheet;
  const locationStorageKey = readerStorageKey(storageScope, bookId, "location");
  const openingPreferenceKey = `operalibre.reader.${storageScope}.opening`;
  const returnLocationKey = `${locationStorageKey}.return.${url.split("?")[0]}`;
  const [openAtListening, setOpenAtListening] = useState(() => readStoredValue(openingPreferenceKey) === "listening");
  // Freeze the launch decision. Later audio updates only refresh the manual action.
  const openingChoiceRef = useRef({
    enabled: openAtListening,
    chapter: listeningChapter,
    following: follow && !!syncFragments?.length
  });
  const [returnLocation, setReturnLocation] = useState(() => readStoredValue(returnLocationKey));
  const [catchUpCfi, setCatchUpCfi] = useState<string | null>(null);
  const [catchUpNotice, setCatchUpNotice] = useState("");
  const [offerOpeningPreference, setOfferOpeningPreference] = useState(false);
  const [catchUpBusy, setCatchUpBusy] = useState(false);
  const changeOpeningPreference = (enabled: boolean) => {
    setOpenAtListening(enabled);
    writeStoredValue(openingPreferenceKey, enabled ? "listening" : "reading");
    setOfferOpeningPreference(false);
  };
  const sheetRootRef = useRef<HTMLElement | null>(null);
  const railRef = useRef<HTMLElement | null>(null);
  // A long table of contents opens on the chapter being read, not at the top.
  // The scroll runs after the sheet has settled to its card height and moves
  // only the sheet's own scrollbar (scrollIntoView would scroll ancestors and
  // make the sheet flash full-height as it opens).
  useEffect(() => {
    if (sheet !== "contents") {
      return;
    }
    const raf = requestAnimationFrame(() => {
      const root = sheetRootRef.current;
      const current = root?.querySelector<HTMLElement>(".epub-toc button.current");
      if (!root || !current) {
        return;
      }
      root.scrollTop = Math.max(0, current.offsetTop - root.clientHeight / 2 + current.offsetHeight / 2);
    });
    return () => cancelAnimationFrame(raf);
  }, [sheet]);

  // Following has taken ownership from the remembered reading page. The
  // relocation it causes establishes the new anchor, so neither the post-open
  // settling loop nor a restore still in progress pulls the reader back to
  // the saved place a moment later (and strands a chapter jump that is only
  // ever attempted once).
  const followTakesPage = useCallback((target: { href: string } | { cfi: string }) => {
    readerNavigationVersionRef.current += 1;
    pendingFollowTargetRef.current = { target, retried: false };
    anchorCfiRef.current = null;
    restoringUntilRef.current = 0;
  }, []);

  // A chapter that fails to load would otherwise strand the reader: the effect
  // below asks for each destination once. Ask again, less and less often, while
  // the narration still wants it and the listener has not turned a page.
  const displayFollowed = useCallback((rendition: Rendition, target: string) => {
    void rendition.display(target).then(() => {
      followFailuresRef.current = 0;
    }, () => {
      const wait = Math.min(1000 * 2 ** followFailuresRef.current, 10_000);
      followFailuresRef.current += 1;
      window.setTimeout(() => {
        if (renditionRef.current !== rendition || !followRef.current || autoNavHrefRef.current !== target) return;
        autoNavHrefRef.current = null;
        setFollowRequest((request) => request + 1);
      }, wait);
    });
  }, []);

  const resumeFollowing = useCallback(() => {
    highlightedFragmentRef.current = -1;
    lastKeepRef.current = null;
    // A chapter jump that was pulled back or never landed must be retried:
    // asking to follow again is exactly the listener saying "take me there".
    autoNavHrefRef.current = null;
    setFollow(true);
    setFollowRequest((request) => request + 1);
  },[setFollow]);

  const tapFragment = useCallback((fragment: SyncFragment) => {
    onSeekToRef.current?.(fragment.startSeconds);
    highlightedFragmentRef.current = -1;
    lastKeepRef.current = null;
  }, []);

  // Turning a page by hand means the listener wants to read ahead (or
  // back); the narration marker must not drag the page away again until they
  // ask to return.
  const navigateByHand = useCallback((action: () => unknown) => {
    readerNavigationVersionRef.current += 1;
    pendingFollowTargetRef.current = null;
    if ((syncFragmentsRef.current?.length ?? 0) > 0) {
      setFollow(false);
    }
    // The listener is driving now; where they stop is the remembered place.
    handNavigatedRef.current = true;
    restoringUntilRef.current = 0;
    void action();
  },[setFollow]);

  // epub.js runs its turns from animation frames, which the web view
  // withholds until a page-turn transition has been given its new page. An
  // idle queue's turn is run at once instead; a busy one keeps its order and
  // the page simply turns without the motion.
  const turnWithinTransition = useCallback((rendition: Rendition, direction: PageTurnDirection) => {
    const queue = rendition.q;
    const idle = queue.length() === 0 && !queue.running;
    void (direction === "next" ? rendition.next() : rendition.prev());
    return idle ? queue.dequeue() : null;
  }, []);
  // Nothing lies past either end of the book, so nothing turns there.
  const pageTurns = useCallback((direction: PageTurnDirection) => {
    const page = locationRef.current;
    return direction === "next" ? !page?.atEnd : !page?.atStart;
  }, []);

  const turnPage = useCallback((direction: PageTurnDirection) => {
    navigateByHand(() => {
      const rendition = renditionRef.current;
      if (!rendition) return;
      if (pageTurns(direction) && pageTurnAnimationRef.current && viewerRef.current) {
        runPageTurn(viewerRef.current, direction, () => turnWithinTransition(rendition, direction));
      } else {
        void (direction === "next" ? rendition.next() : rendition.prev());
      }
    });
  }, [navigateByHand, pageTurns, turnWithinTransition]);

  // A page lifted by a dragging finger. The reader turns as the drag begins;
  // putting the page down turns it back and resumes following, as if it had
  // not been touched.
  const beginPageDrag = useCallback((direction: PageTurnDirection): PageTurnDrag | null => {
    const rendition = renditionRef.current;
    const stage = viewerRef.current;
    if (!rendition || !stage || !pageTurnAnimationRef.current || !pageTurns(direction)) return null;
    // Checked before the reader is told a hand is turning the page: a drag
    // that cannot start must leave following as it was.
    if (!pageTurnAnimates(stage)) return null;
    const wasFollowing = followRef.current;
    let drag: PageTurnDrag | null = null;
    navigateByHand(() => {
      drag = beginPageTurnDrag(
        stage,
        direction,
        () => turnWithinTransition(rendition, direction),
        async () => {
          if (renditionRef.current !== rendition) return;
          await (direction === "next" ? rendition.prev() : rendition.next());
          if (wasFollowing) setFollow(true);
        }
      );
    });
    return drag;
  }, [navigateByHand, pageTurns, setFollow, turnWithinTransition]);

  const ensureSearchIndex = useCallback((doc: Document) => {
    if (!searchIndexRef.current || searchIndexRef.current.doc !== doc) {
      searchIndexRef.current = buildDocumentSearchIndex(doc);
      searchCursorRef.current = 0;
      fragmentRangesRef.current = null;
    }
    return searchIndexRef.current;
  }, []);

  // WKWebView does not deliver taps made on the epub iframe's own document to
  // its listeners, so in the full-screen reader an app-layer overlay catches
  // taps instead (the reader chrome, in this same layer, receives them
  // reliably). The overlay reports a page-relative x and the tapped point in
  // window coordinates; this resolves the point to a page turn, a sentence
  // seek, or a bar toggle.
  const handleOverlayTap = useCallback(
    (x: number, clientX: number, clientY: number) => {
      const rendition = renditionRef.current;
      const stageWidth = viewerRef.current?.getBoundingClientRect().width ?? 0;
      // The app-layer catcher can extend into the stage wrapper's safe-area
      // padding. Clamp that space to the page edge: otherwise a tap just past
      // the iframe is rejected as an edge turn, then translated into the
      // EPUB's next hidden column and mistaken for a sentence seek.
      const stageX = Math.max(0, Math.min(stageWidth, x));
      const edge = pageTurnAtEdge(stageX, stageWidth);
      if (edge === "prev") {
        turnPage("prev");
        return;
      }
      if (edge === "next") {
        turnPage("next");
        return;
      }
      // Middle: seek to the tapped sentence, if the tap landed on one.
      const contentsList = ([] as Contents[]).concat(
        rendition?.getContents() ?? []
      );
      const contents = contentsList.find((candidate) => candidate?.document?.body);
      const doc = contents?.document;
      const frame = doc?.defaultView?.frameElement as HTMLElement | undefined;
      const fragments = syncFragmentsRef.current;
      if (doc && frame && fragments && fragments.length > 0) {
        const frameBox = frame.getBoundingClientRect();
        const innerX = clientX - frameBox.left;
        const innerY = clientY - frameBox.top;
        const caret = caretAtPoint(doc, innerX, innerY);
        if (caret && pointOnText(caret.node, innerX, innerY)) {
          const index = ensureSearchIndex(doc);
          const position = indexPositionForCaret(index, caret.node, caret.offset);
          if (position >= 0) {
            const href = locationRef.current?.start?.href ?? "";
            if (
              !fragmentRangesRef.current ||
              fragmentRangesRef.current.doc !== doc ||
              fragmentRangesRef.current.href !== href
            ) {
              fragmentRangesRef.current = { doc, href, ranges: locateFragments(index, fragments, href) };
            }
            const fragmentIndex = fragmentAtIndexPosition(fragmentRangesRef.current.ranges, position);
            if (fragmentIndex >= 0) {
              tapFragment(fragments[fragmentIndex]);
              return;
            }
          }
        }
      }
      setChromeHidden((hidden) => !hidden);
    },
    [ensureSearchIndex, tapFragment, turnPage]
  );

  const {
    tapzonesRef,
    handleOverlayPointerDown,
    handleOverlayPointerMove,
    handleOverlayPointerUp,
    handleOverlayPointerCancel
  } = useEpubOverlayGestures({
    viewerRef,
    beginPageDrag,
    turnPage,
    handleOverlayTap
  });

  useEffect(() => {
    const stage = viewerRef.current;
    if (!stage) {
      return;
    }

    let cancelled = false;
    const debugLog = (entry: string) => {
      if (import.meta.env.DEV) {
        window.__operalibreReaderOpens = [...(window.__operalibreReaderOpens ?? []), `${Math.round(performance.now())}:${entry}`];
      }
    };
    debugLog(`effect:${url.slice(-8)}:${locationStorageKey.slice(-12)}`);
    setToc([]);
    setLocation(null);
    setActiveHref("");
    setError(null);
    setErrorDetail(null);
    setIsReady(false);
    setSlowToOpen(false);
    handNavigatedRef.current = false;
    searchIndexRef.current = null;
    searchCursorRef.current = 0;
    fragmentRangesRef.current = null;
    highlightCfiRef.current = null;
    narratedRangeRef.current = null;
    highlightedFragmentRef.current = -1;
    autoNavHrefRef.current = null;
    attachedDocsRef.current = new WeakSet();

    const abortController = new AbortController();
    let readyTimeout: number | null = null;
    let resizeObserver: ResizeObserver | null = null;
    let book: EpubBook | null = null;
    let rendition: Rendition | null = null;
    let displayRequested = false;
    const handleRelocated = (nextLocation: Location) => {
      lastLocationRef.current = nextLocation;
      locationRef.current = nextLocation;
      setLocation(nextLocation);
      setIsReady(true);
      if (import.meta.env.DEV) {
        const container = viewerRef.current?.querySelector<HTMLElement>(".epub-container");
        debugLog(
          `relocated:${nextLocation.start?.cfi}..${nextLocation.end?.cfi}:p${nextLocation.start?.displayed?.page}/${nextLocation.start?.displayed?.total}:sl${container?.scrollLeft}/${container?.clientWidth}/${container?.scrollWidth}:anchor=${anchorCfiRef.current}`
        );
      }
      const EpubCfiClass = epubCfiClassRef.current;
      const pendingNavigation = pendingFollowTargetRef.current;
      const pendingFollow = pendingNavigation?.target;
      if (pendingFollow && followRef.current) {
        let arrived = false;
        if ("href" in pendingFollow) {
          arrived = hrefsMatch(nextLocation.start?.href ?? "", pendingFollow.href);
        } else if (EpubCfiClass && nextLocation.start?.cfi && nextLocation.end?.cfi) {
          try {
            const compare = new EpubCfiClass();
            arrived = compare.compare(pendingFollow.cfi, nextLocation.start.cfi) >= 0
              && compare.compare(pendingFollow.cfi, nextLocation.end.cfi) < 0;
          } catch {
            // A transient, incomplete location cannot acknowledge navigation.
          }
        }
        if (!arrived && "cfi" in pendingFollow && rendition && viewerRef.current) {
          arrived = imageCfiOnPage(
            ([] as Contents[]).concat(rendition.getContents()),
            pendingFollow.cfi, viewerRef.current.getBoundingClientRect()
          );
        }
        // A restore that was already running can report its old page after
        // Follow takes over. Do not adopt that page as the new reading anchor.
        if (!arrived) {
          // The stale restore can finish before Follow's first location report,
          // so its original display may never be acknowledged. Reassert the
          // destination once; retain the page-boundary loop guard if epub.js
          // cannot put that point on screen even after the retry.
          if (!pendingNavigation.retried) {
            pendingNavigation.retried = true;
            void rendition?.display("href" in pendingFollow ? pendingFollow.href : pendingFollow.cfi)
              .catch(() => undefined);
          }
          return;
        }
        pendingFollowTargetRef.current = null;
        // Only suppress a page correction that never arrived. Once it did,
        // a later stale restore must be allowed to request the same turn again.
        lastKeepRef.current = null;
        autoNavHrefRef.current = null;
      }
      const restoring = performance.now() < restoringUntilRef.current;
      const update = anchorAfterRelocation(
        anchorCfiRef.current,
        { start: nextLocation.start?.cfi, end: nextLocation.end?.cfi },
        (a, b) => (EpubCfiClass ? new EpubCfiClass().compare(a, b) : 0),
        restoring
      );
      if (update.arrived) {
        restoringUntilRef.current = 0;
      }
      if (update.anchor && update.anchor !== anchorCfiRef.current) {
        anchorCfiRef.current = update.anchor;
        writeStoredValue(locationStorageKey, update.anchor);
      }
    };

    // Tapping a sentence seeks the audio to it and resumes following. The
    // narrated sentence's own marker has its own click handler (an SVG
    // overlay), so clicks landing on that overlay are left to it.
    // The narrated sentence under a tap, if the tap landed on one.
    const fragmentUnderTap = (doc: Document, clientX: number, clientY: number): SyncFragment | null => {
      const fragments = syncFragmentsRef.current;
      if (!fragments || fragments.length === 0) {
        return null;
      }
      const caret = caretAtPoint(doc, clientX, clientY);
      // Caret lookup snaps to the nearest text; a tap in a margin must not
      // read as a tap on the closest sentence.
      if (!caret || !pointOnText(caret.node, clientX, clientY)) {
        return null;
      }
      const index = ensureSearchIndex(doc);
      const position = indexPositionForCaret(index, caret.node, caret.offset);
      if (position < 0) {
        return null;
      }
      const href = locationRef.current?.start?.href ?? "";
      if (
        !fragmentRangesRef.current ||
        fragmentRangesRef.current.doc !== doc ||
        fragmentRangesRef.current.href !== href
      ) {
        fragmentRangesRef.current = { doc, href, ranges: locateFragments(index, fragments, href) };
      }
      const fragmentIndex = fragmentAtIndexPosition(fragmentRangesRef.current.ranges, position);
      return fragmentIndex < 0 ? null : fragments[fragmentIndex];
    };
    const handleTap = (doc: Document, target: Element | null, clientX: number, clientY: number) => {
      if (target?.closest?.("a, button, input, textarea, select, svg")) {
        return;
      }
      // Full screen reads like a paper book: narrow outer margins turn it,
      // the text seeks to the tapped sentence, and a tap on nothing in
      // particular shows or hides the bars.
      if (fullscreenRef.current) {
        // The chapter is one wide, scrolled document; the visible page is
        // the stage's box in the app's own coordinates.
        const frame = doc.defaultView?.frameElement;
        const stage = viewerRef.current?.getBoundingClientRect();
        if (frame && stage && stage.width > 0) {
          const rawX = frame.getBoundingClientRect().left + clientX - stage.left;
          const x = Math.max(0, Math.min(stage.width, rawX));
          const edge = pageTurnAtEdge(x, stage.width);
          if (edge === "prev") {
            turnPage("prev");
            return;
          }
          if (edge === "next") {
            turnPage("next");
            return;
          }
        }
      }
      const fragment = fragmentUnderTap(doc, clientX, clientY);
      if (fragment) {
        tapFragment(fragment);
      } else if (fullscreenRef.current) {
        setChromeHidden((hidden) => !hidden);
      }
    };
    const handleContentClick = (event: MouseEvent) => {
      // A tap already handled on touchend; iOS may still send its click.
      if (performance.now() - lastTouchTapRef.current < 700) {
        return;
      }
      const doc = (event.target as Node | null)?.ownerDocument;
      if (doc) {
        handleTap(doc, event.target as Element | null, event.clientX, event.clientY);
      }
    };
    const handleTouchStart = (event: TouchEvent) => {
      const touch = event.touches[0];
      touchStartRef.current = touch ? { x: touch.clientX, y: touch.clientY, at: performance.now() } : null;
    };
    const handleTouchMove = (event: TouchEvent) => {
      event.preventDefault();
    };
    const handleTouchEnd = (event: TouchEvent) => {
      const start = touchStartRef.current;
      const touch = event.changedTouches[0];
      touchStartRef.current = null;
      if (!start || !touch) {
        return;
      }
      const deltaX = touch.clientX - start.x;
      const deltaY = touch.clientY - start.y;
      const duration = performance.now() - start.at;
      const gesture = classifyPageGesture(deltaX, deltaY, duration);
      // iOS withholds the click for a touch whose move was cancelled (the
      // scroll lock above), and a finger rarely lands perfectly still, so a
      // tap is recognised here rather than waited for as a click.
      if (gesture === "tap") {
        const target = event.target as Element | null;
        if (target?.closest?.("a, button, input, textarea, select")) {
          return;
        }
        lastTouchTapRef.current = performance.now();
        const doc = (event.target as Node | null)?.ownerDocument;
        if (doc) {
          handleTap(doc, target, touch.clientX, touch.clientY);
        }
        return;
      }
      if (gesture === null) {
        return;
      }
      turnPage(gesture);
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "ArrowRight" || event.key === "PageDown") {
        event.preventDefault();
        turnPage("next");
      } else if (event.key === "ArrowLeft" || event.key === "PageUp") {
        event.preventDefault();
        turnPage("prev");
      }
    };
    const attachToDocument = (doc: Document) => {
      if (attachedDocsRef.current.has(doc)) {
        return;
      }
      attachedDocsRef.current.add(doc);
      doc.addEventListener("click", handleContentClick);
      doc.addEventListener("touchstart", handleTouchStart, { passive: true });
      // A paginated chapter is one wide, column-laid-out document. iOS lets a
      // finger drag it sideways (and the page behind it) even with overflow
      // hidden, which tears the page mid-column whenever the reader isn't
      // actively snapping back to the narration. Pages turn by swipe or tap.
      doc.addEventListener("touchmove", handleTouchMove, { passive: false });
      doc.addEventListener("touchend", handleTouchEnd);
      doc.addEventListener("keydown", handleKeyDown);
    };
    const handleRendered = () => {
      debugLog("rendered");
      setIsReady(true);
      if (rendition) {
        // A fold/resize can replace the page view after the resize observer
        // has already requested a marker redraw. Once the new view actually
        // exists, rerun the read-along effect so the still-active sentence is
        // painted into that view as well.
        if (pendingFollowTargetRef.current && followRef.current) {
          // The first turn can run before content hooks apply the current
          // font size. A newly rendered view permits one fresh attempt.
          autoNavHrefRef.current = null;
          pendingFollowTargetRef.current.retried = false;
        }
        if (highlightCfiRef.current || pendingFollowTargetRef.current) {
          setRelayoutTick((tick) => tick + 1);
        }
      }
      const contentsList = ([] as Contents[]).concat(
        rendition?.getContents() ?? []
      );
      for (const contents of contentsList) {
        if (contents?.document) {
          attachToDocument(contents.document);
        }
      }
    };

    // A resize clears epub.js's page and epub.js lays it out again only once
    // it has reported a location, which trails the first display by a frame.
    // A fold, rotation or late toolbar row in that frame would otherwise
    // leave the reader blank.
    const handleResized = () => {
      const reported = !!rendition?.location?.start;
      if (!displayRequested || cancelled || !rendition || reported) {
        return;
      }
      if (anchorCfiRef.current) {
        beginRestore();
      }
      void rendition.display(anchorCfiRef.current ?? undefined).catch(() => undefined);
    };

    const openBook = async () => {
      // The reader's code and the book's first request each cost a round
      // trip to the server; fetch both at once rather than one after the other.
      const epubModuleLoad = import("./epub/index.ts");
      epubModuleLoad.catch(() => undefined);
      try {
        readyTimeout = window.setTimeout(() => {
          if (!cancelled) {
            setSlowToOpen(true);
          }
        }, 12000);

        const source = loadSourceRef.current
          ? await loadSourceRef.current(url, abortController.signal)
          : url;
        const readCached = loadCachedSourceRef.current;
        const prepared = await prepareEpubRead(
          source, abortController.signal,
          readCached ? () => readCached(abortController.signal) : undefined,
          loadWholeFileRef.current
        );
        const epubModule = await epubModuleLoad.catch((error: unknown) => {
          prepared.archive?.destroy();
          throw error;
        });
        epubCfiClassRef.current = epubModule.EpubCFI;
        if (cancelled || !viewerRef.current) {
          prepared.archive?.destroy();
          return;
        }
        if (prepared.archive) {
          book = epubModule.openEpub(prepared.archive);
        } else {
          if (!prepared.data.byteLength) throw new Error("EPUB response was empty");
          book = epubModule.openEpub(prepared.data);
        }
        await book.opened;
        if (cancelled || !viewerRef.current) {
          return;
        }
        restrictEpubContent(book, prepared.archive && typeof source === "string" ? source : undefined);

        rendition = book.renderTo(viewerRef.current, { spread: "none" });

        // Keep touch from scrolling the chapter document itself; navigation
        // is by page turn only. The chapter is its own document, so it needs
        // its own text-size-adjust: without it iOS enlarges the text in
        // landscape, reflowing the page under the narration highlight.
        const readerLockRules = {
          html: {
            "touch-action": "none !important",
            "overscroll-behavior": "none !important",
            "-webkit-text-size-adjust": "100% !important",
            "text-size-adjust": "100% !important"
          }
        };
        // One stylesheet for every look; the colours come from custom
        // properties set per theme (see applyReaderThemeColors).
        rendition.themes.register("operalibre", {
          body: {
            color: "var(--reader-ink) !important",
            background: "var(--reader-page) !important",
            "font-family": "Georgia, 'Times New Roman', serif !important",
            "line-height": "1.78 !important",
            padding: "0 5% !important",
            // The narrow phone column plus em-dash-joined words makes justified
            // text open large gaps between words; left align reads cleanly and
            // hyphenation keeps the ragged edge tidy.
            "text-align": "left !important",
            "-webkit-hyphens": "auto",
            hyphens: "auto"
          },
          // Every EPUB built by Project Gutenberg's ebookmaker letterboxes
          // its cover in a grey box; let the page colour show instead.
          ".x-ebookmaker-cover": {
            background: "transparent !important"
          },
          p: {
            "margin-bottom": "1.15em !important",
            "text-align": "left !important",
            "-webkit-hyphens": "auto",
            hyphens: "auto",
            ...(iosReader ? { orphans: "2 !important", widows: "2 !important" } : {})
          },
          ...(iosReader ? {
            "h1, h2, h3": {
              "line-height": "1.25 !important",
              "font-weight": "600 !important",
              "margin-block-start": "0 !important",
              "break-after": "avoid"
            }
          } : {}),
          "p, li, blockquote, div": { "text-align": "left !important" },
          a: { color: "var(--reader-link) !important", "text-decoration": "underline !important" },
          img: { "max-width": "100% !important", height: "auto !important" },
          ...readerLockRules
        });

        // Style the pages before the first one is laid out. Applying the
        // theme and text size afterwards reflows the chapter under a stage
        // still scrolled to the old page, which then shows earlier words than
        // the remembered place, and that earlier page gets saved in its turn.
        rendition.themes.select("operalibre");
        applyReaderThemeColors(rendition.themes, readerThemeRef.current, colorVisionRef.current);
        appliedReaderColorsRef.current = `${readerThemeRef.current}:${colorVisionRef.current}`;
        rendition.themes.fontSize(`${fontScaleRef.current}%`);
        appliedFontScaleRef.current = fontScaleRef.current;

        bookRef.current = book;
        renditionRef.current = rendition;
        rendition.on("relocated", handleRelocated);
        rendition.on("rendered", handleRendered);
        rendition.on("resized", handleResized);
        if (prepared.archive) {
          const activeBook = book;
          // Streamed images and fonts load lazily in the page. If the network
          // drops before they arrive, lay the page out again from a local copy.
          rendition.hooks.content.register((contents: Contents) => {
            const assetFailed = () => {
              void activeBook.recoverAssets().then((recovered) => {
                if (!recovered || cancelled || !rendition) return;
                rendition.clear();
                return rendition.display(anchorCfiRef.current ?? locationRef.current?.start?.cfi ?? undefined);
              }).catch((error: unknown) => {
                if (cancelled || abortController.signal.aborted || !(error instanceof EpubAssetLimitError)) return;
                setError("This EPUB could not be opened offline.");
                setErrorDetail(error.message);
              });
            };
            contents.document.addEventListener("error", (event) => {
              if ((event.target as Node | null)?.nodeType === Node.ELEMENT_NODE) assetFailed();
            }, true);
            contents.document.fonts?.addEventListener("loadingerror", assetFailed);
            // The frame load event can precede this hook. Catch failures
            // already completed before the listeners were installed.
            if (Array.from(contents.document.images).some(image =>
              image.hasAttribute("src") && image.complete && image.naturalWidth === 0
            ) || Array.from(contents.document.fonts ?? []).some(font => font.status === "error")) {
              assetFailed();
            }
          });
        }
        if (import.meta.env.DEV) {
          // Inspectable from the console while developing the reader.
          window.__operalibreReader = { book, rendition };
          window.__operalibreReaderOpens = [...(window.__operalibreReaderOpens ?? []), `${Math.round(performance.now())}:${url.slice(-12)}`];
        }

        book.loaded.navigation
          .then((navigation) => {
            if (!cancelled && book) {
              setToc(flattenToc(navigation.toc, book));
            }
          })
          .catch(() => {
            if (!cancelled) {
              setToc([]);
            }
          });

        // Reopen where the listener left off; when narration is being
        // followed the marker moves the page again as soon as it is known.
        const savedLocation = readStoredValue(locationStorageKey);
        let startAt = anchorCfiRef.current ?? savedLocation;
        const originalLocation = startAt;
        const openingChoice = openingChoiceRef.current;
        // Consume this once, including failed matches and loads. Reflow never retries it.
        openingChoiceRef.current = { enabled: false, chapter: null, following: false };
        if (openingChoice.enabled && !openingChoice.following) {
          try {
            const navigation = await book.loaded.navigation;
            const target = await resolveListeningCfi(book, flattenToc(navigation.toc, book), openingChoice.chapter);
            if (cancelled) return;
            if (!handNavigatedRef.current && canCatchUp(startAt, target, (a, b) => new epubModule.EpubCFI().compare(a, b))) {
              writeStoredValue(returnLocationKey, startAt!);
              setReturnLocation(startAt);
              startAt = target;
              setCatchUpNotice(`Opened at ${openingChoice.chapter}.`);
            }
          } catch {
            // An unavailable chapter preserves the saved reading place.
          }
        }
        anchorCfiRef.current = startAt;
        debugLog(`display:${startAt}`);
        if (startAt) {
          beginRestore();
        }
        displayRequested = true;
        try {
          await rendition.display(startAt ?? undefined);
          if (!cancelled && startAt && startAt !== originalLocation) writeStoredValue(locationStorageKey, startAt);
        } catch (error) {
          // A remembered place that no longer resolves (the file was
          // replaced) must not keep the book from opening at all.
          if (!startAt || cancelled) {
            throw error;
          }
          console.warn("EPUB remembered place could not be opened", error);
          anchorCfiRef.current = originalLocation;
          setCatchUpNotice("");
          beginRestore();
          try {
            await rendition.display(originalLocation ?? undefined);
          } catch {
            anchorCfiRef.current = null;
            restoringUntilRef.current = 0;
            await rendition.display();
          }
        }
        // Keep the saved page as the reading anchor; once the sentence map
        // loads, Follow moves from it to the narrated sentence.
        // The chapter's pictures and web fonts arrive after the first
        // layout and push the text along, so the page epub.js first shows
        // for a remembered place is usually an earlier one. Check back while
        // the layout settles and turn to the place again if it has moved off
        // the page — unless the listener has started reading somewhere else.
        const restoreNavigationVersion = readerNavigationVersionRef.current;
        void (async () => {
          for (const delay of [300, 700, 1400, 2500]) {
            await new Promise((resolve) => window.setTimeout(resolve, delay));
            const anchor = anchorCfiRef.current;
            const EpubCfiClass = epubCfiClassRef.current;
            const page = locationRef.current;
            if (cancelled || handNavigatedRef.current || !anchor || !rendition
              || readerNavigationVersionRef.current !== restoreNavigationVersion) {
              return;
            }
            if (!EpubCfiClass || !page?.start?.cfi || !page.end?.cfi) {
              continue;
            }
            const compare = (a: string, b: string) => new EpubCfiClass().compare(a, b);
            if (anchorOnPage(anchor, { start: page.start.cfi, end: page.end.cfi }, compare)) {
              continue;
            }
            beginRestore();
            try {
              await rendition.display(anchor);
            } catch {
              return;
            }
          }
        })();
        if (!cancelled) {
          setIsReady(true);
          setSlowToOpen(false);
          if (readyTimeout !== null) {
            window.clearTimeout(readyTimeout);
            readyTimeout = null;
          }
        }
      } catch (error) {
        if (!cancelled && !abortController.signal.aborted) {
          console.error("EPUB readalong failed", error);
          setError("This EPUB could not be opened inline.");
          setErrorDetail(errorMessage(error, String(error)));
        }
      }
    };

    resizeObserver = new ResizeObserver(() => {
      const bounds = viewerRef.current?.getBoundingClientRect();
      // epub.js only gains a view manager once it has attached; a resize
      // before then throws inside the observer callback.
      const manager = rendition?.manager;
      if (bounds && bounds.width > 0 && bounds.height > 0 && rendition && manager) {
        // epub.js re-lays the chapter out and turns to the given place; left
        // to itself it would turn to the old page's first words instead,
        // which lands a little earlier with every pass.
        debugLog(`resize:${Math.floor(bounds.width)}x${Math.floor(bounds.height)}:anchor=${anchorCfiRef.current}`);
        if (anchorCfiRef.current) {
          beginRestore();
        }
        rendition.resize(
          Math.floor(bounds.width),
          Math.floor(bounds.height),
          anchorCfiRef.current ?? undefined
        );
        // epub.js can measure the new stage during its own layout pass before
        // this observer runs. resize() then skips rebuilding the old-height
        // page. Recreate that stale reflowable view at the same reading place.
        const frame = viewerRef.current?.querySelector("iframe");
        if (manager.layout?.name === "reflowable" && frame
          && frame.offsetHeight !== Math.floor(bounds.height)) {
          rendition.clear();
          void rendition.display(anchorCfiRef.current ?? undefined)
            .catch(() => undefined);
        }
        setRelayoutTick((tick) => tick + 1);
      }
    });
    resizeObserver.observe(stage);
    void openBook();

    return () => {
      cancelled = true;
      cancelPageTurn(stage);
      pendingFollowTargetRef.current = null;
      debugLog("cleanup");
      abortController.abort();
      if (readyTimeout !== null) {
        window.clearTimeout(readyTimeout);
      }
      resizeObserver?.disconnect();
      // epub.js teardown throws when a rendition is destroyed before it has
      // attached (the reader closed while the book was still opening), and a
      // throw here would unmount the whole app.
      try {
        rendition?.off("relocated", handleRelocated);
        rendition?.off("rendered", handleRendered);
        rendition?.off("resized", handleResized);
        rendition?.destroy();
      } catch (error) {
        console.warn("EPUB rendition teardown failed", error);
      }
      try {
        book?.destroy();
      } catch (error) {
        console.warn("EPUB book teardown failed", error);
      }
      renditionRef.current = null;
      bookRef.current = null;
    };
  }, [beginRestore, ensureSearchIndex, iosReader, locationStorageKey, returnLocationKey, tapFragment, turnPage, url]);

  useEffect(() => {
    const book = bookRef.current;
    if (!isReady || !book) return;
    let cancelled = false;
    setCatchUpCfi(null);
    void resolveListeningCfi(book, toc, listeningChapter).then((target) => {
      if (!cancelled) setCatchUpCfi(target);
    }).catch(() => { /* A chapter that cannot be resolved is not offered. */ });
    return () => { cancelled = true; };
  }, [isReady, toc, listeningChapter]);

  const moveReaderTo = async (target: string, returning: boolean) => {
    const rendition = renditionRef.current;
    const previous = anchorCfiRef.current;
    if (!rendition || !previous || catchUpBusy) return;
    const navigationVersion = ++readerNavigationVersionRef.current;
    setCatchUpBusy(true);
    if (!returning) {
      writeStoredValue(returnLocationKey, previous);
      setReturnLocation(previous);
    }
    setFollow(false);
    handNavigatedRef.current = true;
    anchorCfiRef.current = target;
    beginRestore();
    try {
      await rendition.display(target);
      if (renditionRef.current !== rendition || readerNavigationVersionRef.current !== navigationVersion) return;
      writeStoredValue(locationStorageKey, target);
      setCatchUpNotice(returning ? "" : `Moved to ${listeningChapter}.`);
      setOfferOpeningPreference(!returning && !openAtListening);
    } catch {
      if (renditionRef.current !== rendition || readerNavigationVersionRef.current !== navigationVersion) return;
      anchorCfiRef.current = previous;
      beginRestore();
      await rendition.display(previous).catch(() => undefined);
      setCatchUpNotice("That place could not be opened. Your reading place is saved.");
    } finally {
      setCatchUpBusy(false);
    }
  };

  useEffect(() => {
    writeReaderThemeChoice(readerThemeChoice);
  }, [readerThemeChoice]);

  useEffect(() => {
    const rendition = renditionRef.current;
    const key = `${readerTheme}:${colorVision}`;
    if (isReady && rendition && appliedReaderColorsRef.current !== key) {
      applyReaderThemeColors(rendition.themes, readerTheme, colorVision);
      appliedReaderColorsRef.current = key;
    }
  }, [isReady, readerTheme, colorVision]);

  useEffect(() => {
    // The first render after a screen/orientation change still carries the
    // previous layout's size. Wait for its remembered value instead of
    // briefly saving or applying the old value under the new key.
    if (fontScaleBucketChanged) return;
    writeStoredValue(`operalibre.readerFontScale.${fontScaleBucket}`, String(fontScale));
    const rendition = renditionRef.current;
    if (!isReady || !rendition || appliedFontScaleRef.current === fontScale) {
      return;
    }
    appliedFontScaleRef.current = fontScale;
    rendition.themes.fontSize(`${fontScale}%`);
    if (anchorCfiRef.current) {
      beginRestore();
    }
    // The chapter reflows at the new size while the stage stays scrolled to
    // the old page, which now holds different words. Lay the chapter out
    // afresh and turn to the place being read.
    rendition.clear();
    void rendition.display(anchorCfiRef.current ?? locationRef.current?.start?.cfi ?? undefined);
    setRelayoutTick((tick) => tick + 1);
  }, [beginRestore, fontScale, fontScaleBucket, fontScaleBucketChanged, isReady]);

  useEffect(() => {
    if (!fullscreen) {
      return;
    }
    const previousOverflow = document.body.style.overflow;
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") {
        return;
      }
      if (sheetRef.current) {
        setSheet(null);
      } else if (!immersive) {
        setFocusMode(false);
      }
    };
    document.body.style.overflow = "hidden";
    window.addEventListener("keydown", closeOnEscape);
    return () => {
      document.body.style.overflow = previousOverflow;
      window.removeEventListener("keydown", closeOnEscape);
    };
  }, [fullscreen, immersive]);

  useEffect(() => {
    const book = bookRef.current;
    if (!isReady || !book || !syncFragments?.length) {
      setIllustrationResult(null);
      return;
    }
    const controller = new AbortController();
    const fragments = syncFragments;
    void watchIllustrationGaps(book, fragments, audioChapters, controller.signal, (gaps) => {
      setIllustrationResult({ url, fragments, audioChapters, toc, gaps });
    }).catch(() => {
      if (!controller.signal.aborted) setIllustrationResult({ url, fragments, audioChapters, toc, gaps: [] });
    });
    return () => controller.abort();
  }, [audioChapters, isReady, syncFragments, toc, url]);

  const illustrationGapsReady = illustrationResult?.url === url
    && illustrationResult.fragments === syncFragments
    && illustrationResult.audioChapters === audioChapters
    && illustrationResult.toc === toc;
  const illustrationGaps = illustrationGapsReady ? illustrationResult.gaps : EMPTY_ILLUSTRATION_GAPS;
  const recoveringSync = inSyncRecoveryGap(syncRecoveryGaps, positionSeconds);

  const illustrationGap = useMemo(
    () => recoveringSync ? null : illustrationGapAt(illustrationGaps, positionSeconds),
    [illustrationGaps, positionSeconds, recoveringSync]
  );

  const fragmentIndex = useMemo(
    () =>
      syncFragments && syncFragments.length > 0 && illustrationGapsReady && !illustrationGap
        ? findActiveFragmentIndex(syncFragments, positionSeconds, followLeadSeconds, syncRecoveryGaps)
        : -1,
    [followLeadSeconds, syncFragments, syncRecoveryGaps, illustrationGap, illustrationGapsReady, positionSeconds]
  );

  const chaptersForWords = loadSyncWords && syncFragments
    ? JSON.stringify(chaptersNeedingWords(syncFragments, positionSeconds)) : null;
  useEffect(() => {
    if (!chaptersForWords || !loadSyncWords || !syncFragments) return;
    const controller = new AbortController();
    void loadChapterWords(syncFragments, JSON.parse(chaptersForWords) as string[], loadSyncWords, controller.signal);
    return () => controller.abort();
  }, [chaptersForWords, loadSyncWords, syncFragments]);

  const removeAnnotation = useCallback((cfi: string | null) => {
    const rendition = renditionRef.current;
    if (!rendition || !cfi) {
      return;
    }
    try {
      rendition.annotations.remove(cfi, "highlight");
    } catch {
      // stale annotation already gone
    }
  }, []);

  // Sentence-level readalong: highlight the fragment being narrated and keep
  // it on screen, following page turns and chapter boundaries.
  useEffect(() => {
    const rendition = renditionRef.current;
    const sentenceStyle = sentenceHighlightStyle(readerTheme, colorVision, strongerCues);
    const sentenceStyleKey = `${readerTheme}:${colorVision}:${strongerCues}`;
    // followRef, not the follow state: a page turned by hand stops following
    // at once (see navigateByHand), but this effect can still re-run once
    // more — retriggered by the turn's own relocation — before React
    // re-renders with the new follow value. Reading the stale state here
    // would re-highlight and re-page to wherever the narration currently is,
    // which is exactly the jump a hand-turned page must not make.
    if (!followRef.current || !syncFragments || fragmentIndex < 0) {
      // Image navigation needs the same relocation acknowledgement as prose.
      // Keep its pending target so a restore finishing late can be retried.
      if (!followRef.current || !illustrationGap) pendingFollowTargetRef.current = null;
      removeAnnotation(highlightCfiRef.current);
      highlightCfiRef.current = null;
      highlightedFragmentRef.current = -1;
      narratedRangeRef.current = null;
      const pictureTarget = illustrationGap?.cfi ?? illustrationGap?.href;
      const EpubCfiClass = epubCfiClassRef.current;
      const cfiOnPage = !!(illustrationGap?.cfi && rendition && viewerRef.current
        && (imageCfiOnPage(
          ([] as Contents[]).concat(rendition.getContents()),
          illustrationGap.cfi, viewerRef.current.getBoundingClientRect()
        ) || (EpubCfiClass && location?.start?.cfi && location.end?.cfi && anchorOnPage(
          illustrationGap.cfi,
          { start: location.start.cfi, end: location.end.cfi },
          (a, b) => new EpubCfiClass().compare(a, b)
        ))));
      if (followRef.current && illustrationGap && pictureTarget && isReady && rendition && location
        && autoNavHrefRef.current !== pictureTarget
        && shouldTurnToIllustration(
          illustrationGap,
          location.start?.href ?? "",
          location.start?.displayed?.page,
          cfiOnPage
        )) {
        autoNavHrefRef.current = pictureTarget;
        followTakesPage(illustrationGap.cfi ? { cfi: illustrationGap.cfi } : { href: illustrationGap.href });
        displayFollowed(rendition, pictureTarget);
      }
      return;
    }
    if (!isReady || !rendition || !location) {
      return;
    }
    if (highlightedFragmentRef.current !== fragmentIndex) {
      removeAnnotation(highlightCfiRef.current);
      highlightCfiRef.current = null;
      highlightStyleRef.current = "";
      narratedRangeRef.current = null;
      lastKeepRef.current = null;
    }
    const fragment = syncFragments[fragmentIndex];
    const currentHref = location.start?.href ?? "";
    if (!hrefsMatch(currentHref, fragment.href)) {
      if (autoNavHrefRef.current !== fragment.href && followRef.current) {
        autoNavHrefRef.current = fragment.href;
        highlightedFragmentRef.current = -1;
        followTakesPage({ href: fragment.href });
        displayFollowed(rendition, fragment.href);
      }
      return;
    }
    autoNavHrefRef.current = null;
    // Keep the spoken position visible even when a sentence spans pages.
    // The annotation remains sentence-wide; word timing only guides navigation.
    const spokenCfi = () => {
      const target = narratedRangeRef.current;
      if (!target) return highlightCfiRef.current;
      const rawOffset = narrationTextOffset(narratedFragmentRef.current ?? fragment, positionSeconds, followLeadSeconds);
      const offset = normalizeSyncNeedle(fragment.text.slice(0, rawOffset) + "x").length - 1;
      const point = target.index.map[target.start + Math.min(offset, target.length - 1)];
      if (!point) return highlightCfiRef.current;
      try {
        const range = target.index.doc.createRange();
        range.setStart(point.node, point.offset);
        range.collapse(true);
        return target.contents.cfiFromRange(range);
      } catch {
        return highlightCfiRef.current;
      }
    };
    const keepOnPage = (cfi: string) => {
      const EpubCfiClass = epubCfiClassRef.current;
      if (!EpubCfiClass || !location.start?.cfi || !location.end?.cfi) {
        return;
      }
      try {
        const comparator = new EpubCfiClass();
        if (
          comparator.compare(cfi, location.end.cfi) >= 0 ||
          comparator.compare(cfi, location.start.cfi) < 0
        ) {
          const from = location.start.cfi;
          const last = lastKeepRef.current;
          if (!followRef.current || repeatedNarratedPageTurn(last, cfi, from, relayoutTick)) {
            return;
          }
          lastKeepRef.current = { cfi, from, layout: relayoutTick };
          followTakesPage({ cfi });
          void rendition.display(cfi);
        }
      } catch {
        // invalid comparison; leave the page as-is
      }
    };
    if (highlightedFragmentRef.current === fragmentIndex) {
      const relaid = handledRelayoutRef.current !== relayoutTick;
      if ((highlightStyleRef.current !== sentenceStyleKey || relaid) && highlightCfiRef.current) {
        // Redraw against the current layout.
        removeAnnotation(highlightCfiRef.current);
        rendition.annotations.highlight(
          highlightCfiRef.current,
          {},
          () => tapFragment(fragment),
          "readalong-highlight",
          sentenceStyle
        );
        highlightStyleRef.current = sentenceStyleKey;
        handledRelayoutRef.current = relayoutTick;
      }
      if (highlightCfiRef.current) {
        keepOnPage(spokenCfi() ?? highlightCfiRef.current);
      }
      return;
    }
    handledRelayoutRef.current = relayoutTick;

    const contentsList = ([] as Contents[]).concat(
      rendition.getContents() ?? []
    );
    const contents = contentsList.find((candidate) => candidate?.document?.body);
    const doc = contents?.document;
    if (!contents || !doc) {
      return;
    }
    const index = ensureSearchIndex(doc);

    // Mark the fragment handled up front so a missing sentence doesn't retry
    // on every relocation.
    highlightedFragmentRef.current = fragmentIndex;
    narratedRangeRef.current = null;
    // Words arriving halfway through a sentence wait for the next one, so the
    // page never turns back.
    narratedFragmentRef.current = sentenceWithWords(fragment);

    const needle = normalizeSyncNeedle(fragment.text);
    const found = findRangeInSearchIndex(index, needle, searchCursorRef.current);
    if (!found) {
      return;
    }
    searchCursorRef.current = found.endOffset;

    let cfi: string;
    try {
      cfi = contents.cfiFromRange(found.range);
    } catch {
      return;
    }
    rendition.annotations.highlight(
      cfi,
      {},
      () => tapFragment(fragment),
      "readalong-highlight",
      sentenceStyle
    );
    narratedRangeRef.current = { index, start: found.endOffset - needle.length, length: needle.length, contents };
    highlightCfiRef.current = cfi;
    highlightStyleRef.current = sentenceStyleKey;
    keepOnPage(spokenCfi() ?? cfi);
  }, [displayFollowed, ensureSearchIndex, follow, followLeadSeconds, followRequest, followTakesPage, syncFragments, fragmentIndex, illustrationGap, isReady, location, positionSeconds, readerTheme, colorVision, strongerCues, relayoutTick, removeAnnotation, tapFragment]);

  const percent = location?.start?.percentage;
  const locationLabel = Number.isFinite(percent ?? NaN)
    ? `${Math.round((percent ?? 0) * 100)}%`
    : isReady
      ? "Ready"
      : "Loading";
  const currentTocItem = useMemo(() => {
    const href = location?.start?.href;
    if (!href) {
      return null;
    }
    let match: FlattenedTocItem | null = null;
    for (const item of toc) {
      if (hrefsMatch(href, item.href)) {
        match = item;
      }
    }
    return match;
  }, [location, toc]);
  const selectedTocHref = currentTocItem?.href ?? activeHref;
  // Without a sentence map there is nothing to follow, so there is no toggle.
  const hasSync = !!syncFragments && syncFragments.length > 0;
  const followLabel = "Following by sentence";
  const awayFromNarration = hasSync && !follow && fragmentIndex >= 0;

  const displayed = location?.start?.displayed;
  const pageInfo = displayed && displayed.total > 0
    ? `Page ${displayed.page} of ${displayed.total}`
    : null;
  const bookPercentLabel = iosReader && Number.isFinite(percent ?? NaN)
    ? `Book ${percent !== undefined && percent > 0 && percent < 0.01 ? "<1%" : locationLabel}`
    : locationLabel;
  const readerPageLabel = iosReader
    ? [
        hasSync && Number.isFinite(percent ?? NaN) ? bookPercentLabel : null,
        displayed && displayed.total > 1 ? `Section page ${displayed.page} of ${displayed.total}` : null
      ].filter(Boolean).join(" · ")
    : pageInfo ?? locationLabel;
  const chapterLabel = chapterTitle ?? currentTocItem?.label?.trim() ?? null;
  const hint = awayFromNarration
    ? "Reading freely. The narration marker is off while you turn pages yourself."
    : "Tap any sentence to play from there. Turning a page pauses following.";
  const goToHref = (href: string) => {
    setActiveHref(href);
    if (href) {
      navigateByHand(() => {
        // A resize while the jump is queued must not restore the old chapter
        // or keep its CFI as the saved place after the new chapter arrives.
        anchorCfiRef.current = null;
        return renditionRef.current?.display(href);
      });
    }
  };
  const handleReaderKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) {
      return;
    }
    if (event.key === "ArrowRight" || event.key === "PageDown") {
      event.preventDefault();
      turnPage("next");
    } else if (event.key === "ArrowLeft" || event.key === "PageUp") {
      event.preventDefault();
      turnPage("prev");
    }
  };

  const followActionLabel = follow ? "Stop following narration" : "Follow narration";
  const toggleFollow = () => (follow ? setFollow(false) : resumeFollowing());
  const followButton = hasSync ? (
    <button
      type="button"
      className={`epub-tool-button ${follow ? "selected" : ""}`}
      onClick={toggleFollow}
      aria-pressed={follow}
      aria-label={followActionLabel}
      title={followActionLabel}
    >
      <LocateFixed size={15} />
      <span>Follow</span>
    </button>
  ) : null;
  // The page itself. It must keep its place in the tree between the inline
  // and full-screen layouts: epub.js is attached to this very element.
  const stage = (
    <div className="epub-stage" ref={viewerRef}>
      <span className="epub-page-curl" aria-hidden="true" />
      {fullscreen ? null : (
        <span className="epub-progress" style={{ width: `${Math.max(0, Math.min(100, (percent ?? 0) * 100))}%` }} />
      )}
      {!isReady && !error ? (
        <span className="epub-loading">
          {slowToOpen ? "Still opening the ebook… a large book takes a moment on a slow connection." : "Loading EPUB…"}
        </span>
      ) : null}
      {error ? (
        <span className="epub-error">
          {error}
          {errorDetail ? <small>{errorDetail}</small> : null}
        </span>
      ) : null}
    </div>
  );

  const showCatchUp = isReady && canCatchUp(anchorCfiRef.current, catchUpCfi, (a, b) => {
    const Cfi = epubCfiClassRef.current;
    return Cfi ? new Cfi().compare(a, b) : 0;
  });
  const catchUpControls = (
    <EpubCatchUpControls
      showCatchUp={showCatchUp}
      catchUpBusy={catchUpBusy}
      listeningChapter={listeningChapter}
      onCatchUp={() => void moveReaderTo(catchUpCfi!, false)}
      returnLocation={returnLocation}
      isReady={isReady}
      onReturn={() => void moveReaderTo(returnLocation!, true)}
      catchUpNotice={catchUpNotice}
      offerOpeningPreference={offerOpeningPreference}
      onAcceptOpeningPreference={() => changeOpeningPreference(true)}
      onDismissOpeningPreference={() => setOfferOpeningPreference(false)}
    />
  );

  // The room's appearance popover closes on Escape; full screen has its own
  // handler, which also leaves focus mode.
  useEffect(() => {
    if (fullscreen || !sheet) return;
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setSheet(null);
    };
    window.addEventListener("keydown", closeOnEscape);
    return () => window.removeEventListener("keydown", closeOnEscape);
  }, [fullscreen, sheet]);
  // The contents rail keeps the chapter being read in view, moving only its
  // own scrollbar.
  useEffect(() => {
    const rail = railRef.current;
    const current = rail?.querySelector<HTMLElement>(".epub-toc button.current");
    if (!rail || !current) return;
    const top = current.offsetTop - rail.scrollTop;
    if (top < 0 || top + current.offsetHeight > rail.clientHeight) {
      rail.scrollTop = Math.max(0, current.offsetTop - rail.clientHeight / 2 + current.offsetHeight / 2);
    }
  }, [fullscreen, selectedTocHref]);
  const closeFullscreen = () => (immersive || !roomFits ? onClose?.() : setFocusMode(false));
  const followState = follow
    ? fragmentIndex >= 0
      ? "Following narration"
      : illustrationGap
        ? illustrationGap.divider ? "Illustrated page" : illustrationGap.heading ? "Chapter heading" : "Narrated illustration"
        : recoveringSync ? "Waiting for a reliable match" : "Waiting for narration"
    : "Reading freely";

  const reader = (
    <div
      className={`epub-reader theme-${readerTheme} ${fullscreen ? "fullscreen" : "room"} ${!fullscreen && roomAside ? "has-aside" : ""} ${immersive ? "immersive" : ""} ${fullscreen && chromeHidden ? "chrome-hidden" : ""} ${bookSpread ? "book-spread" : ""}`}
      tabIndex={0}
      onKeyDown={handleReaderKeyDown}
    >
      <EpubReaderHeader
        iosReader={iosReader}
        chromeHidden={chromeHidden}
        fullscreen={fullscreen}
        roomAside={roomAside}
        title={title}
        chapterLabel={chapterLabel}
        companionSwitcher={companionSwitcher}
        hasSync={hasSync}
        follow={follow}
        followActionLabel={followActionLabel}
        sheet={sheet}
        onToggleFollow={toggleFollow}
        onSetSheet={setSheet}
        onEnterFocusMode={() => {
          setSheet(null);
          setFocusMode(true);
        }}
        onCloseFullscreen={closeFullscreen}
        onClose={onClose}
      />
      <div className="epub-stage-wrap">
        {stage}
        {fullscreen ? (
          <div
            className="epub-tapzones"
            ref={tapzonesRef}
            onPointerDown={handleOverlayPointerDown}
            onPointerMove={handleOverlayPointerMove}
            onPointerUp={handleOverlayPointerUp}
            onPointerCancel={handleOverlayPointerCancel}
            aria-hidden="true"
          >
            <span className="epub-tapzone epub-tapzone-prev" />
            <span className="epub-tapzone epub-tapzone-next" />
          </div>
        ) : null}
      </div>
      <EpubReaderFooter
        chromeInert={iosReader && (chromeHidden || sheet !== null)}
        bookPercentLabel={bookPercentLabel}
        readerPageLabel={readerPageLabel}
        fullscreen={fullscreen}
        roomAside={roomAside}
        percent={percent}
        hasSync={hasSync}
        follow={follow}
        fragmentIndex={fragmentIndex}
        followLabel={followLabel}
        followState={followState}
        recoveringSync={recoveringSync}
        locationLabel={locationLabel}
        pageInfo={pageInfo}
        chapterLabel={chapterLabel}
        positionLabel={positionLabel}
        playback={playback}
        onListen={onListen}
        onTurnPage={turnPage}
      />
      {sheet ? (
        <EpubReaderSheet
          iosReader={iosReader}
          sheet={sheet}
          sheetRootRef={sheetRootRef}
          fullscreen={fullscreen}
          roomAside={roomAside}
          toc={toc}
          selectedTocHref={selectedTocHref}
          onSelectHref={goToHref}
          companionSwitcher={companionSwitcher}
          readerTheme={readerTheme}
          readerThemeChoice={readerThemeChoice}
          onSelectThemeChoice={setReaderThemeChoice}
          fontScale={fontScale}
          onChangeFontScale={setFontScale}
          flatSide={flatSide}
          flatSpread={flatSpread}
          onSetFlatSpread={setFlatSpread}
          catchUpControls={catchUpControls}
          openAtListening={openAtListening}
          onChangeOpeningPreference={changeOpeningPreference}
          hasSync={hasSync}
          followButton={followButton}
          hint={hint}
          syncTools={syncTools}
          onClose={() => setSheet(null)}
        />
      ) : null}
      {fullscreen ? null : (
        <EpubReaderRail
          railRef={railRef}
          title={title}
          toc={toc}
          selectedTocHref={selectedTocHref}
          isReady={isReady}
          onSelectHref={goToHref}
          onClose={onClose}
        />
      )}
      {!fullscreen && roomAside ? (
        <EpubReaderAside
          hasSync={hasSync}
          follow={follow}
          followState={followState}
          followButton={followButton}
          playback={playback}
          onListen={onListen}
          chapterLabel={chapterLabel}
          pageInfo={pageInfo}
          percent={percent}
          locationLabel={locationLabel}
          catchUpControls={catchUpControls}
          syncTools={syncTools}
          fileUrl={fileUrl}
        />
      ) : null}
    </div>
  );
  return immersive ? createPortal(reader, document.body) : reader;
}
