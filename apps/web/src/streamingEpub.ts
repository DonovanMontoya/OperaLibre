import { EpubAssetLimitError } from "./epub/zip.ts";
import { ZipEpubArchive, type EpubArchive } from "./epub/archive.ts";

/** Keep the original media token and reverse-proxy prefix on every member URL. */
export function epubEntryUrl(source: string, path: string): string {
  const url = new URL(source, globalThis.location?.href);
  const member = decodeURIComponent(path.replace(/^\//, ""));
  if (member.split("/").some((part) => part === "..") || member.includes("\\")) {
    throw new Error("Invalid EPUB entry path");
  }
  url.pathname += `/entries/${member.split("/").map((part) =>
    encodeURIComponent(part).replace(/[!'()*]/g, (character) =>
      `%${character.charCodeAt(0).toString(16).toUpperCase()}`)
  ).join("/")}`;
  url.hash = "";
  return url.href;
}

export function supportsStreamingEpub(source: string): boolean {
  try {
    return /\/api\/books\/[^/]+\/companions\/[^/]+$/.test(new URL(source, globalThis.location?.href).pathname);
  } catch {
    return false;
  }
}

export interface StreamingArchiveHandle extends EpubArchive {
  probe(): Promise<void>;
  hasFallback(): boolean;
  recoverAssets(): Promise<boolean>;
}

/** How long after the server confirmed the archive its stored chapters are read without asking again. */
export const ARCHIVE_TRUST_MS = 60_000;

/**
 * Which archive an entry came from. The server's entry ETag is the archive's
 * length and modification time, then the entry's own CRC and size. Any other
 * ETag says nothing, and entries are then checked one by one.
 */
function archiveOf(response: Response): string | null {
  return /^(?:W\/)?"([0-9a-f]+-[0-9a-f]+)-[0-9a-f]+-[0-9a-f]+"$/.exec(response.headers.get("ETag") ?? "")?.[1] ?? null;
}

/** Archive adapter backed by individual authenticated server ZIP members.
 * Resource URLs are cheap to create: images/fonts are fetched by the browser
 * only when displayed. */
export function streamingArchive(source: string, signal: AbortSignal, container: string, confirmedArchive: string | null = null): StreamingArchiveHandle {
  const trustedUntil = performance.now() + ARCHIVE_TRUST_MS;
  const stylesheetUrls = new Set<string>();
  const getText = async (path: string, readSignal?: AbortSignal): Promise<string> => {
    signal.throwIfAborted();
    readSignal?.throwIfAborted();
    if (path === "/META-INF/container.xml") return container;
    // Either signal stops the request. AbortSignal.any() is too new for some
    // of the browsers the reader supports.
    const request = new AbortController();
    const stop = () => request.abort();
    signal.addEventListener("abort", stop);
    readSignal?.addEventListener("abort", stop);
    try {
      const url = epubEntryUrl(source, path);
      const init: RequestInit = { credentials: "include", signal: request.signal };
      let response: Response;
      if (confirmedArchive && performance.now() < trustedUntil) {
        response = await fetch(url, { ...init, cache: "force-cache" });
        // A chapter stored from another archive is never shown: ask the server.
        if (archiveOf(response) !== confirmedArchive) response = await fetch(url, { ...init, cache: "no-cache" });
      } else {
        response = await fetch(url, init);
      }
      if (!response.ok) throw new Error(`EPUB entry request failed with ${response.status}`);
      return await response.text();
    } finally {
      signal.removeEventListener("abort", stop);
      readSignal?.removeEventListener("abort", stop);
    }
  };
  return {
    getText,
    async createUrl(path: string) {
      return epubEntryUrl(source, path);
    },
    /** Reach the server without downloading content; rejects with TypeError when offline. */
    async probe() {
      signal.throwIfAborted();
      await fetch(epubEntryUrl(source, "META-INF/container.xml"), {
        method: "HEAD", credentials: "include", cache: "no-store", signal
      });
    },
    createCssUrl(text: string) {
      const url = URL.createObjectURL(new Blob([text], { type: "text/css" }));
      stylesheetUrls.add(url);
      return url;
    },
    revokeUrl(url: string) {
      if (stylesheetUrls.delete(url)) URL.revokeObjectURL(url);
    },
    destroy() {
      stylesheetUrls.forEach((url) => URL.revokeObjectURL(url));
      stylesheetUrls.clear();
    },
    hasFallback() {
      return false;
    },
    async recoverAssets() {
      return false;
    }
  };
}

/** Probe before opening so older servers retain whole-file loading. */
export async function prepareStreamingEpub(source: string, signal: AbortSignal) {
  if (!supportsStreamingEpub(source)) return null;
  const response = await fetch(epubEntryUrl(source, "META-INF/container.xml"), {
    credentials: "include", cache: "no-cache", signal
  });
  if (response.status === 401 || response.status === 404) return null;
  if (!response.ok) throw new Error(`EPUB request failed with ${response.status}`);
  return streamingArchive(source, signal, await response.text(), archiveOf(response));
}

/** Preserve previously cached previews offline without downloading an archive
 * during a normal streaming open or concealing an access denial. */
export async function prepareEpubRead(
  source: ArrayBuffer | string,
  signal: AbortSignal,
  readCached?: () => Promise<ArrayBuffer | null>,
  loadWholeFile?: (url: string, signal: AbortSignal) => Promise<ArrayBuffer>
): Promise<{ archive: StreamingArchiveHandle; data?: undefined } | { data: ArrayBuffer; archive?: undefined }> {
  signal.throwIfAborted();
  if (typeof source !== "string") return { data: source };
  try {
    const archive = await prepareStreamingEpub(source, signal);
    signal.throwIfAborted();
    if (archive) return { archive: cachedStreamingArchive(archive, signal, readCached) };
    if (loadWholeFile) {
      const data = await loadWholeFile(source, signal);
      signal.throwIfAborted();
      return { data };
    }
    const response = await fetch(source, { credentials: "include", signal });
    if (!response.ok) throw new Error(`EPUB request failed with ${response.status}`);
    const data = await response.arrayBuffer();
    signal.throwIfAborted();
    return { data };
  } catch (error) {
    signal.throwIfAborted();
    // Fetch uses TypeError for network failures. HTTP denials above remain
    // ordinary errors, so a revoked document never opens from this fallback.
    if (!(error instanceof TypeError) || !readCached) throw error;
    const data = await readCached().catch(() => null);
    signal.throwIfAborted();
    if (!data) throw error;
    return { data };
  }
}

function cachedStreamingArchive(
  streaming: StreamingArchiveHandle,
  signal: AbortSignal,
  readCached?: () => Promise<ArrayBuffer | null>
): StreamingArchiveHandle {
  let destroyed = false;
  let fallback: ZipEpubArchive | undefined;
  let recovery: Promise<ZipEpubArchive> | undefined;
  let assetRecovery: Promise<boolean> | undefined;
  const urls = new Set<string>();
  const checkActive = () => {
    signal.throwIfAborted();
    if (destroyed) throw new DOMException("EPUB archive destroyed", "AbortError");
  };
  const destroy = () => {
    destroyed = true;
    streaming.destroy();
    urls.forEach((url) => URL.revokeObjectURL(url));
    urls.clear();
    fallback?.destroy();
    fallback = undefined;
    signal.removeEventListener("abort", destroy);
  };
  signal.addEventListener("abort", destroy, { once: true });

  const recover = (error: unknown) => {
    checkActive();
    if (!(error instanceof TypeError) || !readCached) throw error;
    if (recovery) return recovery;
    const attempt = (async () => {
      const data = await readCached().catch(() => null);
      checkActive();
      if (!data) throw error;
      const archive = new ZipEpubArchive(data);
      if (destroyed || signal.aborted) {
        archive.destroy();
        checkActive();
      }
      fallback = archive;
      return archive;
    })();
    recovery = attempt;
    // Without a local copy the failure belongs to this read alone. Later reads
    // must try the network again rather than replay a transient outage.
    attempt.catch(() => {
      if (recovery === attempt) recovery = undefined;
    });
    return attempt;
  };

  /** The recovered local archive, or undefined when none is open or opening one failed. */
  const recoveredArchive = async () => {
    const archive = recovery ? await recovery.catch(() => undefined) : undefined;
    checkActive();
    return archive;
  };

  const read = async <T>(online: () => Promise<T>, cached: (archive: ZipEpubArchive) => Promise<T>): Promise<T> => {
    checkActive();
    const recovered = await recoveredArchive();
    if (recovered) {
      const result = await cached(recovered);
      checkActive();
      return result;
    }
    try {
      const result = await online();
      checkActive();
      const recoveredDuringRead = await recoveredArchive();
      if (recoveredDuringRead) {
        const cachedResult = await cached(recoveredDuringRead);
        checkActive();
        return cachedResult;
      }
      return result;
    } catch (error) {
      const result = await cached(await recover(error));
      checkActive();
      return result;
    }
  };

  return {
    probe: () => streaming.probe(),
    getText: (path: string, readSignal?: AbortSignal) => read(
      () => streaming.getText(path, readSignal),
      (archive) => archive.getText(path)
    ),
    async createUrl(path: string, mimeType?: string) {
      const recovered = await recoveredArchive();
      if (!recovered) return streaming.createUrl(path, mimeType);
      const url = await recovered.createUrl(path, mimeType);
      if (destroyed || signal.aborted) {
        recovered.revokeUrl(url);
        checkActive();
      }
      urls.add(url);
      return url;
    },
    createCssUrl(text: string) {
      checkActive();
      return streaming.createCssUrl(text);
    },
    revokeUrl(url: string) {
      streaming.revokeUrl(url);
      if (urls.delete(url)) {
        fallback?.revokeUrl(url);
        URL.revokeObjectURL(url);
      }
    },
    destroy,
    hasFallback: () => !!fallback,
    /** Lazy images and fonts load outside read(), so their network failures never
     * reach recover(). Probe the server: only a network failure opens the local
     * copy. Resolves true when the displayed page should use its local assets. */
    recoverAssets() {
      checkActive();
      if (fallback) return Promise.resolve(false);
      assetRecovery ??= (async () => {
        try {
          await streaming.probe();
          return false;
        } catch (error) {
          try {
            return !!await recover(error);
          } catch (recoveryError) {
            if (recoveryError instanceof EpubAssetLimitError) throw recoveryError;
            // No local copy, or the failure was not a network outage.
            checkActive();
            return false;
          }
        }
      })().finally(() => { assetRecovery = undefined; });
      return assetRecovery;
    }
  };
}
