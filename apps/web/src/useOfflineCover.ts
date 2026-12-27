import { Capacitor } from "@capacitor/core";
import { useEffect, useRef, useState } from "react";
import { getOfflineCoverUrl, releaseOfflineMediaUrl, type ShelfCoverVariant } from "./offline";
import type { BookInfo } from "./types";

type CoverLookup = { current: string | null; fallback: string | null };

/**
 * What the last lookup found for each cover, a saved copy or none. A cover
 * mounted again (opening the Listening tab or a book's page, say) starts with
 * that image at once instead of showing an empty frame while the disk is asked
 * again; the lookup still runs and swaps in whatever it finds now. Blob URLs
 * are released on unmount, so they are never kept here.
 */
const lastLookup = new Map<string, CoverLookup>();

function remember(key: string, lookup: CoverLookup) {
  if (lookup.current?.startsWith("blob:") || lookup.fallback?.startsWith("blob:")) lastLookup.delete(key);
  else lastLookup.set(key, lookup);
}

/** The current saved copy found by an earlier lookup, without asking the disk. */
export function knownOfflineCover(key: string): string | null {
  return lastLookup.get(key)?.current ?? null;
}

/** Finish the disk lookup before starting a network image in the native app. */
export function useOfflineCover(book: BookInfo, key: string, variant: ShelfCoverVariant = "display") {
  const native = Capacitor.isNativePlatform();
  const latestBook = useRef(book);
  latestBook.current = book;
  const [resolved, setResolved] = useState<(CoverLookup & { key: string }) | null>(null);
  useEffect(() => {
    if (!native) return;
    // The key includes the artwork identity, so progress updates do not repeat
    // filesystem work or reset an image that has already loaded.
    const snapshot = latestBook.current;
    let active = true;
    const urls: string[] = [];
    const keep = (url: string | null) => {
      if (url) {
        if (active) urls.push(url);
        else releaseOfflineMediaUrl(url);
      }
      return url;
    };
    void getOfflineCoverUrl(snapshot, false, variant).catch(() => null).then(async result => {
      const current = keep(result);
      if (current) remember(key, { current, fallback: null });
      if (!active) return;
      setResolved({ key, current, fallback: null });
      if (current) return;
      // An older downloaded cover must not delay the current server artwork.
      const fallback = keep(await getOfflineCoverUrl(snapshot, true, variant).catch(() => null));
      remember(key, { current, fallback });
      if (active) setResolved({ key, current, fallback });
    });
    return () => {
      active = false;
      urls.forEach(releaseOfflineMediaUrl);
    };
  }, [key, native, variant]);
  // Read on every key, not only at mount: a book's page handed another title
  // keeps its cover mounted, and must not wait on a lookup the shelf has done.
  const known = resolved?.key === key ? null : lastLookup.get(key);
  const local = resolved?.key === key ? resolved : known ? { key, ...known } : null;
  return {
    pending: native && !local,
    local
  };
}
