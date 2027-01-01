import { lazy, Suspense, useEffect, useRef, useState, type ReactNode } from "react";
import { deviceStagedGifts } from "./deviceStagedGifts";
import type { GiftTransport } from "./ExperimentalGiftRoute";
import { GIFT_APP_ORIGIN, parseExperimentalGiftFragment, parseGiftAssociatedOrigins, watchNativeGiftLinks, type NativeGiftApp, type NativeGiftLaunch } from "./giftAppLinks";
import { OpenGiftContext, type GiftReceivingPreference } from "./giftReceiving";
import { GiftLinkForm } from "./GiftLinkForm";
import { NativeLaunchCover } from "./LaunchCover";
import { useImmersiveOverlay } from "./immersiveOverlay";
import "./giftScreen.css";

const GiftRoute = lazy(() => import("./ExperimentalGiftRoute").then(
  module => ({ default: module.ExperimentalGiftRoute }),
  () => ({ default: ({ onClose }: { onClose: () => void }) => (
    <main className="gift-screen"><section className="gift-plain">
      <p>This gift could not be opened.</p>
      <button type="button" className="gift-secondary" onClick={onClose}>Close</button>
    </section></main>
  ) })
));

// A Capacitor plugin answers every property, `then` included, so resolving a
// promise with the plugin itself asks native code for a "then" method and
// never settles. Hand back plain functions instead.
const loadNativeApp = async (): Promise<NativeGiftApp> => {
  const { App } = await import("@capacitor/app");
  return { addListener: (event, listener) => App.addListener(event, listener), getLaunchUrl: () => App.getLaunchUrl() };
};
const LAUNCH_WAIT_MS = 2000;
const buildOrigins = [GIFT_APP_ORIGIN, ...parseGiftAssociatedOrigins(import.meta.env.VITE_GIFT_ASSOCIATED_ORIGINS)];

/** A launch boundary, not a login or server-selection hook. With `receiving`,
 * a gift link contacts nothing until this device's owner has turned gifts on. */
export function GiftAppBoundary({ enabled, native, transport, children, loadApp = loadNativeApp, receiving, associatedOrigins = buildOrigins }: {
  enabled: boolean;
  native: boolean;
  transport?: GiftTransport;
  children: ReactNode;
  loadApp?: () => Promise<NativeGiftApp>;
  receiving?: GiftReceivingPreference;
  associatedOrigins?: readonly string[];
}) {
  const [gift, setGift] = useState<NativeGiftLaunch | null>(() => {
    if (!enabled || native || window.location.pathname !== "/gift" || window.location.search) return null;
    const link = parseExperimentalGiftFragment(window.location.hash);
    return link ? { originalUrl: window.location.href, link } : null;
  });
  const [launchPending, setLaunchPending] = useState(enabled && native);
  const [entering, setEntering] = useState(false);
  useImmersiveOverlay(enabled && native && (entering || gift !== null));
  // Covers a device whose storage cannot remember the choice.
  const [consented, setConsented] = useState(false);
  const appMounted = useRef(false);
  useEffect(() => {
    if (!enabled || !native) return;
    let active = true;
    let stop: (() => void) | undefined;
    void deviceStagedGifts.sweep();
    // The app must open even if the native bridge never answers.
    const ready = () => {
      window.clearTimeout(giveUp);
      if (active) setLaunchPending(false);
    };
    const giveUp = window.setTimeout(ready, LAUNCH_WAIT_MS);
    void loadApp().then(app => {
      if (active) stop = watchNativeGiftLinks(app, launch => {
        setEntering(false);
        setConsented(false);
        setGift(launch);
      }, ready, associatedOrigins, () => setEntering(true));
    }).catch(ready);
    return () => { active = false; window.clearTimeout(giveUp); stop?.(); };
  }, [enabled, native, loadApp, associatedOrigins]);

  let screen: ReactNode = null;
  if (enabled && gift) {
    const close = () => {
      if (!native) window.history.replaceState(null, "", window.location.pathname + window.location.search);
      setEntering(false);
      setConsented(false);
      setGift(null);
    };
    // Read for each link: the Settings switch may have changed since launch.
    screen = !receiving || receiving.enabled() || consented
      ? <Suspense fallback={<NativeLaunchCover ready={false} />}>
          <GiftRoute key={gift.originalUrl} link={gift.link} transport={transport} onClose={close} />
        </Suspense>
      : <main className="gift-screen" aria-labelledby="gift-heading"><section className="gift-plain">
        <h1 id="gift-heading">Someone sent you a book</h1>
        <p>Book gifts are experimental and turned off on this device. Opening this one contacts the sender's gift service at {new URL(gift.link.broker).hostname}. Nothing downloads until you accept the book.</p>
        <p>Only open gifts from people you trust.</p>
        <div className="gift-actions">
          <button type="button" className="gift-primary" onClick={() => { receiving.set(true); setConsented(true); }}>Turn on gifts and open</button>
          <button type="button" className="gift-secondary" onClick={close}>Not now</button>
        </div>
        <p className="gift-fineprint">You can turn this off again in Settings.</p>
      </section></main>;
  } else if (enabled && native && entering) {
    screen = <GiftLinkForm onClose={() => setEntering(false)} onOpen={launch => {
      setEntering(false);
      setGift(launch);
    }} />;
  } else if (enabled && native && launchPending) {
    // The same cover the app shows while it signs in, so the launch screen
    // hands over to one surface whichever check is still pending.
    return <NativeLaunchCover ready={false} />;
  }
  // A gift that opens the app is shown before anything else loads. One that
  // arrives later covers the running app, so playback and its state carry on.
  if (screen && !appMounted.current) return screen;
  appMounted.current = true;
  // The layer also covers anything the app rendered outside this tree, such as an open reader.
  return <>
    {screen ? <div className="gift-layer">{screen}</div> : null}
    <OpenGiftContext.Provider value={enabled && native ? () => setEntering(true) : null}>
      <div style={{ display: screen ? "none" : "contents" }}>{children}</div>
    </OpenGiftContext.Provider>
  </>;
}
