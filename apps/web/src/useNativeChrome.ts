import { nativeShellColor, type NativeTab, nativeTabItems, nativeTabSelection, spreadTab } from "./nativeTabs";
import { type Dispatch, type RefObject, type SetStateAction, useEffect, useState } from "react";
import { useNativeTabs } from "./useNativeTabs";
import { useImmersiveOverlayOpen } from "./immersiveOverlay";
import type { ServerCapabilities } from "./serverCapabilities";
import type { AuthUser, Book, LibationAccount, Track } from "./types";
import type { ShelfLayout } from "./shelfSort";
import type { AppearanceMode } from "./appearance";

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
  const { ready: nativeTabsReady, shown: nativeTabsShown, settled: nativeTabsSettled } = useNativeTabs({
    tabs: iosTabs,
    selected: nativeTabSelection(spreadTab(nativeTab, shelfSpread, shelfLayout), iosTabs),
    // Showing the bar moves the page's safe area. Lay it out at the same
    // restoration boundary that readies the page, while the launch cover is
    // still up, so the page is in place before anyone sees it.
    visible: startupViewReady && !deskView && !immersive && (!readalongOpen || readerClosing),
    appearance: appearanceMode,
    // Behind the desk view's black, so turning into or out of it never shows
    // another tone at the edges mid-rotation.
    chrome: deskView ? "#000000" : chrome,
    bar: barTint,
    accent,
    // The desk view covers the screen as it hides the bar. A held frame would
    // be whatever the page last drew, which after the hinge opens can be the
    // inner screen's layout.
    uncovered: deskView
    // UIKit sits above the web launch cover; draw the bar only once it lifts.
  }, openNativeTab, !launchCoverLifted);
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
    showLedgerTab
  };
}
