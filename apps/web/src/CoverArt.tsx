import { Headphones } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { CSSProperties } from "react";
import { getServerStorageKey, mediaUrl } from "./api";
import { displayCoverPath, thumbCoverPath } from "./bookCover";
import { coverRetryDelay, coverRetrySignal } from "./coverRetry";
import { cacheShelfCover } from "./offline";
import type { BookInfo, LibationBook } from "./types";
import { knownOfflineCover, useOfflineCover } from "./useOfflineCover";

export function DownloadRing({ fraction }: { fraction: number | null }) {
  const radius = 5.5;
  const circumference = 2 * Math.PI * radius;
  const filled = fraction === null ? 0.28 : Math.max(0.02, Math.min(1, fraction));
  return (
    <svg
      className={`download-ring ${fraction === null ? "indeterminate" : ""}`}
      viewBox="0 0 14 14"
      width={14}
      height={14}
      role="img"
      aria-label={fraction === null ? "Preparing download" : `Downloading, ${Math.round(fraction * 100)}%`}
    >
      <circle className="download-ring-track" cx="7" cy="7" r={radius} />
      <circle
        className="download-ring-fill"
        cx="7"
        cy="7"
        r={radius}
        strokeDasharray={circumference}
        strokeDashoffset={circumference * (1 - filled)}
      />
    </svg>
  );
}

/**
 * Image sources that failed to load, each tried again after a short wait and
 * all of them again when the network returns or the app is foregrounded.
 */
function useFailedCovers(resetKey: string) {
  const generation = useSyncExternalStore(coverRetrySignal.subscribe, coverRetrySignal.generation, () => 0);
  const scope = `${generation}:${resetKey}`;
  const [state, setState] = useState<{ scope: string; sources: string[] }>({ scope, sources: [] });
  const failures = useRef(new Map<string, number>());
  const timers = useRef(new Set<number>());
  // Read by `reset`, which stays stable so a wake does not redo local cover lookups.
  const currentScope = useRef(scope);
  currentScope.current = scope;
  useEffect(() => {
    const pending = timers.current;
    failures.current.clear();
    return () => {
      pending.forEach(timer => window.clearTimeout(timer));
      pending.clear();
    };
  }, [scope]);
  const markFailed = useCallback((source: string) => {
    setState(previous => ({ scope, sources: [...(previous.scope === scope ? previous.sources : []), source] }));
    const count = (failures.current.get(source) ?? 0) + 1;
    failures.current.set(source, count);
    const delay = coverRetryDelay(count);
    if (delay === null) return;
    const timer = window.setTimeout(() => {
      timers.current.delete(timer);
      setState(previous => previous.scope === scope
        ? { scope, sources: previous.sources.filter(failed => failed !== source) }
        : previous);
    }, delay);
    timers.current.add(timer);
  }, [scope]);
  const reset = useCallback(() => {
    failures.current.clear();
    setState({ scope: currentScope.current, sources: [] });
  }, []);
  return { failed: state.scope === scope ? state.sources : [], markFailed, reset };
}

export function CoverImage({ source, preview = null, className, small, onLoad, onError }: {
  source: string; preview?: string | null; className: string; small: boolean; onLoad?: () => void; onError: () => void;
}) {
  const [loaded, setLoaded] = useState<{ source: string; ratio: number; instant: boolean } | null>(null);
  // Art that arrives while the app still holds the placeholder back (see
  // `cover-placeholder-wait` in the stylesheet) appears at once rather than
  // fading up through the placeholder's colour. A book's page keeps its
  // cover mounted when it is handed another title, so the moment is counted
  // from when this art was asked for, not from the first mount.
  const shown = useRef({ source, at: performance.now() });
  if (shown.current.source !== source) shown.current = { source, at: performance.now() };
  const image = useRef<HTMLImageElement>(null);
  const ready = loaded?.source === source;
  // The smaller copy the shelf already has stands in until `source` is here.
  const [standIn, setStandIn] = useState<{ source: string; ratio: number; instant: boolean } | null>(null);
  const standInImage = useRef<HTMLImageElement>(null);
  const markStandIn = useCallback((element: HTMLImageElement) => {
    if (preview) setStandIn({ source: preview, ratio: element.naturalWidth / element.naturalHeight || 1,
      instant: performance.now() - shown.current.at < 200 });
  }, [preview]);
  useLayoutEffect(() => {
    const element = standInImage.current;
    if (element?.complete && element.naturalWidth > 0) markStandIn(element);
  }, [markStandIn]);
  const shownImage = ready ? loaded : preview && standIn?.source === preview ? standIn : null;
  const markLoaded = (element: HTMLImageElement) => {
    setLoaded({ source, ratio: element.naturalWidth / element.naturalHeight || 1,
      instant: performance.now() - shown.current.at < 200 });
    onLoad?.();
  };
  // A new function each render; the effect below reads this render's copy.
  const markLoadedRef = useRef(markLoaded);
  markLoadedRef.current = markLoaded;
  // An image the page already holds (the shelf's copy of the cover this page
  // shows) is complete before its load event; showing it now keeps the cover
  // in the first frame instead of an empty frame or two. `ready` only turns
  // true by marking this source loaded, and the run that follows is a no-op.
  useLayoutEffect(() => {
    const element = image.current;
    if (!ready && element?.complete && element.naturalWidth > 0) markLoadedRef.current(element);
  }, [source, ready]);
  const style: CSSProperties & { "--cover-art-ratio": number } = { "--cover-art-ratio": shownImage?.ratio ?? 1 };
  return (
    <span className={`${className} cover-art-frame${shownImage ? " is-loaded" : ""}${shownImage?.instant ? " is-instant" : ""}`}
      style={style} aria-hidden="true">
      <Headphones className="cover-art-placeholder" size={small ? 22 : 42} strokeWidth={1.25} />
      {preview && !ready ? (
        <img ref={standInImage} key={preview} className="cover-art-image" src={preview} alt="" decoding="sync"
          onLoad={event => { if (standIn?.source !== preview) markStandIn(event.currentTarget); }} />
      ) : null}
      {/* A page's large cover decodes with the frame that shows it; decoded
          later, WebKit painted the page around an empty cover for a few frames.
          Keyed, because an image given a new `src` shows the old picture until
          the new one is here, on top of the smaller copy. */}
      <img ref={image} key={source} className="cover-art-image" src={source} alt=""
        loading={small ? "lazy" : "eager"} decoding={small ? "async" : "sync"} fetchPriority={small ? "auto" : "high"}
        onLoad={event => { if (!ready) markLoaded(event.currentTarget); }} onError={onError} />
    </span>
  );
}

const shelfObservers = new WeakMap<Element, IntersectionObserver>();
const waitingCovers = new WeakMap<Element, () => void>();

// An image's loading="lazy" only defers the network request. On a phone,
// finding its source can already mean several trips to the filesystem.
export function DeferredShelfCover({ book }: { book: BookInfo }) {
  const [near, setNear] = useState(false);
  const observe = useCallback((element: HTMLSpanElement | null) => {
    if (!element) return;
    const pane = element.closest(".library-pane");
    if (!pane || typeof IntersectionObserver === "undefined") {
      setNear(true);
      return;
    }
    let observer = shelfObservers.get(pane);
    if (!observer) {
      observer = new IntersectionObserver(entries => {
        for (const entry of entries) {
          if (entry.isIntersecting) waitingCovers.get(entry.target)?.();
        }
      }, { root: pane, rootMargin: "1200px 0px" });
      shelfObservers.set(pane, observer);
    }
    waitingCovers.set(element, () => setNear(true));
    observer.observe(element);
    return () => {
      observer.unobserve(element);
      waitingCovers.delete(element);
    };
  }, []);
  return near ? <CoverArt book={book} size="small" />
    : <span ref={observe} className="cover-mark cover-art-pending" aria-hidden="true" />;
}

export function CoverArt({ book, size }: { book: BookInfo; size: "small" | "large" }) {
  const className = size === "small" ? "cover-mark" : "large-cover";
  const variant = size === "small" ? "thumb" : "display";
  const keyFor = (kind: "thumb" | "display") => JSON.stringify([getServerStorageKey(), book.id, kind, book.coverArtUrl,
    book.coverArtContentType, book.localCoverPath, book.hasCoverOverride, book.source]);
  const key = keyFor(variant);
  const { pending, local } = useOfflineCover(book, key, variant);
  const { failed, markFailed, reset } = useFailedCovers(key);
  useEffect(() => {
    reset();
  }, [key, reset]);
  const sizedPath = book.coverArtUrl
    ? (size === "small" ? thumbCoverPath(book.coverArtUrl) : displayCoverPath(book.coverArtUrl))
    : null;
  const primary = pending ? null : local?.current ?? (sizedPath ? mediaUrl(sizedPath) : null);
  const fallback = local?.fallback;
  // The smaller copy a large cover starts with. It also stays when the large
  // one fails, while that is tried again.
  const thumbPath = size === "large" && primary && !local?.current && book.coverArtUrl
    ? thumbCoverPath(book.coverArtUrl) : null;
  const thumb = thumbPath && thumbPath !== sizedPath ? knownOfflineCover(keyFor("thumb")) ?? mediaUrl(thumbPath) : null;
  const coverSrc = [primary, fallback, thumb].find(source => source && !failed.includes(source)) ?? null;
  // Keep a successfully displayed remote cover when the disk lookup missed.
  const [loaded, setLoaded] = useState<string | null>(null);
  const remote = local && !local.current && coverSrc === primary ? coverSrc : null;
  const latestBook = useRef(book);
  latestBook.current = book;
  useEffect(() => {
    if (remote && loaded === remote) void cacheShelfCover(latestBook.current, remote, variant);
  }, [key, remote, loaded, variant]);
  if (coverSrc) {
    return (
      <CoverImage
        className={className}
        source={coverSrc}
        preview={coverSrc === primary ? thumb : null}
        small={size === "small"}
        onLoad={() => setLoaded(coverSrc)}
        onError={() => markFailed(coverSrc)}
      />
    );
  }
  return (
    <span className={`${className}${pending ? " cover-art-pending" : ""}`} aria-hidden="true">
      <Headphones size={size === "small" ? 22 : 42} strokeWidth={1.25} />
    </span>
  );
}

export function LibationCoverArt({ book }: { book: LibationBook }) {
  const source = book.coverArtUrl ? mediaUrl(thumbCoverPath(book.coverArtUrl)) : null;
  const { failed, markFailed } = useFailedCovers(source ?? "");
  if (source && !failed.includes(source)) {
    return (
      <CoverImage
        className="audible-cover"
        source={source}
        small
        onError={() => markFailed(source)}
      />
    );
  }
  return (
    <span className="audible-cover placeholder" aria-hidden="true">
      <Headphones size={22} strokeWidth={1.25} />
    </span>
  );
}
