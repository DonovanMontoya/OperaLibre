import { Capacitor, registerPlugin, type PluginListenerHandle } from "@capacitor/core";
import { useEffect, useRef, useState } from "react";
import { computedHexColor, opaqueRgbHex, type NativeTab, type NativeTabsState } from "./nativeTabs";

interface NativeTabsPlugin {
  configure(state: NativeTabsState): Promise<void>;
  ground(options: { chrome: string }): Promise<void>;
  launchCoverShown(options: { ground?: string; ink?: string; rule?: string }): Promise<void>;
  hide(): Promise<void>;
  reveal(): Promise<void>;
  addListener(event: "select", listener: (event: { id: NativeTab }) => void): Promise<PluginListenerHandle>;
}
const NativeTabs = registerPlugin<NativeTabsPlugin>("NativeTabs");
// Serialize updates and unmount cleanup across account changes and StrictMode.
let updates: Promise<unknown> = Promise.resolve();

const nextFrame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

// The page arriving under the native cover can keep it up a little longer
// while it draws, so it comes up once, finished: the ebook's first page
// rather than its loading line. Never longer than this.
const REVEAL_HOLD_MS = 500;
const BAR_HIDE_SETTLE_MS = 50;
let revealHold: Promise<unknown> | null = null;

export function holdNativeReveal(ready: Promise<unknown>): void {
  revealHold = Promise.race([ready, new Promise((resolve) => window.setTimeout(resolve, REVEAL_HOLD_MS))]);
}

function heldReveal(): Promise<void> {
  const hold = revealHold;
  revealHold = null;
  return hold ? hold.then(nextFrame).then(nextFrame) : Promise.resolve();
}

// UIKit resizes the web view after it lays out the bar. Wait for that resize
// (or a short fallback), then a frame for the viewport height to sync.
function afterViewportSettles(): Promise<void> {
  return new Promise<void>((resolve) => {
    const settle = () => {
      window.removeEventListener("resize", settle);
      window.clearTimeout(fallback);
      resolve();
    };
    const fallback = window.setTimeout(settle, 300);
    window.addEventListener("resize", settle);
  }).then(nextFrame);
}

type MenuDim = NativeTabsState["dim"];

/**
 * A shelf menu (the account menu and its kin) is a card beside the bar, not a
 * sheet over it, so the bar can stay where it is and dim with the scrim. The
 * card's layout box (not its animated one) lets UIKit check that it really
 * leaves the bar uncovered. Closing keeps the dim until the scrim has cleared,
 * timed from when the close began.
 */
function menuDimFor(open: HTMLElement[], all: HTMLElement[], previous: MenuDim): MenuDim {
  const layer = open.length === 1 && open[0].matches(".shelf-menu-layer") ? open[0] : null;
  const card = layer?.querySelector<HTMLElement>(".shelf-menu-card");
  if (layer && card) {
    const scrim = layer.querySelector(".user-menu-scrim");
    const style = scrim ? getComputedStyle(scrim) : null;
    const alpha = style ? Number(/rgba?\([^)]*,\s*([\d.]+)\)/.exec(style.backgroundColor)?.[1] ?? 0) : 0;
    // On the Duo's cover screen the scrim also blurs the page, which then
    // reads much darker than its tint alone; a rail dimmed by the tint only
    // stayed crisp and bright beside it, as if still live.
    const filter = style?.getPropertyValue("backdrop-filter") ?? "none";
    const blurred = document.documentElement.dataset.foldPosture === "closed" && filter !== "none" && filter !== "";
    const next = {
      card: { x: card.offsetLeft, y: card.offsetTop, width: card.offsetWidth, height: card.offsetHeight },
      strength: Math.min(0.9, blurred ? alpha + 0.2 : alpha),
      at: previous && !previous.closing ? previous.at : Date.now()
    };
    return previous && JSON.stringify(previous) === JSON.stringify(next) ? previous : next;
  }
  if (open.length > 0 || !previous) return undefined;
  const closing = all.some((element) => element.matches(".shelf-menu-layer"));
  if (!closing) return undefined;
  return previous.closing ? previous : { ...previous, closing: true, at: Date.now() };
}

/**
 * `shown` follows the bar once UIKit has applied it and the web view has its
 * new size, so a full-screen layer can mount or leave at its final size.
 * `concealed` lays the bar out without drawing it, and `settled` reports that
 * the page has the size the requested bar leaves it, so the launch cover can
 * lift over a page that is already in place.
 */
export function useNativeTabs(
  state: NativeTabsState,
  onSelect: (tab: NativeTab) => void,
  concealed = false
): { ready: boolean; shown: boolean; settled: boolean } {
  const available = Capacitor.getPlatform() === "ios" && Capacitor.isPluginAvailable("NativeTabs");
  const [ready, setReady] = useState(false);
  const [shown, setShown] = useState(false);
  const shownRef = useRef(false);
  const [listening, setListening] = useState(false);
  const [failed, setFailed] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const [menuDim, setMenuDim] = useState<NativeTabsState["dim"]>(undefined);
  const callback = useRef(onSelect);
  callback.current = onSelect;
  // Sheets animate inside a stable viewport. Resizing it by removing the
  // native bar mid-animation makes the reader and sheet jump between layouts.
  const serialized = JSON.stringify({ ...state, blocked: modalOpen || concealed, dim: concealed ? undefined : menuDim });

  useEffect(() => {
    if (!available) return;
    let disposed = false;
    const listener = NativeTabs.addListener("select", ({ id }) => {
      if (!disposed) callback.current(id);
    });
    void listener.then(() => { if (!disposed) setListening(true); }).catch(() => {
      if (!disposed) {
        setListening(false);
        setFailed(true);
      }
    });
    return () => {
      disposed = true;
      void listener.then((handle) => handle.remove()).catch(() => {});
      updates = updates.catch(() => {}).then(() => NativeTabs.hide()).catch(() => {});
      document.documentElement.classList.remove("uikit-tabs");
    };
  }, [available]);

  useEffect(() => {
    if (!available) return;
    // A sheet playing its exit no longer holds the bar, so the bar returns
    // while the sheet leaves rather than after it has gone.
    const update = () => {
      const modals = [...document.querySelectorAll<HTMLElement>('.modal-scrim, [aria-modal="true"]')];
      const open = modals.filter((element) => !element.closest(".sheet-presence[data-closing]"));
      setModalOpen(open.length > 0);
      setMenuDim((previous) => menuDimFor(open, modals, previous));
    };
    update();
    const observer = new MutationObserver(update);
    observer.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-closing"] });
    return () => observer.disconnect();
  }, [available]);

  useEffect(() => {
    if (!available || !listening) return;
    let disposed = false;
    updates = updates.catch(() => {}).then(async () => {
      if (disposed) return;
      try {
        const next = JSON.parse(serialized) as NativeTabsState;
        // UIKit freezes the screen as the iPad's floating bar goes. Let what
        // the tap drew (the reader) reach the screen first, so the
        // frozen frame answers the tap instead of holding the page it left.
        // Two frames are drawn in the page before the screen shows them.
        // With no frozen frame (`uncovered`) there is nothing to wait for, and
        // the floating bar leaves the web view its size, so the page can
        // follow the bar a frame later instead of after a resize.
        const floatingHide = !next.visible && document.documentElement.classList.contains("floating-tabs");
        if (floatingHide && shownRef.current && !next.uncovered) {
          await nextFrame().then(nextFrame);
          await new Promise((resolve) => window.setTimeout(resolve, BAR_HIDE_SETTLE_MS));
        } else if (floatingHide && shownRef.current) {
          // The page reaches the screen a frame after UIKit. Wait that frame,
          // so the bar goes on the reader's first faded frame, not before it.
          await nextFrame();
        }
        if (disposed) return;
        await NativeTabs.configure(next);
        const toggled = next.visible !== shownRef.current;
        shownRef.current = next.visible;
        if (!disposed) {
          document.documentElement.classList.add("uikit-tabs");
          setReady(true);
          setFailed(false);
        }
        if (toggled) {
          // Native covers the page while the bar comes or goes. Lift the
          // cover only after the resized page has rendered and painted.
          // The iPad's floating bar never resizes the web view, so there is
          // no resize to wait for: its clearance arrived before configure
          // answered. Waiting out the fallback under the launch cover (the
          // bar laid out but not drawn) only held the cover up longer.
          const launchFloating = next.visible && !!next.blocked
            && document.documentElement.classList.contains("floating-tabs");
          void ((floatingHide && next.uncovered) || launchFloating ? nextFrame() : afterViewportSettles())
            .then(() => {
              if (!disposed) setShown(next.visible);
              return nextFrame().then(nextFrame);
            })
            .then(heldReveal)
            .then(() => NativeTabs.reveal())
            .catch(() => {});
        } else if (!disposed) {
          setShown(next.visible);
        }
      } catch {
        await NativeTabs.hide().catch(() => {});
        if (!disposed) {
          document.documentElement.classList.remove("uikit-tabs");
          setReady(false);
          setFailed(true);
        }
      }
    });
    return () => { disposed = true; };
  }, [available, listening, serialized]);
  return { ready, shown, settled: !available || failed || (ready && shown === state.visible) };
}

/**
 * Screens shown before the shell, such as connecting and signing in, hand
 * UIKit their own ground. Otherwise it keeps the last tab of the previous
 * session, which shows beside the keyboard's rounded corners and sets the
 * clock's color.
 */
export function useNativeGround(): void {
  useEffect(() => {
    if (Capacitor.getPlatform() !== "ios" || !Capacitor.isPluginAvailable("NativeTabs")) return;
    let sent: string | undefined;
    const send = () => {
      const chrome = opaqueRgbHex(getComputedStyle(document.body).backgroundColor);
      if (!chrome || chrome === sent) return;
      sent = chrome;
      void NativeTabs.ground({ chrome }).catch(() => undefined);
    };
    send();
    const observer = new MutationObserver(send);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["class", "data-dark-theme", "data-light-theme"] });
    return () => observer.disconnect();
  }, []);
}

let launchCoverAnnounced = false;

/**
 * UIKit holds the launch screen's word over the page until the page's launch
 * cover draws it in the same place, then lets go. The cover's colors are kept
 * so the next launch holds the word on the same ground.
 */
export function announceLaunchCover(cover: HTMLElement, word: HTMLElement): void {
  if (launchCoverAnnounced || Capacitor.getPlatform() !== "ios" || !Capacitor.isPluginAvailable("NativeTabs")) return;
  launchCoverAnnounced = true;
  const style = getComputedStyle(word);
  const announce = () => requestAnimationFrame(() => requestAnimationFrame(() => {
    // The sign-in check's cover is often replaced by the shell's by now, and a
    // detached element has no computed colors.
    const shown = cover.isConnected ? cover : document.querySelector<HTMLElement>(".native-launch-cover");
    const shownWord = word.isConnected ? word : shown?.querySelector<HTMLElement>(".native-launch-word");
    // The rule's gilt is the middle stop of its gradient.
    const rule = shown?.querySelector(".native-launch-rule");
    const gilt = rule ? /rgba?\([^)]*\)/g.exec(getComputedStyle(rule).backgroundImage.replace(/rgba\([^)]*,\s*0\)/g, "")) : null;
    void NativeTabs.launchCoverShown({
      ground: shown ? opaqueRgbHex(getComputedStyle(shown).backgroundColor) : undefined,
      ink: shownWord ? computedHexColor(getComputedStyle(shownWord).color) : undefined,
      rule: gilt ? opaqueRgbHex(gilt[0]) : undefined
    }).then(() => {
      // The native launch screen is gone: the cover's own motion may start.
      document.documentElement.dataset.launchHandoff = String(Math.round(performance.now()));
    }).catch(() => undefined);
  }));
  // A word drawn in the fallback face would visibly change at the swap.
  void document.fonts.load(`${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`)
    .catch(() => undefined)
    .then(announce);
}
