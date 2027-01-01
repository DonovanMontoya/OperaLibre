import { useEffect } from "react";
import { createRoot } from "react-dom/client";
import { GiftAppBoundary } from "../src/GiftAppBoundary";
import { OpenGiftButton } from "../src/OpenGiftButton";
import { useImmersiveOverlayOpen } from "../src/immersiveOverlay";
import type { GiftDownloadProgress } from "../src/GiftScreen";
import type { NativeGiftApp } from "../src/giftAppLinks";
import type { GiftTransport } from "../src/ExperimentalGiftRoute";
import "../src/styles.css";

const metrics = { registrations: 0, launches: 0, previews: 0, receives: 0, fallbackMounts: 0, lastGiftId: null as string | null };
let listener: ((event: { url: string }) => void) | undefined;
let resolveLaunch!: (value: { url: string } | undefined) => void;
const launch = new Promise<{ url: string } | undefined>(resolve => { resolveLaunch = resolve; });
const app: NativeGiftApp = {
  async addListener(_event, receive) { metrics.registrations++; listener = receive; return { async remove() { listener = undefined; } }; },
  async getLaunchUrl() { metrics.launches++; return launch; },
};
const loadApp = async () => app;
const transport: GiftTransport = {
  async preview(link) {
    metrics.previews++;
    metrics.lastGiftId = link.giftId ?? null;
    return { giftId: "gift____________", assets: [], metadata: { title: "A private gift" }, preview: { sender: "Alex", title: "A private gift", author: "A. Writer", summary: "A private summary", message: "For you", coverUrl: null, formats: ["EPUB"], sizeBytes: 12 } };
  },
  async receive(_link, _details, signal, onProgress) {
    metrics.receives++;
    if (!query.has("progress")) return;
    window.reportGiftProgress = onProgress;
    await new Promise<void>((_resolve, reject) => signal.addEventListener("abort", () => reject(signal.reason), { once: true }));
  },
};
declare global { interface Window { reportGiftProgress?: GiftDownloadProgress } }
declare global { interface Window { nativeGiftTest: { metrics: typeof metrics; finish(url?: string): void; open(url: string): void } } }
window.nativeGiftTest = { metrics, finish(url) { resolveLaunch(url ? { url } : undefined); }, open(url) { listener?.({ url }); } };
function Fallback() {
  const covered = useImmersiveOverlayOpen();
  useEffect(() => { metrics.fallbackMounts++; }, []);
  return <>
    <h1 data-native-tabs={covered ? "hidden" : "visible"}>Server onboarding fallback</h1>
    <OpenGiftButton />
  </>;
}
const query = new URLSearchParams(location.search);
// `?receiving=off` starts with the device's receiving switch off, as a new install does.
let receivingOn = false;
const receiving = query.get("receiving") === "off" ? { enabled: () => receivingOn, set(value: boolean) { receivingOn = value; } } : undefined;
createRoot(document.getElementById("root")!).render(<GiftAppBoundary enabled={query.get("enabled") === "1"} native associatedOrigins={["https://owner.example"]} transport={transport} loadApp={loadApp} receiving={receiving}><Fallback /></GiftAppBoundary>);
