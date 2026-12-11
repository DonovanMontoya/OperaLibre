import "./schedulerHost";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { markNativePlatform, syncStatusBarStyle } from "./native";
import { installPressGuard } from "./pressGuard";
import { applyStoredRotationLock } from "./rotationLock";
import { applyStoredAppearance, readStoredAppearanceMode, watchSystemAppearance } from "./appearance";
import { applyStoredColorVision } from "./colorVision";
import { Capacitor } from "@capacitor/core";
import { installStaleBuildRecovery, mediaPlaying, staleBuildReloadHeld } from "./staleBuild";
import { adoptCompleteStylesheet, NATIVE_STYLESHEET_FILE } from "./stylesheetSplit";
import "./styles.css";
import "./colorVision.css";

markNativePlatform();
installPressGuard();
applyStoredAppearance();
applyStoredColorVision();
watchSystemAppearance();
syncStatusBarStyle(readStoredAppearanceMode());
installStaleBuildRecovery(window, {
  context: () => ({
    localBundle: Capacitor.isNativePlatform() || window.__OPERALIBRE_NATIVE_SHELL__ === true,
    busy: staleBuildReloadHeld() || mediaPlaying(document.querySelectorAll<HTMLMediaElement>("audio, video")),
    // This module is part of the entry script, so its address names the build.
    entryScriptUrl: import.meta.url,
    storage: (() => {
      try {
        return window.sessionStorage;
      } catch {
        return null;
      }
    })()
  }),
  fetchPage: (url) => fetch(url, { cache: "no-store", credentials: "same-origin" }),
  reload: () => window.location.reload()
});
void applyStoredRotationLock().catch((error) => {
  console.warn("Could not restore the app rotation lock", error);
});

// A built page links a stylesheet trimmed of the phone apps' rules; the apps
// render once their complete copy is in its place (stylesheetSplit.ts). The
// dev server serves every stylesheet whole.
const stylesheetReady = Capacitor.isNativePlatform() && import.meta.env.PROD
  ? adoptCompleteStylesheet(document, new URL(NATIVE_STYLESHEET_FILE, import.meta.url).href)
  : Promise.resolve();

void stylesheetReady.then(() => {
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App />
    </StrictMode>
  );
});
