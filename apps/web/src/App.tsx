import { Capacitor } from "@capacitor/core";
import { useCallback, useEffect, useState } from "react";
import {
  clearServerUrl,
  droppedUnsupportedServer,
  enterLocalMode,
  exitLocalMode,
  forgetAllSignIns,
  getAuthStatus,
  getMe,
  getStoredMediaToken,
  getStoredToken,
  hasUserConfiguredServer,
  isLocalMode,
  isNetworkError,
  logout as apiLogout,
  pinActiveServerId,
  reconnectUsingServerAliases,
  setStoredMediaToken,
  setStoredToken,
  setUnauthorizedHandler
} from "./api";
import { AuthGate, ServerSetup } from "./Auth";
import { clearCarLibrary } from "./carPlay";
import { DEMO_USER, enterDemoMode, exitDemoMode, isDemoMode } from "./demo";
import { GiftAppBoundary } from "./GiftAppBoundary";
import { compareAndSwapNativeGiftRecoveryState, loadOptionalNativeGiftRecoveryState } from "./giftNativeRecovery";
import { createNativeGiftStaging, recoverNativeGiftStaging } from "./giftNativeStaging";
import { createPersistentGiftTransport } from "./giftPersistentTransport";
import { fetchVerifiedGiftPreview } from "./giftPreviewSource";
import { deviceGiftReceiving } from "./giftReceiving";
import { NativeLaunchCover } from "./LaunchCover";
import { DEVICE_USER } from "./localLibrary";
import { MainApp } from "./MainApp";
import { cacheOfflineUser, forgetOfflineUser, getOfflineUser } from "./offline";
import {
  canRestoreCachedNativeSession,
  shouldRefreshMediaCredential,
  startupWithoutServer
} from "./startup";
import type { AuthUser } from "./types";

type AuthState =
  | { phase: "loading" }
  | { phase: "server"; returnToLocal?: boolean }
  | { phase: "setup"; setupTokenRequired: boolean; setupLocalOnly: boolean }
  | { phase: "login" }
  | { phase: "ready"; user: AuthUser };

function initialAuthState(): AuthState {
  if (isDemoMode()) return { phase: "ready", user: DEMO_USER };
  if (isLocalMode()) return { phase: "ready", user: DEVICE_USER };
  if (!hasUserConfiguredServer()) {
    // Connecting stays one tap away on the shelf and in settings. The mode
    // must be persisted before MainApp renders because it reads isLocalMode()
    // directly.
    if (startupWithoutServer(Capacitor.isNativePlatform(), droppedUnsupportedServer()) === "local") {
      enterLocalMode();
      return { phase: "ready", user: DEVICE_USER };
    }
    return { phase: "server" };
  }

  // A native launch should not sit behind a network timeout. This is the same
  // cached identity used for offline mode; checkAuth validates it in the
  // background and still returns to login if the server rejects the session.
  // Downloaded media needs neither remote artwork nor the query-safe media
  // credential. Older installs that have the full session token and cached
  // identity must therefore open immediately too; checkAuth fills the newer
  // media token in the background when the server is reachable.
  const offlineUser = Capacitor.isNativePlatform() ? getOfflineUser() : null;
  const cachedUser = canRestoreCachedNativeSession(
    Capacitor.isNativePlatform(),
    getStoredToken(),
    !!offlineUser
  ) ? offlineUser : null;
  return cachedUser
    ? { phase: "ready", user: cachedUser }
    : { phase: "loading" };
}

// Gift links open only in the phone apps, which can store the book, and only
// after the device's owner turns receiving on.
const experimentalGiftTransport = createPersistentGiftTransport(fetchVerifiedGiftPreview, {
  storage: { loadOptional: loadOptionalNativeGiftRecoveryState, compareAndSwap: compareAndSwapNativeGiftRecoveryState },
  stages: { create: createNativeGiftStaging, recover: recoverNativeGiftStaging }
});

export default function App() {
  return <GiftAppBoundary enabled={Capacitor.isNativePlatform()} native={Capacitor.isNativePlatform()} transport={experimentalGiftTransport} receiving={deviceGiftReceiving}>
    <AuthenticatedApp />
  </GiftAppBoundary>;
}

function AuthenticatedApp() {
  const [authState, setAuthState] = useState<AuthState>(initialAuthState);

  const checkAuth = useCallback(async () => {
    if (isDemoMode()) {
      setAuthState({ phase: "ready", user: DEMO_USER });
      return;
    }
    if (isLocalMode()) {
      setAuthState({ phase: "ready", user: DEVICE_USER });
      return;
    }
    if (!hasUserConfiguredServer()) {
      if (startupWithoutServer(Capacitor.isNativePlatform(), droppedUnsupportedServer()) === "local") {
        enterLocalMode();
        setAuthState({ phase: "ready", user: DEVICE_USER });
        return;
      }
      setAuthState({ phase: "server" });
      return;
    }
    try {
      const status = await getAuthStatus();
      if (status.setupRequired) {
        await clearCarLibrary();
        setStoredToken(null);
        setAuthState({
          phase: "setup",
          setupTokenRequired: status.setupTokenRequired ?? false,
          setupLocalOnly: status.setupLocalOnly ?? false
        });
        return;
      }
      if (status.user) {
        // Servers released before the narrower media credential return no
        // mediaToken and still expect the session token on media URLs.
        setStoredMediaToken(status.mediaToken ?? getStoredToken());
        cacheOfflineUser(status.user);
        setAuthState({ phase: "ready", user: status.user });
        void pinActiveServerId().catch(() => undefined);
        return;
      }
      const token = getStoredToken();
      if (!token) {
        await clearCarLibrary();
        setAuthState({ phase: "login" });
        return;
      }
      try {
        const user = await getMe();
        cacheOfflineUser(user);
        setAuthState({ phase: "ready", user });
        void pinActiveServerId().catch(() => undefined);
      } catch (error) {
        // Keep the token when the server is simply unreachable; only a real
        // rejection should end the session.
        if (isNetworkError(error)) {
          if (await reconnectUsingServerAliases()) {
            await checkAuth();
            return;
          }
          const offlineUser = getOfflineUser();
          setAuthState(offlineUser ? { phase: "ready", user: offlineUser } : { phase: "login" });
          return;
        }
        await clearCarLibrary();
        setStoredToken(null);
        setAuthState({ phase: "login" });
      }
    } catch (error) {
      if (isNetworkError(error) && await reconnectUsingServerAliases()) {
        await checkAuth();
        return;
      }
      const offlineUser = getOfflineUser();
      setAuthState(offlineUser ? { phase: "ready", user: offlineUser } : { phase: "login" });
    }
  }, []);

  useEffect(() => {
    // CarPlay keeps its own copy of the library; one from a forgotten server
    // must not stay browsable there.
    if (droppedUnsupportedServer()) void clearCarLibrary().catch(console.error);
  }, []);

  useEffect(() => {
    setUnauthorizedHandler(() => {
      void clearCarLibrary().catch(console.error);
      setStoredToken(null);
      setAuthState({ phase: "login" });
    });
    void checkAuth();
    return () => setUnauthorizedHandler(null);
  }, [checkAuth]);

  // A session restored offline has no media credential. Any sign the server
  // is reachable again (the network returning, the app foregrounding, or a
  // library listing that succeeds) fetches it, or streams stay unauthorized.
  const refreshMediaCredential = useCallback(() => {
    if (!shouldRefreshMediaCredential(
      Capacitor.isNativePlatform(),
      getStoredToken(),
      getStoredMediaToken(),
      hasUserConfiguredServer(),
      isLocalMode(),
      isDemoMode()
    )) return;
    void checkAuth();
  }, [checkAuth]);

  useEffect(() => {
    if (!Capacitor.isNativePlatform()) return;
    const refreshMediaCredentialOnForeground = () => {
      if (!document.hidden && navigator.onLine) refreshMediaCredential();
    };
    window.addEventListener("online", refreshMediaCredential);
    document.addEventListener("visibilitychange", refreshMediaCredentialOnForeground);
    return () => {
      window.removeEventListener("online", refreshMediaCredential);
      document.removeEventListener("visibilitychange", refreshMediaCredentialOnForeground);
    };
  }, [refreshMediaCredential]);

  const handleCurrentUserChanged = useCallback((user: AuthUser) => {
    cacheOfflineUser(user);
    setAuthState({ phase: "ready", user });
  }, []);

  if (authState.phase === "loading") {
    if (Capacitor.isNativePlatform()) return <NativeLaunchCover ready={false} />;
    return (
      <main className="auth-shell startup-shell">
        <div className="startup-loader" role="status" aria-live="polite" aria-label="Opening OperaLibre">
          <div className="startup-mark" aria-hidden="true">
            <span className="startup-book startup-book-left"><i /></span>
            <span className="startup-book startup-book-center"><i /></span>
            <span className="startup-book startup-book-right"><i /></span>
            <span className="startup-sweep" />
          </div>
          <div className="startup-title" aria-hidden="true">
            <span>Opera</span><em>Libre</em>
          </div>
          <span className="startup-caption">Opening the library</span>
          <span className="startup-progress" aria-hidden="true"><i /></span>
        </div>
      </main>
    );
  }

  if (authState.phase === "server") {
    return (
      <ServerSetup
        onConnected={() => {
          setAuthState({ phase: "loading" });
          void checkAuth();
        }}
        onDemo={() => {
          enterDemoMode();
          setAuthState({ phase: "ready", user: DEMO_USER });
        }}
        onLocal={Capacitor.isNativePlatform() ? () => {
          enterLocalMode();
          setAuthState({ phase: "ready", user: DEVICE_USER });
        } : undefined}
        onCancel={authState.returnToLocal ? () => {
          enterLocalMode();
          setAuthState({ phase: "ready", user: DEVICE_USER });
        } : undefined}
      />
    );
  }

  if (authState.phase === "setup" || authState.phase === "login") {
    return (
      <AuthGate
        mode={authState.phase}
        setupTokenRequired={authState.phase === "setup" ? authState.setupTokenRequired : false}
        setupLocalOnly={authState.phase === "setup" ? authState.setupLocalOnly : false}
        onAuthenticated={(response) => {
          setStoredToken(response.token);
          setStoredMediaToken(response.mediaToken ?? response.token);
          cacheOfflineUser(response.user);
          setAuthState({ phase: "ready", user: response.user });
          // Typing a password here is the user vouching for this address.
          void pinActiveServerId(true).catch(() => undefined);
        }}
        onChangeServer={async () => {
          await clearCarLibrary();
          forgetAllSignIns();
          clearServerUrl();
          setAuthState({ phase: "server" });
        }}
      />
    );
  }

  return (
    <MainApp
      currentUser={authState.user}
      onCurrentUserChanged={handleCurrentUserChanged}
      onServerReachable={refreshMediaCredential}
      onConnectServer={async () => {
        await clearCarLibrary();
        exitLocalMode();
        setAuthState({ phase: "server", returnToLocal: true });
      }}
      onLogout={async () => {
        await clearCarLibrary();
        if (isLocalMode()) {
          exitLocalMode();
          setAuthState({ phase: "server" });
          return;
        }
        const leavingDemo = isDemoMode();
        try {
          await apiLogout();
        } catch {
          // ignore
        }
        forgetAllSignIns();
        // Otherwise checkAuth's offline fallback signs the account straight
        // back in the next time the server cannot be reached.
        forgetOfflineUser();
        if (leavingDemo) {
          exitDemoMode();
          setAuthState({ phase: "server" });
        } else {
          setAuthState({ phase: "login" });
        }
      }}
    />
  );
}

