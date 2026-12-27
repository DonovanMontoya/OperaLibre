import { Capacitor } from "@capacitor/core";
import { lazy, Suspense, useCallback, useEffect, useState, type ReactNode } from "react";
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
  setResponseSnapshotStore,
  setUnauthorizedHandler
} from "./api";
import { AuthGate, ServerSetup } from "./Auth";
import { clearCarLibrary } from "./carPlay";
import { DEMO_USER, enterDemoMode, exitDemoMode, isDemoMode } from "./demo";
import { NativeLaunchCover } from "./LaunchCover";
import { DEVICE_USER } from "./localLibrary";
import { MainApp } from "./MainApp";
import { cacheOfflineUser, forgetOfflineUser, getOfflineUser, responseSnapshotStore } from "./offline";
import {
  canRestoreCachedSession,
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

  // A launch should not sit behind a network round trip. This is the same
  // cached identity used for offline mode; checkAuth validates it in the
  // background and still returns to login if the server rejects the session,
  // as does the first request the server answers with 401. Meanwhile the
  // shelf paints from its cache and the library request starts alongside the
  // status check instead of after it.
  // Downloaded media needs neither remote artwork nor the query-safe media
  // credential. Older installs that have the full session token and cached
  // identity must therefore open immediately too; checkAuth fills the newer
  // media token in the background when the server is reachable.
  const offlineUser = getOfflineUser();
  const cachedUser = canRestoreCachedSession(
    Capacitor.isNativePlatform(),
    getStoredToken(),
    !!offlineUser
  ) ? offlineUser : null;
  return cachedUser
    ? { phase: "ready", user: cachedUser }
    : { phase: "loading" };
}

setResponseSnapshotStore(responseSnapshotStore);

// The wrapper a launch without gift support renders, so the page has the
// same shape either way.
function GiftlessShell({ children }: { children: ReactNode }) {
  return <div style={{ display: "contents" }}>{children}</div>;
}

// Gift links open only in the phone apps (NativeGiftShell). The bundle is on
// the device there, so the import cannot really fail; if it ever did, the app
// still opens, only without gift links.
const NativeGiftShell = lazy(() => import("./NativeGiftShell").catch(() => ({ default: GiftlessShell })));

/**
 * In a browser the cached account is what opens the next launch straight onto
 * the shelf (canRestoreCachedSession). Once the server says the session ended
 * it must go, or every launch would paint that account's shelf before the
 * sign-in screen. The phone apps go by their stored token, which is cleared
 * instead, and keep the account for offline listening.
 */
function forgetRejectedBrowserSession() {
  if (!Capacitor.isNativePlatform()) forgetOfflineUser();
}

export default function App() {
  if (!Capacitor.isNativePlatform()) return <GiftlessShell><AuthenticatedApp /></GiftlessShell>;
  // The gift boundary shows the same cover while it waits for a launch link.
  return <Suspense fallback={<NativeLaunchCover ready={false} />}>
    <NativeGiftShell><AuthenticatedApp /></NativeGiftShell>
  </Suspense>;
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
        forgetRejectedBrowserSession();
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
        forgetRejectedBrowserSession();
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
      forgetRejectedBrowserSession();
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
          // A sign-in answers without the server's switches; the player reads one.
          if (!Capacitor.isNativePlatform()) void getAuthStatus().catch(() => undefined);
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
        // The finish feed and the Audible catalogue kept for the next launch.
        // Not awaited: storage that hangs must not hold up signing out.
        void responseSnapshotStore.forget().catch(() => undefined);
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

