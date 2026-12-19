import { lazy, Suspense, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { getServerStorageKey, getWrapped } from "./api";
import { writeStoredValue } from "./appStorage";
import type { AuthUser, Book } from "./types";
import { hasYear, wrappedInviteKey, wrappedSeasonYear } from "./wrappedSeason";
import type { WrappedSummary } from "./wrappedModel";

// The invitation and the story carry the shaders; only an invited listener
// downloads them.
const WrappedLaunch = lazy(() => import("./WrappedLaunch"));

function readAnswered(key: string) {
  try {
    return window.localStorage.getItem(key) !== null;
  } catch {
    // Without storage the invitation could never be put away, so skip it.
    return true;
  }
}

function writeAnswered(key: string) {
  // Without storage it is simply not remembered; the Ledger card still offers it.
  writeStoredValue(key, new Date().toISOString());
}

/**
 * During the Wrapped season, the first launch shows an invitation to play
 * this year's story. Either answer puts it away for the year on this device;
 * the Ledger keeps offering the story until the season ends.
 */
export function WrappedLaunchGate({
  user,
  books,
  ready,
  enabled
}: {
  user: AuthUser;
  books: Book[];
  /** The launch has settled and the first screen is showing. */
  ready: boolean;
  /** False for demo and device-only libraries, which have no server history. */
  enabled: boolean;
}) {
  const [summary, setSummary] = useState<WrappedSummary | null>(null);
  const [key, setKey] = useState<string | null>(null);

  useEffect(() => {
    if (!ready || !enabled) return;
    const year = wrappedSeasonYear(new Date());
    if (year === null) return;
    const answeredKey = wrappedInviteKey(getServerStorageKey(), user.id, year);
    if (readAnswered(answeredKey)) return;
    let cancelled = false;
    // An older server answers 404 and a listener with nothing that year has
    // no story to tell; neither is invited.
    getWrapped(year)
      .then((next) => {
        if (cancelled || !hasYear(next) || next.year !== year) return;
        setKey(answeredKey);
        setSummary(next);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
    };
  }, [enabled, ready, user.id]);

  if (!summary || !key) return null;
  const close = () => {
    writeAnswered(key);
    setSummary(null);
  };
  return createPortal(
    <Suspense fallback={null}>
      <WrappedLaunch user={user} books={books} summary={summary} onAnswered={() => writeAnswered(key)} onClose={close} />
    </Suspense>,
    document.body
  );
}
