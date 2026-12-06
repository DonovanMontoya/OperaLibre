import { nativeShellColor, type NativeTab, nativeTabItems, nativeTabSelection, spreadTab } from "./nativeTabs";
import { type Dispatch, type RefObject, type SetStateAction, useEffect, useState } from "react";
import { type AppearanceMode, currentThemeTurnMidpoint } from "./appearance";
import { useNativeTabs } from "./useNativeTabs";
import { useImmersiveOverlayOpen } from "./immersiveOverlay";
import { useDeviceFold } from "./deviceFold";
import type { ServerCapabilities } from "./serverCapabilities";
import { READER_RISE_MS, readerHandoff, useReaderPageShown } from "./readerHandoff";
import type { AuthUser, Book, LibationAccount, Track } from "./types";
import type { ShelfLayout } from "./shelfSort";

/* While the page turns to a new theme, UIKit keeps the old tones until the
   page is halfway over; otherwise the bar changes before the page moves. */
function useHeldThroughThemeTurn<T>(value: T): T {
  const [held, setHeld] = useState(value);
  const midpoint = currentThemeTurnMidpoint();
  if (!midpoint && held !== value) setHeld(value);
  useEffect(() => {
    if (!midpoint) return;
    let live = true;
    void midpoint.then(() => {
      if (live) setHeld(value);
    });
    return () => {
      live = false;
    };
  }, [midpoint, value]);
  return midpoint ? held : value;
}

export function useNativeChrome({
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
  immersiveReaderOpen,
  readerClosing,
  setReadalongOpen,
  setReaderClosing,
  shelfLayout,
  shelfSpread,
  shellRef
}: {
  /** The sideways dashboard takes the whole screen, tab bar included. */
  deskView: boolean;
  startupViewReady: boolean;
  launchCoverLifted: boolean;
  appearanceMode: AppearanceMode;
  brokenLibationAccounts: LibationAccount[];
  capabilities: ServerCapabilities;
  currentTrack: Track | null;
  currentUser: AuthUser;
  gamesEnabled: boolean;
  miniPlayerRef: RefObject<HTMLElement | null>;
  native: boolean;
  nativeTab: NativeTab;
  openNativeTab: (tab: NativeTab) => void;
  playbackBook: Book | null;
  readalongOpen: boolean;
  /** The full-screen ebook reader is open (not extras on the book page). */
  immersiveReaderOpen: boolean;
  readerClosing: boolean;
  setReadalongOpen: Dispatch<SetStateAction<boolean>>;
  setReaderClosing: Dispatch<SetStateAction<boolean>>;
  shelfLayout: ShelfLayout;
  shelfSpread: boolean;
  shellRef: RefObject<HTMLElement | null>;
}) {
  const showLedgerTab = native && capabilities.statistics;
  const iosTabs = nativeTabItems(gamesEnabled, showLedgerTab,
    currentUser.isAdmin ? brokenLibationAccounts.length : 0);
  const [chrome, setChrome] = useState<string | undefined>(undefined);
  const [barTint, setBarTint] = useState<string | undefined>(undefined);
  const [accent, setAccent] = useState<string | undefined>(undefined);
  // The tab class carries the screen's colors, and the appearance and theme
  // settings flip the palette on the document, so watch them all for the tones
  // UIKit should hold.
  useEffect(() => {
    if (!native) return;
    const read = () => {
      setChrome(nativeShellColor(shellRef.current, "--native-chrome"));
      setBarTint(nativeShellColor(shellRef.current, "--native-bar"));
      setAccent(nativeShellColor(shellRef.current, "--oxblood"));
    };
    read();
    const observer = new MutationObserver(read);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "data-dark-theme", "data-light-theme", "data-color-vision"] });
    return () => observer.disconnect();
  }, [native, nativeTab, shelfLayout, shellRef]);
  const immersive = useImmersiveOverlayOpen();
  const fold = useDeviceFold();
  const turnedAppearance = useHeldThroughThemeTurn(appearanceMode);
  const turnedChrome = useHeldThroughThemeTurn(chrome);
  const turnedBar = useHeldThroughThemeTurn(barTint);
  const turnedAccent = useHeldThroughThemeTurn(accent);
  // The iPad's floating bar leaves the web view its size, so the reader can
  // lay out unseen over the player while the bar stays (readerHandoff.ts).
  const handingOff = native && immersiveReaderOpen && !readerClosing
    && document.documentElement.classList.contains("floating-tabs");
  const readerPageShown = useReaderPageShown(handingOff);
  // The bar fades as the reader rises and goes once it has risen. Without
  // the motion there is nothing to fade with, so the bar goes at once.
  const [readerRisen, setReaderRisen] = useState(false);
  if (!readerPageShown && readerRisen) setReaderRisen(false);
  const handoff = readerHandoff(handingOff, readerPageShown, readerRisen
    || (readerPageShown && window.matchMedia("(prefers-reduced-motion: reduce)").matches));
  useEffect(() => {
    if (!handoff.tabsLeaving) return;
    const timer = window.setTimeout(() => setReaderRisen(true), READER_RISE_MS);
    return () => window.clearTimeout(timer);
  }, [handoff.tabsLeaving]);
  // The bar's going takes `floating-tabs` off the root a moment before
  // `nativeTabsShown` turns false. A reader opened under the floating bar
  // stays mounted for the whole open, or it would remount on "Loading EPUB…".
  const [floatingReader, setFloatingReader] = useState(false);
  const keepFloatingReader = readalongOpen && (handingOff || floatingReader);
  if (keepFloatingReader !== floatingReader) setFloatingReader(keepFloatingReader);
  const { ready: nativeTabsReady, shown: nativeTabsShown, settled: nativeTabsSettled } = useNativeTabs({
    tabs: iosTabs,
    selected: nativeTabSelection(spreadTab(nativeTab, shelfSpread, shelfLayout), iosTabs),
    // Showing the bar moves the page's safe area. Lay it out at the same
    // restoration boundary that readies the page, while the launch cover is
    // still up, so the page is in place before anyone sees it.
    visible: startupViewReady && !deskView && !immersive
      && (!readalongOpen || readerClosing || handoff.tabsVisible),
    appearance: turnedAppearance,
    // Behind the desk view's black, so turning into or out of it never shows
    // another tone at the edges mid-rotation.
    chrome: deskView ? "#000000" : turnedChrome,
    bar: turnedBar,
    accent: turnedAccent,
    // The desk view covers the screen as it hides the bar. A held frame would
    // be whatever the page last drew, which after the hinge opens can be the
    // inner screen's layout.
    uncovered: deskView || handingOff,
    // On a folded Duo's cover display the clock and Wi-Fi mark sit in the top
    // of the trailing column, forcing a full-width reader down by ~170pt. Hide
    // the status bar while reading on the cover display so only the camera
    // cutout remains and the book uses the full screen.
    statusBarHidden: startupViewReady && immersiveReaderOpen && !readerClosing
      && fold.posture === "closed"
    // UIKit sits above the web launch cover; draw the bar only once it lifts.
    // Blocked, a bar on screen fades out, which carries it out with the reader.
  }, openNativeTab, !launchCoverLifted || handoff.tabsLeaving);
  const readerHidden = handoff.readerHidden;
  useEffect(() => {
    if (!readerHidden) return;
    const root = document.documentElement;
    root.setAttribute("data-reader-waiting", "");
    return () => {
      root.removeAttribute("data-reader-waiting");
      // The reader rises (stylesheet) from the commit that asks UIKit to
      // fade the bar, so the two go in step. The bar's going zeroes its
      // clearance, which would move the player under the rising reader, so
      // the player keeps it until the reader covers it.
      root.style.setProperty("--reader-held-tabs-top", getComputedStyle(root).getPropertyValue("--native-tabs-top"));
      root.setAttribute("data-reader-arriving", "");
      window.setTimeout(() => {
        root.removeAttribute("data-reader-arriving");
        root.style.removeProperty("--reader-held-tabs-top");
      }, READER_RISE_MS);
    };
  }, [readerHidden]);
  useEffect(() => {
    if (!readerClosing || (nativeTabsReady && !nativeTabsShown)) return;
    setReaderClosing(false);
    setReadalongOpen(false);
  }, [nativeTabsReady, nativeTabsShown, readerClosing, setReadalongOpen, setReaderClosing]);
  const hasMiniPlayer = Boolean(playbackBook && currentTrack);

  useEffect(() => {
    const shell = shellRef.current;
    const player = miniPlayerRef.current;
    if (!native || !shell || !player) {
      shell?.style.removeProperty("--mini-player-height");
      return;
    }

    const updatePlayerHeight = () => {
      const height = Math.ceil(player.getBoundingClientRect().height);
      // Reading hides the mini-player. Retain the last non-zero measurement so
      // Shelf has the right clearance on the first frame after switching back.
      if (height > 0) shell.style.setProperty("--mini-player-height", `${height}px`);
    };
    updatePlayerHeight();
    const observer = new ResizeObserver(updatePlayerHeight);
    observer.observe(player);
    return () => {
      observer.disconnect();
      shell.style.removeProperty("--mini-player-height");
    };
  }, [hasMiniPlayer, miniPlayerRef, native, shellRef]);

  return {
    hasMiniPlayer,
    nativeTabsReady,
    nativeTabsSettled,
    nativeTabsShown,
    readerUnderFloatingBar: keepFloatingReader,
    showLedgerTab
  };
}
