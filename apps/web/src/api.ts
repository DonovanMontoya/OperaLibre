import type { ListeningEvent } from "./listeningEventsModel";
import { createPlaybackReporter } from "./playbackReporting";
import type { ServerBackend, ProgressWrite, ProgressWriteOptions } from "./serverBackend";
import { Capacitor } from "@capacitor/core";
import { dropRemovedServerConnection } from "./removedServers";
import { ApiError, isMissingRoute } from "./apiError";
import { ConditionalCaches } from "./etagCache";
import type { Clip } from "./clips";
import type { Highlight } from "./highlights";
import type { WrappedSummary } from "./wrappedModel";
import { fetchWithTimeout, type TimeoutMode } from "./fetchWithTimeout";
import { holdStaleBuildReload } from "./staleBuild";
import { keepSnapshot, loadSnapshot, type ResponseSnapshotStore } from "./responseSnapshots";
import { giftBrokerTransportSecure } from "./giftBrokerOrigin";
import { parseCreatedGift, parseGiftInventory, type SelectedGiftRequest } from "./giftSelectionModel";
import { giftOwnerConfigurationPayload, parseGiftConnectionCheck, parseGiftOwnerConfiguration, type GiftCloudflareSetup, type GiftOwnerConfigurationRequest } from "./giftOwnerSetupModel";
import type {
  AlignmentStatus,
  AuthStatus,
  AuthUser,
  Book,
  BookMetadataUpdate,
  BookProgress,
  FaststartStatus,
  FinishFeed,
  JobCreated,
  JobStatus,
  LibationAccess,
  LibationAccessStatus,
  LibationBook,
  LibroImportStatus,
  LibroAccountStatus,
  LibationDownloadRequest,
  LibationStatus,
  LibationSetup,
  LibationLoginStarted,
  LoginResponse,
  ProfileStats,
  Progress,
  ServerType,
  SyncAddonStatus,
  SyncMap,
  SyncReport,
  UpdateInstallStarted,
  FrontendUpdateStatus,
  UpdateStatus,
  UpdateChannel,
  BookRating
} from "./types";
import { jellyfinMediaPath } from "./jellyfinMedia";
import { isProfileStats } from "./profileCache";
import { progressTimestamp, randomId, serverStorageKey, tzOffsetMinutes } from "./reliability";
import {
  browserApiBase,
  normalizeServerAddress,
  requireSecurePublicServerAddress,
  upgradeStoredNativeServerAddress,
  usesSameOriginMediaCookieFor
} from "./serverAddress";
import { readServerId, refuseDifferentServer } from "./serverIdentity";
import { addressKey, CredentialVault, reconnectCandidates } from "./addressCredentials";
import {
  DEMO_USER,
  demoMediaUrl,
  getDemoBooks,
  getDemoProfileStats,
  getDemoProgress,
  isDemoMediaPath,
  isDemoMode,
  saveDemoProgress,
  setDemoBookCompletion
} from "./demo";

const configuredApiBase = import.meta.env.VITE_API_BASE?.trim();
const SERVER_URL_STORAGE_KEY = "operalibre.serverUrl";
const SERVER_TYPE_STORAGE_KEY = "operalibre.serverType";
const SERVER_IDENTITY_URL_STORAGE_KEY = "operalibre.serverIdentityUrl";
const SERVER_ID_STORAGE_KEY = "operalibre.serverId";
const SERVER_ALIASES_STORAGE_KEY = "operalibre.serverAliases";
const STARTUP_TIMEOUT_MS = 8_000;

/**
 * The docs-site page (built from docs/getting-started.md in the repo) that
 * explains what an OperaLibre server is and how to stand one up. Shown to
 * readers who reached the app before they have a server.
 */
export const SERVER_SETUP_GUIDE_URL = "https://donovanmontoya.github.io/OperaLibre/getting-started.html";
const LOCAL_MODE_STORAGE_KEY = "operalibre.localMode";

export function defaultServerUrl() {
  if (typeof window === "undefined") {
    return "";
  }

  if (Capacitor.isNativePlatform()) {
    return "";
  }

  const { hostname, protocol } = window.location;
  const host = hostname || "localhost";
  const scheme = protocol === "https:" ? "https:" : "http:";
  // A production bundle is normally served by the Rust server or by the
  // same-origin TLS proxy. Only Vite development needs to address port 4920
  // directly; its own /api proxy remains available as a fallback as well.
  if (window.location.port === "5173") {
    return `${scheme}//${host}:4920`;
  }
  return window.location.origin;
}

// The macOS shell is a plain, desktop-sized WKWebView, not a Capacitor
// runtime — it should keep the regular desktop layout, so it must NOT be
// treated as a Capacitor app (that also switches the app into the mobile
// single-pane / bottom-tab-bar UI built for phone-sized Capacitor builds).
// It does need the same credential handling as Capacitor apps though: the
// shell serves the SPA from a local origin (127.0.0.1) that's different from
// the configured server's origin, so a session cookie can never be set/sent
// across that boundary. It identifies itself with an injected flag instead
// (see apps/macos/Sources/OperaLibre/main.swift). Without this, the token
// storage functions below delete any persisted auth token on every launch.
function usesNativeCredentialStorage(): boolean {
  const isMacShell = typeof window !== "undefined" && window.__OPERALIBRE_NATIVE_SHELL__ === true;
  return Capacitor.isNativePlatform() || isMacShell;
}

function isLoopbackServerUrl(value: string): boolean {
  try {
    const hostname = new URL(normalizeServerAddress(value)).hostname.toLowerCase();
    return hostname === "localhost" || hostname === "127.0.0.1" || hostname === "::1";
  } catch {
    return false;
  }
}

export type ServerAlias = {
  id: string;
  name: string;
  url: string;
};

export function getServerAliases(): ServerAlias[] {
  if (typeof window === "undefined") return [];
  try {
    const parsed = JSON.parse(window.localStorage.getItem(SERVER_ALIASES_STORAGE_KEY) ?? "[]");
    if (!Array.isArray(parsed)) return [];
    return parsed.filter((alias): alias is ServerAlias =>
      typeof alias?.id === "string" && typeof alias?.name === "string" && typeof alias?.url === "string"
    );
  } catch {
    return [];
  }
}

function storeServerAliases(aliases: ServerAlias[]) {
  if (typeof window !== "undefined") {
    window.localStorage.setItem(SERVER_ALIASES_STORAGE_KEY, JSON.stringify(aliases));
  }
}

export function addServerAlias(name: string, rawUrl: string): ServerAlias {
  const trimmedName = name.trim();
  const url = usesNativeCredentialStorage()
    ? requireSecurePublicServerAddress(rawUrl)
    : normalizeServerAddress(rawUrl);
  if (!trimmedName) throw new Error("Alias name is required.");
  if (!url) throw new Error("Alias URL is required.");
  const aliases = getServerAliases();
  if (aliases.some((alias) => alias.name.toLowerCase() === trimmedName.toLowerCase())) {
    throw new Error("An alias with that name already exists.");
  }
  if (aliases.some((alias) => addressKey(alias.url) === addressKey(url))) {
    throw new Error("That server address is already saved.");
  }
  const alias = { id: randomId(), name: trimmedName, url };
  // Existing installs predate the identity key. Pin their current address
  // before an alias can become active so caches remain tied to one server.
  if (typeof window !== "undefined" && !window.localStorage.getItem(SERVER_IDENTITY_URL_STORAGE_KEY)) {
    window.localStorage.setItem(SERVER_IDENTITY_URL_STORAGE_KEY, getServerUrl());
  }
  storeServerAliases([...aliases, alias]);
  return alias;
}

export function removeServerAlias(id: string) {
  const removed = getServerAliases().find((alias) => alias.id === id);
  // The active address keeps its sign-in: it is still the one in use.
  if (removed && addressKey(removed.url) !== addressKey(getServerUrl())) {
    credentialVault().forget(removed.url);
  }
  storeServerAliases(getServerAliases().filter((alias) => alias.id !== id));
}

function getPinnedServerId(): string | null {
  return typeof window === "undefined" ? null : window.localStorage.getItem(SERVER_ID_STORAGE_KEY);
}

function storePinnedServerId(serverId: string | null) {
  if (typeof window === "undefined") return;
  if (serverId) {
    window.localStorage.setItem(SERVER_ID_STORAGE_KEY, serverId);
  } else {
    window.localStorage.removeItem(SERVER_ID_STORAGE_KEY);
  }
}

/**
 * Remember which server the active address reaches, so a saved address that
 * turns out to be some other server is not treated as the same library.
 * Installs that predate the pin get one the first time they reach their
 * server; `replace` re-pins after an explicit sign-in, when the server at
 * this address may have been reinstalled. The identity is public: it guards
 * against mixing two libraries, never against an impostor.
 */
export async function pinActiveServerId(replace = false): Promise<string | null> {
  const pinned = getPinnedServerId();
  if (isDemoMode() || isLocalMode() || (pinned && !replace)) {
    return pinned;
  }
  const url = getServerUrl();
  const reported = await pingServer(getServerType(), url);
  // The active address can change while the check is in flight.
  if (getServerUrl() !== url) {
    return pinned;
  }
  if (!reported) {
    return pinned;
  }
  storePinnedServerId(reported);
  return reported;
}

/**
 * Make a saved address the active one. Nothing is carried over: requests to
 * it use the sign-in made at that address, so it must already have one.
 */
export async function activateServerAlias(alias: ServerAlias) {
  if (!hasSignInAt(alias.url)) {
    throw new Error("Sign in at that address before using it.");
  }
  refuseDifferentServer(getPinnedServerId(), await pingServer(getServerType(), alias.url));
  setServerUrl(alias.url);
}

/**
 * Sign in at a saved address without leaving the active one. The password
 * goes only to that address and the sign-in it returns is kept for that
 * address alone; the active address and its sign-in are untouched.
 */
export async function signInAtAddress(rawUrl: string, username: string, password: string) {
  const serverType = getServerType();
  refuseDifferentServer(getPinnedServerId(), await pingServer(serverType, rawUrl));
  const base = serverRequestBase(serverType, rawUrl);
  const response = serverType === "jellyfin"
    ? await loginToJellyfin(base, username, password)
    : await requestAt<LoginResponse>(base, null, "/api/auth/login", {
      method: "POST",
      body: JSON.stringify({ username, password }),
      ignoreUnauthorized: true
    });
  credentialVault().update(rawUrl, {
    token: response.token,
    // Servers released before the narrower media credential return no
    // mediaToken and still expect the session token on media URLs.
    mediaToken: response.mediaToken ?? response.token
  });
}

/**
 * On iOS, a server can be reachable through different private-network
 * addresses depending on the network in use. When the active address is
 * unavailable, move to the first saved address that answers and that the
 * user has already signed in at.
 */
export async function reconnectUsingServerAliases(): Promise<boolean> {
  if (!Capacitor.isNativePlatform()) {
    return false;
  }

  const candidates = reconnectCandidates(
    getServerUrl(),
    getServerIdentityUrl(),
    getServerAliases().map((alias) => alias.url),
    hasSignInAt
  );
  if (!candidates.length) {
    return false;
  }
  const serverType = getServerType();
  const pinnedServerId = getPinnedServerId();
  // Race all signed-in aliases in parallel so an unreachable LAN IP does not
  // block switching to a reachable WAN address for a full startup timeout.
  const winner = await new Promise<string | null>((resolve) => {
    let settled = false;
    let remaining = candidates.length;
    for (const url of candidates) {
      void (async () => {
        if (!hasSignInAt(url)) {
          throw new Error("Sign in at that address before using it.");
        }
        refuseDifferentServer(pinnedServerId, await pingServer(serverType, url));
        return url;
      })().then(
        (reachableUrl) => {
          if (!settled) {
            settled = true;
            resolve(reachableUrl);
          }
        },
        () => {
          remaining -= 1;
          if (!settled && remaining === 0) {
            settled = true;
            resolve(null);
          }
        }
      );
    }
  });
  if (!winner) {
    return false;
  }
  setServerUrl(winner);
  return true;
}

let storedServerUrl: string | null = null;
let droppedRemovedServer = false;

function readStoredServerUrl(): string | null {
  if (storedServerUrl !== null) {
    return storedServerUrl || null;
  }
  if (typeof window === "undefined") {
    return null;
  }
  // Before anything reads the saved address: a connection to a server kind
  // the app no longer supports must not be treated as an OperaLibre server.
  droppedRemovedServer = dropRemovedServerConnection(window.localStorage, [
    SERVER_URL_STORAGE_KEY,
    SERVER_IDENTITY_URL_STORAGE_KEY,
    SERVER_ID_STORAGE_KEY,
    SERVER_ALIASES_STORAGE_KEY
  ], supportsJellyfin());
  const stored = window.localStorage.getItem(SERVER_URL_STORAGE_KEY) ?? "";
  storedServerUrl = usesNativeCredentialStorage()
    ? upgradeStoredNativeServerAddress(stored)
    : stored;
  if (storedServerUrl && storedServerUrl !== stored) {
    window.localStorage.setItem(SERVER_URL_STORAGE_KEY, storedServerUrl);
  }
  // Opening the vault can move the active address (see credentialVault), so
  // it happens before the address is first handed out.
  const credentials = credentialVault();
  // The dropped connection's sign-ins belong to that server alone.
  if (droppedRemovedServer) credentials.forgetAll();
  return storedServerUrl || null;
}

/**
 * Whether this launch forgot a saved connection to a server kind the app no
 * longer supports. The app then opens at the server picker, on every
 * platform, and says why.
 */
export function droppedUnsupportedServer(): boolean {
  readStoredServerUrl();
  return droppedRemovedServer;
}

// The server address, ignoring the on-device and demo modes layered over it.
function configuredServerUrl(): string {
  const url = readStoredServerUrl() ?? configuredApiBase ?? defaultServerUrl();
  return usesNativeCredentialStorage() ? upgradeStoredNativeServerAddress(url) : url;
}

export function getServerUrl(): string {
  if (isLocalMode()) return "This device";
  if (isDemoMode()) return "On-device demo";
  return configuredServerUrl();
}

export function supportsJellyfin(): boolean {
  return Capacitor.getPlatform() === "ios";
}

export function getServerType(): ServerType {
  if (!supportsJellyfin() || isDemoMode() || isLocalMode()) return "operalibre";
  if (typeof window === "undefined") {
    return "operalibre";
  }
  return window.localStorage.getItem(SERVER_TYPE_STORAGE_KEY) === "jellyfin"
    ? "jellyfin"
    : "operalibre";
}

export function getServerStorageKey(): string {
  if (isLocalMode()) return "device-local";
  return serverStorageKey(getServerType(), getServerIdentityUrl());
}

export function isLocalMode(): boolean {
  return typeof window !== "undefined" && window.localStorage.getItem(LOCAL_MODE_STORAGE_KEY) === "true";
}

export function enterLocalMode() {
  window.localStorage.setItem(LOCAL_MODE_STORAGE_KEY, "true");
}

export function exitLocalMode() {
  window.localStorage.removeItem(LOCAL_MODE_STORAGE_KEY);
}

export function getServerIdentityUrl(): string {
  const url = typeof window === "undefined"
    ? getServerUrl()
    : window.localStorage.getItem(SERVER_IDENTITY_URL_STORAGE_KEY) ?? getServerUrl();
  const secured = usesNativeCredentialStorage() ? upgradeStoredNativeServerAddress(url) : url;
  if (typeof window !== "undefined" && secured !== url) {
    window.localStorage.setItem(SERVER_IDENTITY_URL_STORAGE_KEY, secured);
  }
  return secured;
}

function setServerType(serverType: ServerType) {
  if (typeof window !== "undefined") {
    window.localStorage.setItem(SERVER_TYPE_STORAGE_KEY, serverType);
  }
}

export function hasUserConfiguredServer(): boolean {
  return isDemoMode() || !!readStoredServerUrl();
}

function setServerUrl(rawValue: string) {
  const value = usesNativeCredentialStorage()
    ? requireSecurePublicServerAddress(rawValue)
    : normalizeServerAddress(rawValue);
  storedServerUrl = value;
  if (typeof window === "undefined") {
    return;
  }
  if (value) {
    window.localStorage.setItem(SERVER_URL_STORAGE_KEY, value);
  } else {
    window.localStorage.removeItem(SERVER_URL_STORAGE_KEY);
  }
}

/**
 * `serverId` is what the address reported when it was pinged. A familiar
 * address that now reports a different server is a new connection: its
 * sign-ins and aliases belonged to the server that used to be there.
 */
export function setServerConnection(serverType: ServerType, rawValue: string, serverId: string | null) {
  const pinned = getPinnedServerId();
  const changed = getServerType() !== serverType
    || getServerUrl() !== normalizeServerAddress(rawValue)
    || (pinned !== null && serverId !== null && pinned !== serverId);
  setServerUrl(rawValue);
  setServerType(serverType);
  if (typeof window !== "undefined") {
    window.localStorage.setItem(SERVER_IDENTITY_URL_STORAGE_KEY, normalizeServerAddress(rawValue));
    if (changed) storeServerAliases([]);
  }
  if (changed || serverId) {
    storePinnedServerId(serverId);
  }
  if (changed) {
    forgetAllSignIns();
  }
}

export function clearServerUrl() {
  clearConditionalCache();
  setServerUrl("");
}

function currentApiBase(): string {
  const serverUrl = getServerUrl();
  if (
    typeof window !== "undefined"
    && !Capacitor.isNativePlatform()
    && getServerType() === "operalibre"
  ) {
    return browserApiBase(serverUrl, window.location.origin);
  }
  return serverUrl;
}

// Where unauthenticated requests to a candidate address are sent, after the
// same checks a saved address must pass.
function serverRequestBase(serverType: ServerType, rawValue: string): string {
  const base = usesNativeCredentialStorage()
    ? requireSecurePublicServerAddress(rawValue)
    : normalizeServerAddress(rawValue);
  if (!base) {
    throw new Error("Server URL is required.");
  }
  if (Capacitor.isNativePlatform() && isLoopbackServerUrl(base)) {
    const port = serverType === "jellyfin" ? 8096 : 4920;
    throw new Error(
      `localhost points to this iPhone. Use the server computer's LAN address, for example http://My-Mac.local:${port}.`
    );
  }
  return serverType === "operalibre" && typeof window !== "undefined"
    ? browserApiBase(base, window.location.origin)
    : base;
}

/**
 * Check that a server answers at an address. Resolves to the identity it
 * reports, or null from a server too old to report one.
 */
export async function pingServer(serverType: ServerType, rawValue: string): Promise<string | null> {
  const requestBase = serverRequestBase(serverType, rawValue);
  if (serverType === "jellyfin") {
    return pingJellyfin(requestBase);
  }
  return fetchWithTimeout(`${requestBase}/api/health`, {
    method: "GET",
    // Cookies go along only to an address the user has signed in at, or to
    // the page's own origin, where a proxy in front of the server may need
    // its own. An address still being checked is sent none.
    credentials: hasSignInAt(rawValue) ? "include" : "same-origin"
  }, async (response) => {
    if (!response.ok) {
      throw new Error(`Server responded ${response.status}.`);
    }
    return readServerId(await response.json().catch(() => null));
  }, STARTUP_TIMEOUT_MS);
}

let unauthorizedHandler: (() => void) | null = null;

export function setUnauthorizedHandler(handler: (() => void) | null) {
  unauthorizedHandler = handler;
}

let vault: CredentialVault | null = null;

// The address the user first connected and signed in at.
function originalServerUrl(): string {
  const url = (typeof window === "undefined" ? null : window.localStorage.getItem(SERVER_IDENTITY_URL_STORAGE_KEY))
    ?? configuredServerUrl();
  return usesNativeCredentialStorage() ? upgradeStoredNativeServerAddress(url) : url;
}

/**
 * Every address's sign-in, readable only for that address. The token getters
 * below always answer for the active address, so changing the address changes
 * which sign-in a request can see; there is no step that could be skipped.
 */
function credentialVault(): CredentialVault {
  if (vault) return vault;
  // The first load of the address opens the vault itself, with the address
  // already in hand for the vault to read.
  readStoredServerUrl();
  if (vault) return vault;
  vault = new CredentialVault(
    typeof window === "undefined" ? null : window.localStorage,
    usesNativeCredentialStorage,
    originalServerUrl
  );
  // Builds from before sign-ins were kept per address had one, and could be
  // using it at an alias. It is filed under the original address, so the app
  // goes back there too: the alias needs its own sign-in before it is used.
  if (vault.migratedLegacySignIn && addressKey(configuredServerUrl()) !== addressKey(originalServerUrl())) {
    setServerUrl(originalServerUrl());
  }
  return vault;
}

export function getStoredToken(): string | null {
  return credentialVault().get(getServerUrl()).token ?? null;
}

/** Save the active address's sign-in; null ends it, media credential included. */
export function setStoredToken(token: string | null) {
  const previous = getStoredToken();
  if (token) {
    credentialVault().update(getServerUrl(), { token });
  } else {
    credentialVault().forget(getServerUrl());
  }
  if (token !== previous) {
    forgetBookGiftsStatus();
    clearConditionalCache();
  }
}

export function getStoredMediaToken(): string | null {
  return credentialVault().get(getServerUrl()).mediaToken ?? null;
}

export function setStoredMediaToken(token: string | null) {
  credentialVault().update(getServerUrl(), { mediaToken: token });
}

export function hasSignInAt(url: string): boolean {
  return credentialVault().has(url);
}

/** Signing out, or leaving this server, ends the sign-in at every address. */
export function forgetAllSignIns() {
  credentialVault().forgetAll();
  forgetBookGiftsStatus();
  clearConditionalCache();
}

export { ApiError };

// fetch rejects with a TypeError when the server is unreachable; anything the
// server actually answered comes back as ApiError (from this module or the
// Jellyfin client). Callers use this to tell "offline" apart from "rejected".
//
// Only the TypeErrors fetch itself raises count — every browser words them
// with one of these ("Failed to fetch", "NetworkError when attempting to
// fetch resource.", "Load failed") — so a programming error thrown while
// handling a response is not mistaken for being offline. A 502/503/504 is a
// proxy or gateway reporting that it could not reach the server, which for the
// app is the same situation as no answer at all; a plain 500 is a real answer
// and stays a rejection.
export function isNetworkError(error: unknown): boolean {
  if (error instanceof TypeError) return /fetch|network|load failed|connection/i.test(error.message);
  if (error instanceof DOMException && error.name === "AbortError") return true;
  return error instanceof ApiError && (error.status === 502 || error.status === 503 || error.status === 504);
}

// The server is up but has not published its catalogue yet: it answers
// listings with 503 and a `Retry-After` while the startup scan runs. Check
// this before `isNetworkError`, which counts every 503 as unreachable; a
// proxy's own 503 carries no `Retry-After`, so it still reads as offline.
export function isServerNotReadyError(error: unknown): error is ApiError {
  return error instanceof ApiError && error.status === 503 && error.retryAfterSeconds !== undefined;
}

// The server is up but already sending this account a catalogue (another
// device, or an overlapping refresh), so it turned this one away for now.
export function isServerBusyError(error: unknown): error is ApiError {
  return error instanceof ApiError && error.status === 429;
}

function retryAfterSeconds(response: Response): number | undefined {
  const value = response.headers.get("Retry-After");
  if (value === null) return undefined;
  const seconds = Number(value.trim());
  return Number.isFinite(seconds) && seconds >= 0 ? seconds : undefined;
}

type RequestOptions = RequestInit & {
  // Leave the session alone on a 401: the request checks a password the user
  // typed, so a wrong one is an answer to show, not a sign the session ended.
  ignoreUnauthorized?: boolean;
};

function requireOperaLibreServer() {
  if (getServerType() !== "operalibre") {
    throw new ApiError("This feature requires an OperaLibre server.", 400);
  }
}

async function request<T>(path: string, options?: RequestOptions, timeoutMs = 30_000): Promise<T> {
  requireOperaLibreServer();
  // Read together: the token is the one issued by the address it is sent to.
  return requestAt<T>(currentApiBase(), getStoredToken(), path, options, timeoutMs);
}

export function isGiftBrokerTransportSecure(): boolean {
  if (typeof window === "undefined") return false;
  return giftBrokerTransportSecure(currentApiBase(), window.location.href, window.isSecureContext === true, import.meta.env.DEV);
}

export async function getBookGiftInventory(bookId: string, signal?: AbortSignal) {
  const value = await request<unknown>(`/api/books/${encodeURIComponent(bookId)}/gift-inventory`, { signal, redirect: "error", ignoreUnauthorized: true });
  return parseGiftInventory(value, bookId);
}

export function revokePendingGift(id: string, signal: AbortSignal) {
  return request<void>(`/api/shares/sent/${encodeURIComponent(id)}`, { method: "DELETE", signal, redirect: "error", ignoreUnauthorized: true });
}

export async function createSelectedBookGift(input: SelectedGiftRequest, signal?: AbortSignal) {
  requireOperaLibreServer();
  // Bind both values before the POST. A later server switch must never send
  // this private management token or old authentication to the new server.
  const originalBase = currentApiBase(), originalToken = getStoredToken();
  // Only selection IDs and the optional note/expiry cross this boundary. Never
  // serialize a client Book, filesystem path, hash, manifest or private secret.
  const body: SelectedGiftRequest = { bookId: input.bookId, selectedAssetIds: [...input.selectedAssetIds], ...(input.personalMessage !== undefined ? { personalMessage: input.personalMessage } : {}), ...(input.expiresInSeconds !== undefined ? { expiresInSeconds: input.expiresInSeconds } : {}) };
  const gift = parseCreatedGift(await requestAt<unknown>(originalBase, originalToken, "/api/shares/selected", { method: "POST", signal, redirect: "error", ignoreUnauthorized: true, body: JSON.stringify(body) }, 120_000));
  const managementToken = gift.managementToken;
  return { ...gift, ...(managementToken ? { revoke: async (revokeSignal?: AbortSignal) => {
    await requestAt<void>(originalBase, originalToken, `/api/shares/${encodeURIComponent(managementToken)}`, { method: "DELETE", signal: revokeSignal, redirect: "error", ignoreUnauthorized: true });
  } } : {}) };
}

function requireGiftSetupTransport() {
  if (!isGiftBrokerTransportSecure()) throw new ApiError("Use a secure HTTPS page and direct HTTPS server connection for gift setup.", 400);
}

export function captureGiftOwnerSetupGuard(): () => boolean {
  const base = currentApiBase(), token = getStoredToken();
  return () => getServerType() === "operalibre" && currentApiBase() === base && getStoredToken() === token;
}

export async function getGiftOwnerConfiguration(signal?: AbortSignal) {
  requireGiftSetupTransport();
  return parseGiftOwnerConfiguration(await request<unknown>("/api/admin/shares/config", { signal, redirect: "error", ignoreUnauthorized: true }));
}

export async function saveGiftOwnerConfiguration(input: GiftOwnerConfigurationRequest, signal?: AbortSignal) {
  requireGiftSetupTransport();
  if (input.ownerControlsBroker !== true) throw new ApiError("Confirm that you control this broker before saving credentials.", 400);
  const body = giftOwnerConfigurationPayload(input);
  try {
    return parseGiftOwnerConfiguration(await request<unknown>("/api/admin/shares/config", { method: "PUT", signal, redirect: "error", ignoreUnauthorized: true, body: JSON.stringify(body) }));
  } finally { forgetBookGiftsStatus(); }
}

/** The token goes only to the owner's own server, which uses it once and does not keep it. */
export async function installGiftBrokerOnCloudflare(input: GiftCloudflareSetup, signal?: AbortSignal) {
  requireGiftSetupTransport();
  const body = { apiToken: input.apiToken, ...(input.relayOnly ? { relayOnly: true } : {}), ...(input.updateOnly ? { updateOnly: true } : {}), ...(input.accountId ? { accountId: input.accountId } : {}) };
  try {
    return parseGiftOwnerConfiguration(await request<unknown>("/api/admin/shares/config/cloudflare", { method: "POST", signal, redirect: "error", ignoreUnauthorized: true, body: JSON.stringify(body) }, 120_000));
  } finally { forgetBookGiftsStatus(); }
}

export async function deleteGiftOwnerConfiguration(signal?: AbortSignal) {
  requireGiftSetupTransport();
  try {
    await request<void>("/api/admin/shares/config", { method: "DELETE", signal, redirect: "error", ignoreUnauthorized: true });
  } finally { forgetBookGiftsStatus(); }
}

/** Asks the server to try its broker and relay now. Sends no secret from this
 * browser and creates no gift. */
export async function checkGiftConnection(signal?: AbortSignal) {
  requireGiftSetupTransport();
  return parseGiftConnectionCheck(await request<unknown>("/api/admin/shares/config/check", { method: "POST", signal, redirect: "error", ignoreUnauthorized: true }, 60_000));
}

export async function cleanupConfiguredGiftBroker(signal?: AbortSignal) {
  requireGiftSetupTransport();
  return request<{ completed: number; pending: number }>("/api/admin/shares/config/cleanup", { method: "POST", signal, redirect: "error", ignoreUnauthorized: true }, 120_000);
}

export async function recoverConfiguredGiftSenders(signal?: AbortSignal) {
  requireGiftSetupTransport();
  const result = await request<{ recovered: number; alreadyActive: number; pending: number }>("/api/admin/shares/config/recover", { method: "POST", signal, redirect: "error", ignoreUnauthorized: true }, 120_000);
  if (!result || [result.recovered, result.alreadyActive, result.pending].some(value => !Number.isSafeInteger(value) || value < 0 || value > 256)) throw new ApiError("Sender recovery could not be confirmed.", 502);
  return { recovered: result.recovered, alreadyActive: result.alreadyActive, pending: result.pending };
}

export async function abandonConfiguredGiftSenders(signal?: AbortSignal) {
  requireGiftSetupTransport();
  const result = await request<{ abandoned: number; completed: number; pending: number }>("/api/admin/shares/config/abandon", { method: "POST", signal, redirect: "error", ignoreUnauthorized: true, body: JSON.stringify({ confirmAbandon: true }) }, 120_000);
  if (!result || [result.abandoned, result.completed, result.pending].some(value => !Number.isSafeInteger(value) || value < 0 || value > 8192)) throw new ApiError("Gift abandonment could not be confirmed.", 502);
  return { abandoned: result.abandoned, completed: result.completed, pending: result.pending };
}

/** Whether the server's book gifts experiment is on, and whether this
 * account may send. A server that predates gifts answers 404, which reads as off. */
export type BookGiftsStatus = { enabled: boolean; configured: boolean; canSend: boolean };
const BOOK_GIFTS_OFF: BookGiftsStatus = { enabled: false, configured: false, canSend: false };
const bookGiftsStatusListeners = new Set<() => void>();

export function subscribeBookGiftsStatus(listener: () => void): () => void {
  bookGiftsStatusListeners.add(listener);
  return () => { bookGiftsStatusListeners.delete(listener); };
}

let bookGiftsStatus: { key: string; value: Promise<BookGiftsStatus> } | null = null;

function parseBookGiftsStatus(value: unknown): BookGiftsStatus {
  const status = value as Partial<BookGiftsStatus> | null;
  if (!status || typeof status.enabled !== "boolean" || typeof status.configured !== "boolean" || typeof status.canSend !== "boolean") throw new ApiError("Book gifts could not be checked.", 502);
  return { enabled: status.enabled, configured: status.configured, canSend: status.canSend };
}

/** Asked once per server and sign-in; saving gift settings asks again. */
export function getBookGiftsStatus(): Promise<BookGiftsStatus> {
  if (getServerType() !== "operalibre") return Promise.resolve(BOOK_GIFTS_OFF);
  const key = `${currentApiBase()}\n${getStoredToken() ?? ""}`;
  if (bookGiftsStatus?.key === key) return bookGiftsStatus.value;
  const value = request<unknown>("/api/experimental-features/book-gifts", { redirect: "error", ignoreUnauthorized: true })
    .then(parseBookGiftsStatus)
    .catch((error: unknown) => {
      // Off on an older server. Anything else may be a dropped connection, so ask again next time.
      if (!(error instanceof ApiError && error.status === 404) && bookGiftsStatus?.value === value) bookGiftsStatus = null;
      return BOOK_GIFTS_OFF;
    });
  bookGiftsStatus = { key, value };
  return value;
}

function forgetBookGiftsStatus() {
  bookGiftsStatus = null;
  void retryBookGiftsStatus();
}

/** The network can return before a pending check fails. Only a transient
 * failure clears the cache, and the first retry fills it synchronously. */
export async function retryBookGiftsStatus() {
  if (bookGiftsStatus) await bookGiftsStatus.value;
  if (bookGiftsStatus) return;
  for (const listener of bookGiftsStatusListeners) listener();
}

export async function setBookGiftsEnabled(enabled: boolean) {
  requireOperaLibreServer();
  try {
    return parseBookGiftsStatus(await request<unknown>("/api/experimental-features/book-gifts/enabled", { method: "PUT", redirect: "error", body: JSON.stringify({ enabled }) }));
  } finally { forgetBookGiftsStatus(); }
}

/** The chapter notes experiment. Administrators also see which model writes
 * the notes; a server that predates notes answers 404, which reads as off. */
export type ChapterNotesProviderKind = "anthropic" | "openAiCompatible";
export type ChapterNotesStatus = {
  enabled: boolean;
  provider?: { kind: ChapterNotesProviderKind; model: string; baseUrl: string | null; hasApiKey: boolean } | null;
  transcriptionAvailable: boolean;
  canGenerate: boolean;
};
const CHAPTER_NOTES_OFF: ChapterNotesStatus = { enabled: false, provider: null, transcriptionAvailable: false, canGenerate: false };
let chapterNotesStatus: { key: string; value: Promise<ChapterNotesStatus> } | null = null;

export function getChapterNotesStatus(): Promise<ChapterNotesStatus> {
  if (getServerType() !== "operalibre") return Promise.resolve(CHAPTER_NOTES_OFF);
  const key = `${currentApiBase()}\n${getStoredToken() ?? ""}`;
  if (chapterNotesStatus?.key === key) return chapterNotesStatus.value;
  const value = request<ChapterNotesStatus>("/api/experimental-features/chapter-notes", { ignoreUnauthorized: true })
    .catch((error: unknown) => {
      if (!(error instanceof ApiError && error.status === 404) && chapterNotesStatus?.value === value) chapterNotesStatus = null;
      return CHAPTER_NOTES_OFF;
    });
  chapterNotesStatus = { key, value };
  return value;
}

export type ChapterNotesScheduleRule = {
  enabled: boolean;
  localTime: string;
  timeZone: string;
  booksPerRun: number;
};

export type ChapterNotesSchedule = ChapterNotesScheduleRule & {
  nextRunAt: number | null;
  lastQueued: number | null;
  lastError: string | null;
};

const CHAPTER_NOTES_SCHEDULE = "/api/experimental-features/chapter-notes/schedule";

export function getChapterNotesSchedule(signal?: AbortSignal) {
  return request<ChapterNotesSchedule>(CHAPTER_NOTES_SCHEDULE, { signal });
}

export function setChapterNotesSchedule(rule: ChapterNotesScheduleRule) {
  const { enabled, localTime, timeZone, booksPerRun } = rule;
  return request<ChapterNotesSchedule>(CHAPTER_NOTES_SCHEDULE, {
    method: "PUT",
    body: JSON.stringify({ enabled, localTime, timeZone, booksPerRun })
  });
}

/** One book in Administration's list of which books have chapter notes. */
export type ChapterNotesBook = Readonly<{
  id: string;
  title: string;
  author: string | null;
  total: number;
  written: number;
  /** Chapters whose text is saved, with or without notes. */
  saved: number;
  /** First and last index of each run of chapters without notes. */
  missing: readonly (readonly [number, number])[];
  /** Whether the server has the book's text or can transcribe it. */
  canMake: boolean;
  generation: BookChapterNotes["generation"];
}>;

export function getChapterNotesBooks(signal?: AbortSignal) {
  return requestConditional<{ books: readonly ChapterNotesBook[] }>("/api/experimental-features/chapter-notes/books", { signal });
}

export async function setChapterNotesEnabled(enabled: boolean) {
  requireOperaLibreServer();
  chapterNotesStatus = null;
  return request<ChapterNotesStatus>("/api/experimental-features/chapter-notes/enabled", { method: "PUT", body: JSON.stringify({ enabled }) });
}

/** Leave `apiKey` out to keep the saved key; an empty string removes it. */
export async function setChapterNotesProvider(provider: { kind: ChapterNotesProviderKind; model?: string; baseUrl?: string; apiKey?: string }) {
  requireOperaLibreServer();
  chapterNotesStatus = null;
  return request<ChapterNotesStatus>("/api/experimental-features/chapter-notes/provider", { method: "PUT", body: JSON.stringify(provider) });
}

export async function removeChapterNotesProvider() {
  requireOperaLibreServer();
  chapterNotesStatus = null;
  return request<ChapterNotesStatus>("/api/experimental-features/chapter-notes/provider", { method: "DELETE" });
}

export type ChapterNote = Readonly<{
  index: number;
  title: string;
  startSeconds: number;
  endSeconds: number | null;
  source: "ebook" | "transcript";
  charactersOfText: number;
  synopsis?: string;
  summary?: string;
  people?: readonly string[];
  terms?: readonly string[];
  /** What the chapter's words mean when they first come up, and once it is over. */
  dictionary?: readonly Readonly<{ name: string; person: boolean; intro: string; known: string }>[];
  model?: string;
  textTruncated?: boolean;
}>;
export type BookChapterNotes = Readonly<{
  bookId: string;
  chapters: readonly ChapterNote[];
  updatedAt: string | null;
  generation: Readonly<{ state: "running" | "partial" | "failed"; step: string; completed: number; total: number; error?: string }> | null;
}>;

const chapterNotesRoute = (bookId: string) => `/api/books/${encodeURIComponent(bookId)}/chapter-notes`;

export async function getBookChapterNotes(bookId: string, signal?: AbortSignal) {
  // The panel schedules its next poll even when a 304 returns the same snapshot.
  return requestConditional<BookChapterNotes>(chapterNotesRoute(bookId), { signal });
}

export async function generateBookChapterNotes(bookId: string, mode: "missing" | "regenerate") {
  return request<BookChapterNotes>(`${chapterNotesRoute(bookId)}/${mode}`, { method: "POST", body: "{}" });
}

export async function deleteBookChapterNotes(bookId: string) {
  await request<void>(chapterNotesRoute(bookId), { method: "DELETE" });
}

const conditionalCaches = new ConditionalCaches();
let conditionalCacheGeneration = 0;

function conditionalScope(base: string, token: string | null): string {
  return `${base}\n${token ?? ""}`;
}

export function clearConditionalCache() {
  conditionalCacheGeneration += 1;
  conditionalCaches.clear();
  ratingsSeen.clear();
  // Signing out may also have cleared the kept answers, so look at storage again.
  snapshotsRead.clear();
  keptSnapshotEtags.clear();
}

export function getCachedBooksEtag(): string | null {
  if (getServerType() !== "operalibre") return null;
  return conditionalCaches.for("/api/books").get<Book[]>(
    conditionalScope(currentApiBase(), getStoredToken()),
    "/api/books"
  )?.etag ?? null;
}

export function seedBooksEtagCache(books: Book[], etag: string | null) {
  if (getServerType() !== "operalibre" || !etag || !books.length) return;
  conditionalCaches.for("/api/books").seed(
    conditionalScope(currentApiBase(), getStoredToken()),
    "/api/books",
    etag,
    books
  );
}

const syncMapRoute = (bookId: string) => `/api/books/${encodeURIComponent(bookId)}/sync`;

/** The ETag of the map last fetched for a book in this run, if the server sent one. */
export function getCachedSyncMapEtag(bookId: string): string | null {
  if (getServerType() !== "operalibre") return null;
  const path = syncMapRoute(bookId);
  return conditionalCaches.for(path).get<SyncMap>(conditionalScope(currentApiBase(), getStoredToken()), path)?.etag ?? null;
}

/**
 * Seed the conditional cache with the map stored beside a downloaded book, so
 * the first check of a launch is a conditional request rather than a full
 * download. A map already fetched in this run wins.
 */
export function seedSyncMapEtagCache(bookId: string, map: SyncMap, etag: string | null) {
  if (getServerType() !== "operalibre" || !etag) return;
  const path = syncMapRoute(bookId);
  conditionalCaches.for(path).seed(conditionalScope(currentApiBase(), getStoredToken()), path, etag, map);
}

let responseSnapshots: ResponseSnapshotStore | null = null;
// Kept answers already read from storage this run, and what storage holds for
// each as far as this run knows (see keepSnapshot). Storage is read once per
// answer: after that the memory cache has the copy, or there was none.
const snapshotsRead = new Set<string>();
const keptSnapshotEtags = new Map<string, string | null>();

/** Where answers worth keeping across launches are stored (responseSnapshots.ts). */
export function setResponseSnapshotStore(store: ResponseSnapshotStore | null) {
  responseSnapshots = store;
}

/** A separate copy of a JSON value, so no caller can change the cached one. */
function copyJson<T>(value: T): T {
  return typeof structuredClone === "function" ? structuredClone(value) : JSON.parse(JSON.stringify(value)) as T;
}

/**
 * A GET that sends the ETag of the last answer it cached and reuses that
 * answer when the server replies 304. A server that sends no ETag is asked
 * plainly every time, exactly as `request` would.
 *
 * With `copies`, every call hands back its own object, as `request` does. A
 * screen that polls until the answer changes, or keeps what it was given and
 * edits it, then behaves as it did before; the cache saves the download, not
 * the object. Without it, a 304 returns the very object from before, which
 * lets the large listings skip re-rendering what has not changed.
 */
async function requestConditional<T>(
  path: string,
  options?: RequestOptions,
  timeoutMs = 30_000,
  copies = false,
  timeoutMode: TimeoutMode = "deadline"
): Promise<T> {
  requireOperaLibreServer();
  const base = currentApiBase();
  const token = getStoredToken();
  const scope = conditionalScope(base, token);
  const conditionalCache = conditionalCaches.for(path);
  const generation = conditionalCacheGeneration;
  let cached = conditionalCache.get<T>(scope, path);
  const snapshots = responseSnapshots;
  const snapshotKey = snapshots?.keyFor(path) ?? null;
  if (!cached && snapshots && snapshotKey && !snapshotsRead.has(snapshotKey)) {
    snapshotsRead.add(snapshotKey);
    const kept = await loadSnapshot(snapshots, snapshotKey);
    if (generation === conditionalCacheGeneration) {
      if (kept !== undefined) keptSnapshotEtags.set(snapshotKey, kept?.etag ?? null);
      if (kept) {
        conditionalCache.seed(scope, path, kept.etag, kept.value);
        cached = conditionalCache.get<T>(scope, path);
      }
    }
  }
  const { ignoreUnauthorized = false, ...init } = options ?? {};
  const headers = new Headers(init?.headers);
  if (token) {
    headers.set("Authorization", `Bearer ${token}`);
  }
  if (cached) {
    headers.set("If-None-Match", cached.etag);
  }

  return fetchWithTimeout(`${base}${path}`, {
    ...init,
    headers,
    cache: init?.cache ?? "no-store",
    credentials: usesNativeCredentialStorage() ? "omit" : "include"
  }, async (response) => {
    if (response.status === 401 && generation === conditionalCacheGeneration) {
      clearConditionalCache();
      if (unauthorizedHandler && !ignoreUnauthorized) {
        unauthorizedHandler();
      }
    }

    if (response.status === 304 && cached) {
      return copies ? copyJson(cached.value) : cached.value;
    }

    if (!response.ok) {
      let message = `Request failed: ${response.status}`;
      try {
        const body = await response.json();
        if (body && typeof body.message === "string") {
          message = body.message;
        }
      } catch {
        // ignore
      }
      throw new ApiError(message, response.status, retryAfterSeconds(response));
    }

    if (response.status === 204) {
      if (generation === conditionalCacheGeneration) conditionalCache.delete(scope, path);
      return undefined as T;
    }

    const data = await response.json() as T;
    if (generation !== conditionalCacheGeneration) return data;
    const etag = response.headers.get("ETag");
    if (etag) {
      conditionalCache.set(scope, path, etag, copies ? copyJson(data) : data);
    } else {
      conditionalCache.delete(scope, path);
    }
    if (snapshots && snapshotKey && snapshots.keyFor(path) === snapshotKey) {
      void keepSnapshot(snapshots, snapshotKey, etag, data, keptSnapshotEtags.get(snapshotKey)).then((kept) => {
        if (generation !== conditionalCacheGeneration) return;
        if (kept === undefined) keptSnapshotEtags.delete(snapshotKey);
        else keptSnapshotEtags.set(snapshotKey, kept);
      });
    }
    return data;
  }, timeoutMs, timeoutMode);
}

async function requestAt<T>(
  base: string,
  token: string | null,
  path: string,
  options?: RequestOptions,
  timeoutMs = 30_000
): Promise<T> {
  const { ignoreUnauthorized = false, ...init } = options ?? {};
  const headers = new Headers(init?.headers);
  if (!headers.has("Content-Type") && init?.body && !(init.body instanceof FormData)) {
    headers.set("Content-Type", "application/json");
  }
  if (token) {
    headers.set("Authorization", `Bearer ${token}`);
  }

  return fetchWithTimeout(`${base}${path}`, {
    ...init,
    headers,
    // API JSON represents live playback, job, and library state. WebKit may
    // otherwise reuse an earlier GET while a background operation is settling.
    cache: init?.cache ?? "no-store",
    // Native clients authenticate with the persisted bearer token. Omitting
    // cookies prevents an old WebKit cookie from turning a native mutation
    // into a cookie-authenticated CSRF request after an app upgrade.
    credentials: usesNativeCredentialStorage() ? "omit" : "include"
  }, async (response) => {
    if (response.status === 401 && unauthorizedHandler && !ignoreUnauthorized) {
      unauthorizedHandler();
    }

    if (!response.ok) {
      let message = `Request failed: ${response.status}`;
      try {
        const body = await response.json();
        if (body && typeof body.message === "string") {
          message = body.message;
        }
      } catch {
        // ignore
      }
      throw new ApiError(message, response.status, retryAfterSeconds(response));
    }

    if (response.status === 204) {
      return undefined as T;
    }

    return await response.json() as T;
  }, timeoutMs);
}

export async function getAuthStatus() {
  if (isDemoMode()) return { setupRequired: false, user: DEMO_USER, mediaToken: null };
  if (getServerType() === "jellyfin") {
    const token = getStoredToken();
    if (!token) {
      return { setupRequired: false, user: null, mediaToken: null };
    }
    try {
      return {
        setupRequired: false,
        user: await getJellyfinUser(currentApiBase(), token),
        mediaToken: token
      };
    } catch (error) {
      // Only a rejected credential means "not signed in". Anything else — the
      // server unreachable, or answering with a 5xx — is rethrown so the caller
      // keeps the token and falls back to the cached offline session.
      if (error instanceof ApiError && (error.status === 401 || error.status === 403)) {
        return { setupRequired: false, user: null, mediaToken: null };
      }
      throw error;
    }
  }
  return request<AuthStatus>("/api/auth/status", undefined, STARTUP_TIMEOUT_MS);
}

export async function setupAdmin(username: string, password: string, setupToken?: string) {
  return request<LoginResponse>("/api/auth/setup", {
    method: "POST",
    body: JSON.stringify({ username, password, setupToken })
  });
}

export async function login(username: string, password: string) {
  clearConditionalCache();
  return currentBackend().login(username, password);
}

export async function logout() {
  clearConditionalCache();
  if (isDemoMode()) return { ok: true };
  return currentBackend().logout();
}

export async function getMe() {
  if (isDemoMode()) return DEMO_USER;
  return currentBackend().user();
}

export async function getProfileStats(): Promise<ProfileStats> {
  if (isDemoMode()) return getDemoProfileStats();
  // Streaks and the calendar are drawn against the reader's own days, so the
  // server needs to know which day "today" is here rather than in UTC.
  const stats = await requestConditional<unknown>(`/api/profile/stats?tzOffsetMinutes=${tzOffsetMinutes()}`, undefined, undefined, true);
  if (!isProfileStats(stats)) throw new ApiError("The server returned incomplete reading statistics.", 502);
  return stats;
}

/** This reader's year in review. Older servers answer 404. */
export async function getWrapped(year?: number) {
  const query = new URLSearchParams({ tzOffsetMinutes: String(tzOffsetMinutes()) });
  if (year) query.set("year", String(year));
  return request<WrappedSummary>(`/api/profile/wrapped?${query}`);
}

export async function getUpdateStatus(timeoutMs = 30_000, refresh = false) {
  return request<UpdateStatus>(`/api/update${refresh ? "?refresh=true" : ""}`, undefined, timeoutMs);
}

export async function getUpdateChannel(timeoutMs = 30_000) {
  return request<{ channel: UpdateChannel; currentVersion: string }>("/api/update/channel", undefined, timeoutMs);
}

export async function setUpdateChannel(channel: UpdateChannel) {
  return request<{ channel: UpdateChannel }>("/api/update/channel", {
    method: "PUT", body: JSON.stringify({ channel })
  });
}

export async function installServerUpdate(channel?: UpdateChannel, version?: string) {
  return request<UpdateInstallStarted>("/api/update/install", {
    method: "POST", body: JSON.stringify({ channel, version })
  }, 10 * 60_000);
}

export async function getFrontendUpdateStatus(
  timeoutMs = 30_000,
  refresh = false,
  currentVersion?: string
) {
  const query = new URLSearchParams();
  if (refresh) query.set("refresh", "true");
  if (currentVersion) query.set("currentVersion", currentVersion);
  return request<FrontendUpdateStatus>(
    `/api/frontend-update${query.size ? `?${query.toString()}` : ""}`,
    undefined,
    timeoutMs
  );
}

export async function installFrontendUpdate() {
  return request<UpdateInstallStarted>(
    "/api/frontend-update/install",
    { method: "POST" },
    10 * 60_000
  );
}

export async function getSyncAddonStatus(refresh = false) {
  return request<SyncAddonStatus>(
    `/api/experimental-features/readalong-sync${refresh ? "?refresh=true" : ""}`
  );
}

export async function installSyncAddon() {
  return request<SyncAddonStatus>(
    "/api/experimental-features/readalong-sync/install",
    { method: "POST" },
    10 * 60_000
  );
}

export async function setSyncAddonEnabled(enabled: boolean) {
  return request<SyncAddonStatus>(
    "/api/experimental-features/readalong-sync/enabled",
    { method: "PUT", body: JSON.stringify({ enabled }) }
  );
}

export type CloudRecognitionStatus = {
  enabled: boolean;
};

const CLOUD_RECOGNITION = "/api/experimental-features/readalong-sync/cloud-recognition";

export async function getCloudRecognitionStatus() {
  return request<CloudRecognitionStatus>(CLOUD_RECOGNITION);
}

/** Sends follow-along recognition audio to OpenAI with the owner's key. */
export async function enableCloudRecognition(apiKey: string) {
  return request<CloudRecognitionStatus>(CLOUD_RECOGNITION, {
    method: "PUT",
    body: JSON.stringify({ apiKey, acknowledgePrivacy: true })
  });
}

export async function disableCloudRecognition() {
  return request<CloudRecognitionStatus>(CLOUD_RECOGNITION, { method: "DELETE" });
}

export type RecognitionGpuStatus = {
  /** Whether this server has a graphics card the add-on could use. */
  supported: boolean;
  enabled: boolean;
};

const RECOGNITION_GPU = "/api/experimental-features/readalong-sync/gpu";

export async function getRecognitionGpuStatus() {
  return request<RecognitionGpuStatus>(RECOGNITION_GPU);
}

export async function setRecognitionGpu(enabled: boolean) {
  return request<RecognitionGpuStatus>(RECOGNITION_GPU, { method: "PUT", body: JSON.stringify({ enabled }) });
}

export type QuickAlignmentStatus = {
  /** Whether the installed add-on can do it. */
  supported: boolean;
  enabled: boolean;
};

const QUICK_ALIGNMENT = "/api/experimental-features/readalong-sync/quick";

export async function getQuickAlignmentStatus() {
  return request<QuickAlignmentStatus>(QUICK_ALIGNMENT);
}

export async function setQuickAlignment(enabled: boolean) {
  return request<QuickAlignmentStatus>(QUICK_ALIGNMENT, { method: "PUT", body: JSON.stringify({ enabled }) });
}

export async function removeSyncAddon() {
  return request<SyncAddonStatus>(
    "/api/experimental-features/readalong-sync",
    { method: "DELETE" }
  );
}

type ServerRestoreResult = {
  restoredAt: string;
  safetyBackup: string;
  accounts: number;
  progressRecords: number;
  readingSessions: number;
  completions: number;
  sessionRetained: boolean;
  warning?: string;
};

function authenticatedHeaders(headers?: HeadersInit) {
  const result = new Headers(headers);
  const token = getStoredToken();
  if (token) result.set("Authorization", `Bearer ${token}`);
  return result;
}

export async function downloadServerBackup(): Promise<{ blob: Blob; filename: string }> {
  requireOperaLibreServer();
  return fetchWithTimeout(`${currentApiBase()}/api/admin/backup`, {
    headers: authenticatedHeaders(),
    cache: "no-store",
    credentials: usesNativeCredentialStorage() ? "omit" : "include"
  }, async (response) => {
    if (!response.ok) {
      let message = `Backup export failed: ${response.status}`;
      try {
        const body = await response.json();
        if (typeof body?.message === "string") message = body.message;
      } catch {
        // Keep the HTTP fallback when the server did not return JSON.
      }
      throw new ApiError(message, response.status);
    }
    const disposition = response.headers.get("Content-Disposition") ?? "";
    const filename = disposition.match(/filename="([^"]+)"/)?.[1]
      ?? `operalibre-backup-${Date.now()}.json`;
    return { blob: await response.blob(), filename };
  }, 5 * 60_000, "idle");
}

export async function restoreServerBackup(file: File): Promise<ServerRestoreResult> {
  requireOperaLibreServer();
  return fetchWithTimeout(`${currentApiBase()}/api/admin/backup`, {
    method: "POST",
    headers: authenticatedHeaders({ "Content-Type": "application/json" }),
    body: file,
    cache: "no-store",
    credentials: usesNativeCredentialStorage() ? "omit" : "include"
  }, async (response) => {
    if (response.status === 401 && unauthorizedHandler) unauthorizedHandler();
    if (!response.ok) {
      let message = `Backup restore failed: ${response.status}`;
      try {
        const body = await response.json();
        if (typeof body?.message === "string") message = body.message;
      } catch {
        // Keep the HTTP fallback when the server did not return JSON.
      }
      throw new ApiError(message, response.status);
    }
    return await response.json() as ServerRestoreResult;
  }, 5 * 60_000);
}

export async function listUsers() {
  return request<AuthUser[]>("/api/users");
}

export async function createUser(
  username: string,
  password: string,
  isAdmin: boolean,
  allowedBookIds: string[] | null = null,
  isOwner = false,
  libationAccess: LibationAccess = isAdmin ? "direct" : "approval",
  canApproveLibationRequests = false
) {
  return request<AuthUser>("/api/users", {
    method: "POST",
    body: JSON.stringify({
      username,
      password,
      isAdmin,
      isOwner,
      allowedBookIds,
      libationAccess,
      canApproveLibationRequests
    })
  });
}

export async function updateUserRole(userId: string, isAdmin: boolean, isOwner: boolean) {
  return request<AuthUser>(`/api/users/${encodeURIComponent(userId)}/role`, {
    method: "PUT",
    body: JSON.stringify({ isAdmin, isOwner })
  });
}

export async function updateUserLibationApproval(
  userId: string,
  canApproveLibationRequests: boolean
) {
  return request<AuthUser>(`/api/users/${encodeURIComponent(userId)}/libation-approval`, {
    method: "PUT",
    body: JSON.stringify({ canApproveLibationRequests })
  });
}

export async function updateUserBookAccess(userId: string, allowedBookIds: string[] | null) {
  return request<AuthUser>(`/api/users/${encodeURIComponent(userId)}/book-access`, {
    method: "PUT",
    body: JSON.stringify({ allowedBookIds })
  });
}

/**
 * Sharing is reciprocal on the server: turning it off both hides this account
 * from other listeners and hides theirs from this one, so the library must be
 * refetched after a change.
 */
export async function updateProgressSharing(
  shareProgress: boolean,
  finishes?: { announceFinishes?: boolean; notifyFinishes?: boolean }
) {
  return request<AuthUser>("/api/me/progress-sharing", {
    method: "PUT",
    body: JSON.stringify({ shareProgress, ...finishes })
  });
}

export type AgentScope = "library" | "progress" | "history" | "text" | "getBooks";

export type AgentToken = {
  id: string;
  name: string;
  scopes: AgentScope[];
  createdAt: string;
  lastUsedAt: string | null;
};

/** The listener's own connected AI agents. Never includes a secret. */
export async function listAgentTokens() {
  return request<AgentToken[]>("/api/me/agent-tokens");
}

/** The returned `token` is shown this once; the server keeps only a digest. */
export async function createAgentToken(name: string, scopes: AgentScope[]) {
  return request<{ token: string; agentToken: AgentToken }>("/api/me/agent-tokens", {
    method: "POST",
    body: JSON.stringify({ name, scopes })
  });
}

export async function revokeAgentToken(id: string) {
  await request<void>(`/api/me/agent-tokens/${encodeURIComponent(id)}`, { method: "DELETE" });
}

/** The AI assistants experiment as administrators see it: counts, never who. */
export type AgentAccessStatus = { enabled: boolean; assistants: number; listeners: number };

export async function getAgentAccessStatus() {
  return request<AgentAccessStatus>("/api/experimental-features/agent-access");
}

export async function setAgentAccessEnabled(enabled: boolean) {
  return request<AgentAccessStatus>(
    "/api/experimental-features/agent-access/enabled",
    { method: "PUT", body: JSON.stringify({ enabled }) }
  );
}

/** Where an AI agent connects: this server's MCP endpoint, as this device reaches it. */
export function agentEndpointUrl() {
  const base = currentApiBase() || (typeof window === "undefined" ? "" : window.location.origin);
  return `${base.replace(/\/+$/, "")}/api/agent/mcp`;
}

/** `null` goes back to the account's initial. */
export async function updateAvatar(avatar: string | null) {
  return request<AuthUser>("/api/me/avatar", {
    method: "PUT",
    body: JSON.stringify({ avatar })
  });
}

/**
 * The shared "who finished what" feed.
 *
 * Backends with no such notion — Jellyfin, demo mode, a device-only library,
 * an OperaLibre server released before the feed — answer with an empty one
 * rather than an error, so the bell simply never appears.
 */
export async function getFinishFeed(): Promise<FinishFeed> {
  if (isDemoMode() || isLocalMode() || getServerType() === "jellyfin") {
    return EMPTY_FINISH_FEED;
  }
  try {
    return await requestConditional<FinishFeed>("/api/activity/finishes");
  } catch (error) {
    if (error instanceof ApiError && error.status === 404) return EMPTY_FINISH_FEED;
    throw error;
  }
}

export async function markFinishFeedSeen(eventId: string): Promise<FinishFeed> {
  if (isDemoMode() || isLocalMode() || getServerType() === "jellyfin") {
    return EMPTY_FINISH_FEED;
  }
  try {
    return await request<FinishFeed>("/api/activity/finishes/seen", {
      method: "POST",
      body: JSON.stringify({ eventId })
    });
  } catch (error) {
    if (error instanceof ApiError && error.status === 404) return EMPTY_FINISH_FEED;
    throw error;
  }
}

const EMPTY_FINISH_FEED: FinishFeed = { entries: [], unseenCount: 0, latestId: null };

export async function updateUserLibationAccess(userId: string, libationAccess: LibationAccess) {
  return request<AuthUser>(`/api/users/${encodeURIComponent(userId)}/libation-access`, {
    method: "PUT",
    body: JSON.stringify({ libationAccess })
  });
}

export async function deleteUser(userId: string) {
  return request<{ ok: boolean }>(`/api/users/${encodeURIComponent(userId)}`, {
    method: "DELETE"
  });
}

export async function changePassword(
  userId: string,
  newPassword: string,
  currentPassword?: string
) {
  return request<{ ok: boolean }>(`/api/users/${encodeURIComponent(userId)}/password`, {
    method: "POST",
    body: JSON.stringify({ newPassword, currentPassword }),
    // A 401 here means the typed current password was wrong, not that the
    // session expired.
    ignoreUnauthorized: currentPassword !== undefined
  });
}

export async function getBooks() {
  if (isDemoMode()) return getDemoBooks();
  return currentBackend().books();
}

export async function updateBookMetadata(bookId: string, metadata: BookMetadataUpdate) {
  return request<Book>(`/api/books/${encodeURIComponent(bookId)}/metadata`, {
    method: "PUT",
    body: JSON.stringify(metadata)
  });
}

export async function setBookCompletion(
  book: Book,
  finished: boolean,
  finalProgress?: Pick<Progress, "trackId" | "positionSeconds" | "bookPositionSeconds" | "durationSeconds">
): Promise<BookProgress> {
  if (isDemoMode()) {
    return setDemoBookCompletion(book, finished, finalProgress);
  }
  return currentBackend().completion(book, finished, finalProgress);
}

/**
 * Persist the listener's gain for one book so every device they sign in from
 * plays it at the corrected level. Backends without the endpoint — Jellyfin,
 * demo mode, device-only books, older OperaLibre servers — keep the setting in
 * the caller's local mirror instead of failing the adjustment.
 */
export async function setBookVolume(bookId: string, volumeGain: number): Promise<boolean> {
  if (isDemoMode() || isLocalMode() || getServerType() === "jellyfin") {
    return false;
  }
  try {
    await request<Book>(`/api/books/${encodeURIComponent(bookId)}/volume`, {
      method: "PUT",
      body: JSON.stringify({ volumeGain })
    });
    return true;
  } catch (error) {
    // A server that predates per-book volume answers 404. The local mirror has
    // already applied the change, so this is not worth surfacing as an error.
    if (error instanceof ApiError && error.status === 404) return false;
    throw error;
  }
}

export type ClipList = { clips: Clip[]; canExportAudio: boolean };

/** A book's clips, or null from a server released before clips existed. */
export async function listClips(bookId: string): Promise<ClipList | null> {
  try {
    const list = await requestConditional<ClipList | null>(`/api/books/${encodeURIComponent(bookId)}/clips`, undefined, undefined, true);
    // Anything without a clip list, such as a fallback route answering for an
    // older server, means this server has no clips.
    return Array.isArray(list?.clips) ? list : null;
  } catch (error) {
    if (isMissingRoute(error)) return null;
    throw error;
  }
}

type ClipFields = Pick<Clip, "id" | "bookId" | "startSeconds" | "endSeconds" | "title" | "note">;

function clipBody({ id, startSeconds, endSeconds, title, note }: ClipFields) {
  return JSON.stringify({ id, startSeconds, endSeconds, title, note });
}

/** Safe to repeat: the server keeps one clip per id. */
export async function saveClip(clip: ClipFields, signal?: AbortSignal) {
  return request<Clip>(`/api/books/${encodeURIComponent(clip.bookId)}/clips`, {
    method: "POST",
    signal,
    body: clipBody(clip)
  });
}

export async function updateClip(clip: ClipFields, signal?: AbortSignal) {
  return request<Clip>(`/api/books/${encodeURIComponent(clip.bookId)}/clips/${encodeURIComponent(clip.id)}`, {
    method: "PUT",
    signal,
    body: clipBody(clip)
  });
}

export async function deleteClip(clip: Pick<Clip, "id" | "bookId">, signal?: AbortSignal) {
  return request<void>(`/api/books/${encodeURIComponent(clip.bookId)}/clips/${encodeURIComponent(clip.id)}`, {
    method: "DELETE",
    signal
  });
}

/** A book's highlights, or null when the server is too old to keep them. */
export async function listHighlights(bookId: string, signal?: AbortSignal): Promise<Highlight[] | null> {
  try {
    const list = await requestConditional<{ highlights: Highlight[] } | null>(`/api/books/${encodeURIComponent(bookId)}/highlights`, { signal }, undefined, true);
    return Array.isArray(list?.highlights) ? list.highlights : null;
  } catch (error) {
    if (isMissingRoute(error)) return null;
    throw error;
  }
}

function highlightRoute({ bookId, id }: Pick<Highlight, "bookId" | "id">) {
  return `/api/books/${encodeURIComponent(bookId)}/highlights/${encodeURIComponent(id)}`;
}

/**
 * Creates or replaces the highlight with this id, so it is safe to repeat.
 * Returns what the server keeps: a later change from another device wins.
 */
export async function saveHighlight(highlight: Highlight, signal?: AbortSignal) {
  const { companionId, cfi, text, chapter, note, updatedAt: editedAt } = highlight;
  return request<Highlight>(highlightRoute(highlight), {
    method: "PUT",
    signal,
    body: JSON.stringify({ companionId, cfi, text, chapter, note, editedAt })
  });
}

export async function deleteHighlight(highlight: Pick<Highlight, "bookId" | "id" | "updatedAt">, signal?: AbortSignal) {
  return request<void>(`${highlightRoute(highlight)}?editedAt=${encodeURIComponent(highlight.updatedAt)}`, { method: "DELETE", signal });
}

/** The clip cut into an audio file. The server encodes it on request. */
export async function downloadClipAudio(clip: Pick<Clip, "id" | "bookId">): Promise<Blob> {
  const path = `/api/books/${encodeURIComponent(clip.bookId)}/clips/${encodeURIComponent(clip.id)}/audio`;
  return fetchWithTimeout(`${currentApiBase()}${path}`, {
    headers: authenticatedHeaders(),
    cache: "no-store",
    credentials: usesNativeCredentialStorage() ? "omit" : "include"
  }, async (response) => {
    if (!response.ok) {
      let message = `Could not prepare the clip: ${response.status}`;
      try {
        const body = await response.json();
        if (typeof body?.message === "string") message = body.message;
      } catch {
        // Keep the HTTP fallback when the server did not return JSON.
      }
      throw new ApiError(message, response.status);
    }
    return response.blob();
  }, 120_000);
}

/**
 * Switch the server's suggested gain on or off for one book. Turning it on
 * also clears the listener's own level for the book. Returns the updated book,
 * or null on backends with no loudness analysis.
 */
export async function setBookAutoVolume(bookId: string, enabled: boolean): Promise<Book | null> {
  if (isDemoMode() || isLocalMode() || getServerType() === "jellyfin") {
    return null;
  }
  return request<Book>(`/api/books/${encodeURIComponent(bookId)}/auto-volume`, {
    method: "PUT",
    body: JSON.stringify({ enabled })
  });
}

export async function rescanLibrary() {
  if (getServerType() === "jellyfin") {
    return getBooks();
  }
  // The server reads every audio file again before it answers.
  return request<Book[]>("/api/library/rescan", { method: "POST" }, 10 * 60_000);
}

/** An upload in flight would be cut off by a reload onto a new frontend build. */
async function whileUploading<T>(upload: () => Promise<T>): Promise<T> {
  const release = holdStaleBuildReload();
  try {
    return await upload();
  } finally {
    release();
  }
}

export async function uploadAudiobook(bookName: string, files: File[]) {
  const body = new FormData();
  body.append("bookName", bookName);
  files.forEach((file) => body.append("files", file, file.name));
  return whileUploading(() => request<Book[]>(
    "/api/library/upload",
    { method: "POST", body },
    24 * 60 * 60 * 1_000
  ));
}

export async function uploadBookCover(bookId: string, file: File) {
  const body = new FormData();
  body.append("file", file, file.name);
  return whileUploading(() => request<Book>(`/api/books/${encodeURIComponent(bookId)}/cover`, { method: "POST", body }));
}

export async function removeBookCover(bookId: string) {
  return request<Book>(`/api/books/${encodeURIComponent(bookId)}/cover`, { method: "DELETE" });
}

export async function uploadEbook(bookId: string, file: File) {
  const body = new FormData();
  body.append("file", file, file.name);
  return whileUploading(() => request<Book[]>(
    `/api/books/${encodeURIComponent(bookId)}/ebook`,
    { method: "POST", body },
    24 * 60 * 60 * 1_000
  ));
}

/**
 * `timeoutMs` caps the fetch and aborts it — a startup read that can fall
 * back to a local copy should neither wait the client's default 30 s nor
 * leave the request running once it has given up on it.
 */
export async function getProgress(bookId: string, timeoutMs?: number) {
  if (isDemoMode()) return getDemoProgress(bookId);
  return currentBackend().progress(bookId, timeoutMs);
}

/** Foreground adoption must read the backend now, not its library cache. */
export async function getFreshProgress(book: Book, timeoutMs?: number) {
  if (isDemoMode()) return getDemoProgress(book.id);
  return currentBackend().freshProgress(book, timeoutMs);
}

export async function saveProgress(bookId: string, progress: ProgressWrite, options?: ProgressWriteOptions) {
  if (isDemoMode()) return saveDemoProgress(bookId, progress);
  return currentBackend().saveProgress(bookId, progress, options);
}

// The native shells reach the server cross-origin, behind a CORS preflight,
// and keepalive with a preflight is not dependable in every WebView, so only
// a same-origin page asks for it. A closing browser tab is the case it fixes.
function apiIsSameOrigin(): boolean {
  if (typeof window === "undefined") return false;
  try {
    const base = currentApiBase() || window.location.origin;
    return new URL(base, window.location.href).origin === window.location.origin;
  } catch {
    return false;
  }
}

/** What this app calls itself in the reading log: ios, android or web. */
function listeningClientName(): string {
  const platform = Capacitor.getPlatform();
  return platform === "ios" || platform === "android" ? platform : "web";
}

export type { BookRating };

/** Ratings seen or saved in this run, by account and book. */
const ratingsSeen = new Map<string, BookRating | null>();
/** Servers that gave no answer when last asked, or no way to save, perhaps too old for ratings. */
const serversWithoutRatings = new Set<string>();

const ratingKey = (bookId: string) => `${conditionalScope(currentApiBase(), getStoredToken())}\n${bookId}`;

/** What to show before the server answers: the last rating seen, if any, and whether to show the row at all. */
export function expectedBookRating(bookId: string): { rating: BookRating | null; available: boolean } {
  return { rating: ratingsSeen.get(ratingKey(bookId)) ?? null, available: !serversWithoutRatings.has(currentApiBase()) };
}

/** The listener's rating of a book. */
export async function getBookRating(bookId: string, signal?: AbortSignal) {
  const base = currentApiBase();
  const key = ratingKey(bookId);
  try {
    const body = await requestConditional<{ rating: BookRating | null }>(`/api/books/${encodeURIComponent(bookId)}/rating`, { signal }, undefined, true);
    const rating = body.rating ?? null;
    serversWithoutRatings.delete(base);
    if (!signal?.aborted) ratingsSeen.set(key, rating);
    return rating;
  } catch (error) {
    if (!signal?.aborted) serversWithoutRatings.add(base);
    throw error;
  }
}

export async function setBookRating(bookId: string, rating: BookRating | null) {
  const base = currentApiBase();
  const key = ratingKey(bookId);
  try {
    const body = await request<{ rating: BookRating | null }>(`/api/books/${encodeURIComponent(bookId)}/rating`, {
      method: "PUT",
      body: JSON.stringify({ rating })
    });
    ratingsSeen.set(key, rating);
    return body.rating ?? null;
  } catch (error) {
    if (isMissingRoute(error)) serversWithoutRatings.add(base);
    throw error;
  }
}

export async function postListeningEvent(bookId: string, event: ListeningEvent, keepalive = false) {
  await request<void>("/api/me/listening-events", {
    method: "POST",
    keepalive: keepalive && apiIsSameOrigin(),
    body: JSON.stringify({ bookId, tzOffsetMinutes: tzOffsetMinutes(), ...event })
  }, 10_000);
}

async function saveOperaLibreProgress(bookId: string, progress: ProgressWrite, options?: ProgressWriteOptions) {
  // The server uses the observed revision to reject obsolete checkpoints;
  // legacy writes without a revision retain timestamp ordering.
  // intentionalRegression marks a deliberate restart or rewind, allowing
  // near-zero writes that would otherwise erase substantial progress.
  const { updatedAt, trackId, positionSeconds, bookPositionSeconds, durationSeconds, baseUpdatedAt, recording } = progress;
  return request<Progress>(`/api/books/${encodeURIComponent(bookId)}/progress${options?.resend ? "/resend" : ""}`, {
    method: "PUT",
    keepalive: !!options?.keepalive && apiIsSameOrigin(),
    signal: options?.signal,
    body: JSON.stringify({
      trackId, positionSeconds, bookPositionSeconds, durationSeconds,
      ...(baseUpdatedAt !== undefined ? { baseUpdatedAt } : {}),
      ...(recording ? { recording } : {}),
      ...(updatedAt ? { updatedAtMs: progressTimestamp(updatedAt) } : {}),
      // When this device's clock is off, updatedAtMs is off by the same
      // amount; the server compares sentAtMs with its own arrival time to
      // correct the skew.
      sentAtMs: Date.now(),
      ...(options?.intentionalRegression ? { intentionalRegression: true } : {}),
      ...(options?.intentionalSeek ? { intentionalSeek: true } : {}),
      ...(options?.speed !== undefined && Number.isFinite(options.speed) ? { speed: options.speed } : {}),
      client: listeningClientName(),
      // Listening is filed under the reader's calendar day. Without this an
      // evening session west of UTC counts towards tomorrow and splits a
      // streak that was never actually broken.
      tzOffsetMinutes: tzOffsetMinutes()
    })
  });
}

export async function getLibationStatus() {
  if (getServerType() === "jellyfin") {
    return {
      enabled: false,
      cliPath: null,
      libationFilesDir: null,
      libraryRoot: "",
      accounts: [],
      authenticated: false,
      message: "Libation is available only with an OperaLibre server.",
      autoRefreshHours: null,
      manualRefreshesPerHour: 0
    } satisfies LibationStatus;
  }
  return requestConditional<LibationStatus>("/api/libation/status", undefined, undefined, true);
}

export async function getLibationBooks() {
  return requestConditional<LibationBook[]>("/api/libation/books");
}

export function getLibroImports() {
  return request<LibroImportStatus>("/api/libro");
}

export function getLibroAccount() { return request<LibroAccountStatus>("/api/me/libro"); }
export function connectLibroAccount(email: string, password: string) {
  return request<JobCreated>("/api/me/libro", { method: "POST", body: JSON.stringify({ email, password }) });
}
export function renameLibroAccount(email: string, nickname: string) {
  return request<void>("/api/me/libro", { method: "PATCH", body: JSON.stringify({ email, nickname }) });
}
export function disconnectLibroAccount(email?: string) { return request<void>(`/api/me/libro${email ? `?email=${encodeURIComponent(email)}` : ""}`, { method: "DELETE" }); }
export function refreshLibroAccount() { return request<JobCreated>("/api/me/libro/refresh", { method: "POST" }); }
export function importLibroPurchase(isbn: string, email?: string) { return request<JobCreated>(`/api/me/libro/books/${encodeURIComponent(isbn)}/import${email ? `?email=${encodeURIComponent(email)}` : ""}`, { method: "POST" }); }

export function configureLibroImports(folder: string | null) {
  return request<LibroImportStatus>("/api/libro", {
    method: "PUT",
    body: JSON.stringify({ folder })
  });
}

export function scanLibroImports() {
  return request<JobCreated>("/api/libro/scan", { method: "POST" });
}

export function getLibationSetup() {
  return request<LibationSetup>("/api/libation/setup");
}

export function startLibationLogin(payload: { profileId?: string; label: string; accountId: string; locale: string; }) {
  return request<LibationLoginStarted>("/api/libation/accounts/login/start", {
    method: "POST", body: JSON.stringify(payload)
  }, 45_000);
}

export function completeLibationLogin(sessionId: string, responseUrl: string) {
  return request<LibationStatus>(`/api/libation/accounts/login/${encodeURIComponent(sessionId)}/complete`, {
    method: "POST", body: JSON.stringify({ responseUrl })
  }, 100_000);
}

export function cancelLibationLogin(sessionId: string) {
  return request<void>(`/api/libation/accounts/login/${encodeURIComponent(sessionId)}`, { method: "DELETE" });
}

export function updateLibationAccount(profileId: string, label: string) {
  return request<LibationStatus>(`/api/libation/accounts/${encodeURIComponent(profileId)}`, {
    method: "PUT", body: JSON.stringify({ label })
  });
}

export function removeLibationAccount(profileId: string) {
  return request<void>(`/api/libation/accounts/${encodeURIComponent(profileId)}`, { method: "DELETE" });
}

export function setLibationAutoImport(profileId: string, enabled: boolean) {
  return request<LibationStatus>(`/api/libation/accounts/${encodeURIComponent(profileId)}/auto-import`, {
    method: "PUT", body: JSON.stringify({ enabled })
  });
}

export async function getLibationAccess() {
  return request<LibationAccessStatus>("/api/libation/access");
}

export async function listLibationRequests() {
  return request<LibationDownloadRequest[]>("/api/libation/requests");
}

export async function requestLibationBook(asin: string, title: string, profileId: string) {
  return request<LibationDownloadRequest>(
    `/api/libation/requests/${encodeURIComponent(asin)}`,
    { method: "POST", body: JSON.stringify({ title, profileId }) }
  );
}

export async function decideLibationRequest(requestId: string, approved: boolean) {
  return request<LibationDownloadRequest>(
    `/api/libation/requests/${encodeURIComponent(requestId)}/decision`,
    { method: "PUT", body: JSON.stringify({ approved }) }
  );
}

export async function syncLibationLibrary() {
  return request<JobCreated>("/api/libation/sync", { method: "POST" });
}

export async function liberateLibationBook(profileId: string, asin: string) {
  return request<JobCreated>(`/api/libation/accounts/${encodeURIComponent(profileId)}/books/${encodeURIComponent(asin)}/liberate`, {
    method: "POST"
  });
}

export async function liberateAllLibationBooks() {
  return request<JobCreated>("/api/libation/liberate-all", { method: "POST" });
}

export async function getSyncMap(bookId: string, signal?: AbortSignal) {
  if (isDemoMode()) {
    const syncFile = getDemoBooks().find((book) => book.id === bookId)?.syncFile;
    if (!syncFile) throw new Error("This demo book has no timing map.");
    const response = await fetch(demoMediaUrl(syncFile.url), { signal });
    if (!response.ok) throw new Error("The demo timing map could not be loaded.");
    return await response.json() as SyncMap;
  }
  return requestConditional<SyncMap>(syncMapRoute(bookId), { signal }, undefined, false, "idle");
}

/**
 * The map without its word timings, about a fifth of the download, for a reader
 * that asks for words chapter by chapter. A server too old to leave them out
 * answers with the whole map, and one that cannot leave them out of this map is
 * asked for the whole one.
 */
export async function getSyncMapToRead(bookId: string, signal?: AbortSignal): Promise<SyncMap> {
  if (isDemoMode()) return getSyncMap(bookId, signal);
  let map: SyncMap;
  try {
    map = await requestConditional<SyncMap>(`${syncMapRoute(bookId)}?words=0`, { signal }, undefined, false, "idle");
  } catch (error) {
    if (signal?.aborted || !(error instanceof ApiError) || (error.status !== 413 && error.status < 500)) throw error;
    return getSyncMap(bookId, signal);
  }
  return map.fragments.some((fragment) => fragment.words?.length) ? map : { ...map, wordsOmitted: true };
}

/** One chapter's sentences with their word timings. */
export async function getSyncChapter(bookId: string, href: string, signal?: AbortSignal) {
  return (await request<SyncMap>(`${syncMapRoute(bookId)}?href=${encodeURIComponent(href)}`, { signal }, 120_000)).fragments;
}

/** Syncs the whole book, or with `chapters` (report indices), re-runs just those. */
export async function generateSyncMap(bookId: string, chapters?: number[]) {
  return request<JobCreated>(`/api/books/${encodeURIComponent(bookId)}/sync/generate`, {
    method: "POST",
    ...(chapters ? { body: JSON.stringify({ chapters }) } : {})
  });
}

export async function getSyncReport(bookId: string) {
  return request<SyncReport>(`/api/books/${encodeURIComponent(bookId)}/sync/report`);
}

/** Recognizes a book's narration in `language` from its next sync on; null goes back to the EPUB's label. */
export async function setSyncLanguage(bookId: string, language: string | null, expectedLanguage?: string) {
  return request<{ languageOverride: string | null; previousLanguageOverride: string | null }>(`/api/books/${encodeURIComponent(bookId)}/sync/language`, {
    method: "PUT",
    body: JSON.stringify({ language, ...(expectedLanguage ? { expectedLanguage } : {}) }),
  });
}

export async function getAlignmentStatus() {
  return requestConditional<AlignmentStatus>("/api/alignment/status", undefined, undefined, true);
}

export type LibraryMove = { libraryRoot: string } & (
  | { state: "idle" }
  | { state: "complete"; destination: string }
  | { state: "moving"; destination: string; completedBytes: number; totalBytes: number }
  | { state: "failed"; message: string }
);

export function getLibraryMove() {
  return request<LibraryMove>("/api/library/migration");
}

export function validateLibraryMove(destination: string) {
  return request<{ destination: string }>("/api/library/migration/validate", {
    method: "POST", body: JSON.stringify({ destination })
  });
}

export function startLibraryMove(destination: string) {
  return request<LibraryMove>("/api/library/migration", {
    method: "POST", body: JSON.stringify({ destination, confirmed: true })
  });
}

export async function getFaststartStatus() {
  return request<FaststartStatus>("/api/library/faststart");
}

export async function startFaststartConversion(options?: {
  bookId?: string;
  includeActive?: boolean;
}) {
  return request<JobCreated>("/api/library/faststart", {
    method: "POST",
    body: JSON.stringify({
      bookId: options?.bookId ?? null,
      includeActive: options?.includeActive ?? false
    })
  });
}

export async function removeSyncJob(jobId: string) {
  return request<void>(`/api/sync-jobs/${encodeURIComponent(jobId)}`, { method: "DELETE" });
}

export async function controlSyncJob(jobId: string, action: "up" | "down" | "pause" | "resume") {
  return request<JobStatus>(`/api/sync-jobs/${encodeURIComponent(jobId)}`, {
    method: "PATCH", body: JSON.stringify({ action }),
  });
}

export async function getJob(jobId: string) {
  return requestConditional<JobStatus>(`/api/jobs/${encodeURIComponent(jobId)}`);
}

export async function listJobs(kind?: string) {
  const query = kind ? `?kind=${encodeURIComponent(kind)}` : "";
  return requestConditional<JobStatus[]>(`/api/jobs${query}`);
}

/**
 * Same-origin browser sessions send the HttpOnly session cookie on every image,
 * audio, and download request automatically. Leaving `?token=` off keeps media
 * URLs stable across sign-ins so browser HTTP caches survive session rotation.
 */
export function usesSameOriginMediaCookie(): boolean {
  if (typeof window === "undefined") {
    return false;
  }
  return usesSameOriginMediaCookieFor(
    currentApiBase(),
    window.location?.origin,
    usesNativeCredentialStorage(),
    getServerType()
  );
}

function mediaUrlToken() {
  return usesSameOriginMediaCookie() ? null : getStoredMediaToken();
}

function appendMediaToken(path: string, token: string | null) {
  if (!token) {
    return path;
  }
  const separator = path.includes("?") ? "&" : "?";
  return `${path}${separator}token=${encodeURIComponent(token)}`;
}

export function mediaUrl(path: string) {
  if (isDemoMode() && isDemoMediaPath(path)) return demoMediaUrl(path);
  return `${currentApiBase()}${currentBackend().mediaPath(path, mediaUrlToken())}`;
}

/** Keep the server and sign-in together for all the URLs in one library snapshot. */
export function snapshotMediaUrl() {
  if (isDemoMode()) return mediaUrl;
  const base = currentApiBase();
  const backend = currentBackend();
  const token = mediaUrlToken();
  return (path: string) => `${base}${backend.mediaPath(path, token)}`;
}

/** A track for the web player, marked as playback so that an update need not
 * wait for it once it is paused. Never for a download: those are waited for.
 * Only Chromium is marked. Firefox stops for good when its stream is cut early
 * and the server stays away long; the wait lets it fill its buffer first. */
export function playbackUrl(path: string) {
  const chromium = /(?:Chrome|Chromium)\//i.test(window.navigator?.userAgent ?? "");
  const marked = chromium && path && getServerType() === "operalibre" && !isDemoMode();
  return mediaUrl(marked ? `${path}${path.includes("?") ? "&" : "?"}play=1` : path);
}

export function bookDownloadUrl(bookId: string) {
  if (isDemoMode()) return "#";
  if (getServerType() !== "operalibre") {
    throw new ApiError("This server supports individual track downloads, not book archives.", 400);
  }
  return `${currentApiBase()}${appendMediaToken(`/api/books/${encodeURIComponent(bookId)}/download`, mediaUrlToken())}`;
}

export async function deleteDownloadedBook(bookId: string) {
  return request<Book[]>(`/api/books/${encodeURIComponent(bookId)}/download`, {
    method: "DELETE"
  });
}

export function readalongUrl(path: string) {
  return mediaUrl(path);
}

let playbackReporterContext: {
  base: string;
  token: string;
  reporter: ReturnType<typeof createPlaybackReporter>;
} | null = null;

/** Capture credentials now: cleanup must never report an old track to a new server. */
export function playbackReportingSession(itemId: string) {
  if (isDemoMode() || isLocalMode() || getServerType() !== "jellyfin") return null;
  const base = currentApiBase();
  const token = getStoredToken();
  if (!token) return null;
  const reporter = jellyfinPlaybackReporter(base, token);
  return {
    start: (position: number) => reporter.start(itemId, position).catch(() => undefined),
    stop: (position: number) => reporter.stop(itemId, position).catch(() => undefined)
  };
}

// Capture the server and credentials at the call site, before awaiting the chunk.
function jellyfinCall<Args extends unknown[], Result>(
  method: (module: typeof import("./jellyfin")) => (...args: Args) => Result | Promise<Result>
) {
  return (...args: Args) => import("./jellyfin").then(module => method(module)(...args));
}

const loginToJellyfin = jellyfinCall(m => m.loginToJellyfin);
const logoutFromJellyfin = jellyfinCall(m => m.logoutFromJellyfin);
const getJellyfinUser = jellyfinCall(m => m.getJellyfinUser);
const getJellyfinBooks = jellyfinCall(m => m.getJellyfinBooks);
const pingJellyfin = jellyfinCall(m => m.pingJellyfin);
const getCachedJellyfinProgress = jellyfinCall(m => m.getCachedJellyfinProgress);
const refreshJellyfinProgress = jellyfinCall(m => m.refreshJellyfinProgress);
const reportJellyfinPlaybackStart = jellyfinCall(m => m.reportJellyfinPlaybackStart);
const reportJellyfinPlaybackStop = jellyfinCall(m => m.reportJellyfinPlaybackStop);
const saveJellyfinProgress = jellyfinCall(m => m.saveJellyfinProgress);
const setJellyfinBookCompletion = jellyfinCall(m => m.setJellyfinBookCompletion);

function jellyfinPlaybackReporter(base: string, token: string) {
  if (playbackReporterContext?.base !== base || playbackReporterContext?.token !== token) {
    playbackReporterContext = {
      base, token,
      reporter: createPlaybackReporter((event, id, position) => event === "start"
        ? reportJellyfinPlaybackStart(base, token, id, position)
        : reportJellyfinPlaybackStop(base, token, id, position))
    };
  }
  return playbackReporterContext.reporter;
}

function jellyfinToken() {
  const token = getStoredToken();
  if (!token) throw new ApiError("Not signed in.", 401);
  return token;
}

const serverBackends: Record<ServerType, ServerBackend> = {
  operalibre: {
    login: (username, password) => request<LoginResponse>("/api/auth/login", {
      method: "POST", body: JSON.stringify({ username, password })
    }),
    logout: () => request("/api/auth/logout", { method: "POST" }),
    user: () => requestConditional<AuthUser>("/api/auth/me", undefined, undefined, true),
    // Startup falls back to cached books promptly when a server is unreachable.
    books: () => requestConditional<Book[]>("/api/books", undefined, STARTUP_TIMEOUT_MS, false, "idle"),
    progress: (id, timeout) => request<Progress | null>(`/api/books/${encodeURIComponent(id)}/progress`, undefined, timeout),
    freshProgress: (book, timeout) => serverBackends.operalibre.progress(book.id, timeout),
    saveProgress: saveOperaLibreProgress,
    completion: (book, finished, progress) => request<BookProgress>(`/api/books/${encodeURIComponent(book.id)}/completion`, {
      method: "PUT",
      // Only natural completion supplies progress and creates a dated reading event.
      body: JSON.stringify({ finished, ...progress, ...(progress ? { tzOffsetMinutes: tzOffsetMinutes() } : {}) })
    }),
    mediaPath: appendMediaToken
  },
  jellyfin: {
    login: (username, password) => loginToJellyfin(currentApiBase(), username, password),
    logout: async () => {
      const token = getStoredToken();
      if (token) await logoutFromJellyfin(currentApiBase(), token);
      return { ok: true };
    },
    user: () => getJellyfinUser(currentApiBase(), jellyfinToken()),
    books: () => getJellyfinBooks(currentApiBase(), jellyfinToken()),
    progress: (id) => getCachedJellyfinProgress(currentApiBase(), jellyfinToken(), id),
    freshProgress: (book, timeout) => refreshJellyfinProgress(currentApiBase(), jellyfinToken(), book, timeout),
    saveProgress: (id, progress, options) => {
      const base = currentApiBase();
      const token = jellyfinToken();
      return jellyfinPlaybackReporter(base, token).write(() =>
        saveJellyfinProgress(
          base, token, id, progress, options?.isPaused, options?.signal,
          !!(options?.intentionalSeek || options?.intentionalRegression)
        ));
    },
    completion: (book, finished, progress) => {
      const base = currentApiBase();
      const token = jellyfinToken();
      return jellyfinPlaybackReporter(base, token).write(() =>
        setJellyfinBookCompletion(base, token, book, finished, progress));
    },
    mediaPath: jellyfinMediaPath
  }
};

function currentBackend(): ServerBackend {
  return serverBackends[getServerType()];
}

export type SyncSchedule = {
  bookId: string;
  runAt: number;
  status: "scheduled" | "dispatching" | "submitted" | "completed" | "failed" | "missed";
  jobId: string | null;
  error: string | null;
};

export function listSyncSchedules() {
  return request<SyncSchedule[]>("/api/sync-schedules");
}

export function scheduleBookSync(bookId: string, runAt: number) {
  return request<SyncSchedule>(`/api/sync-schedules/${encodeURIComponent(bookId)}`, {
    method: "PUT", body: JSON.stringify({ runAt }),
  });
}

export function cancelBookSyncSchedule(bookId: string) {
  return request<void>(`/api/sync-schedules/${encodeURIComponent(bookId)}`, { method: "DELETE" });
}

/** The nightly library sweep, plus what it would queue if it ran now. */
export type SyncSweep = {
  booksPerNight: number;
  enabled: boolean;
  /** The recurring wall-clock rule and its server-calculated next instant. */
  localTime: string;
  timeZone: string;
  nextRunAt: number;
  lastRunAt: number | null;
  lastQueued: number | null;
  lastError: string | null;
  pendingCount: number;
  eligibleCount: number;
};

type SyncSweepRun = { queued: number; skipped: number; error: string | null };

export function getSyncSweep() {
  return request<SyncSweep>("/api/sync-sweep");
}

export function setSyncSweep(enabled: boolean, localTime: string, timeZone: string, booksPerNight = 2) {
  return request<SyncSweep>("/api/sync-sweep", {
    method: "PUT", body: JSON.stringify({ enabled, localTime, timeZone, booksPerNight }),
  });
}

export function runSyncSweep() {
  return request<SyncSweepRun>("/api/sync-sweep/run", { method: "POST" });
}
