import type { Progress } from "./types";
import type { ProgressWriteOptions } from "./serverBackend";
import { NEAR_ZERO_PROGRESS_SECONDS, progressTimestamp, shouldFlagIntentionalRegression } from "./reliability.ts";

type SeekStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;
export function progressSeekStorage(): SeekStorage | null {
  try { return window.localStorage; } catch { return null; }
}
type ProgressSeekIntent = {
  id: string;
  recordedAt: number;
  targetBookPosition: number | null;
  /** See Progress.unansweredSeek. */
  restartsFinished?: boolean;
};

function key(server: string, user: string, book: string) {
  return ["operalibre.progressSeekIntent.v1", server, user, book].map(encodeURIComponent).join(".");
}

/** Keep a deliberate seek until its server response, including across a restart. */
export function recordProgressSeekIntent(
  storage: SeekStorage | null, server: string, user: string, book: string, target?: number, recordedAt = Date.now(),
  restartsFinished = false
) {
  if (!storage) return;
  try {
    const intent: ProgressSeekIntent = {
      id: crypto.getRandomValues(new Uint32Array(4)).join("-"),
      recordedAt,
      targetBookPosition: target !== undefined && Number.isFinite(target) ? Math.max(0, target) : null,
      ...(restartsFinished ? { restartsFinished } : {})
    };
    storage.setItem(key(server, user, book), JSON.stringify(intent));
    return intent;
  } catch {
    // In-memory seek generations still protect saves when storage is unavailable.
  }
}

export function readProgressSeekIntent(storage: SeekStorage | null, server: string, user: string, book: string): ProgressSeekIntent | null {
  if (!storage) return null;
  try {
    const value = JSON.parse(storage.getItem(key(server, user, book)) ?? "null") as ProgressSeekIntent | null;
    return value && typeof value.id === "string" && Number.isFinite(value.recordedAt)
      && (value.targetBookPosition === null || Number.isFinite(value.targetBookPosition)) ? value : null;
  } catch {
    return null;
  }
}

export function progressSeekOptions(intent: ProgressSeekIntent | null, progress: Progress, serverPosition?: number) {
  // The checkpoint's own seek wins: full storage can still hold an older intent.
  // A seek recorded after this checkpoint cannot authorize replaying the old position.
  const seek = progress.unansweredSeek
    ?? (intent && progressTimestamp(progress.updatedAt) >= intent.recordedAt ? intent : null);
  return {
    intentionalSeek: !!seek,
    intentionalRegression: !!seek && shouldFlagIntentionalRegression(seek.targetBookPosition, serverPosition),
    ...(seek?.restartsFinished ? { restartsFinished: true } : {})
  };
}

/**
 * What to tell the server about a seek. `intentionalSeek` near the start also
 * clears a finished mark, and marking a book finished does not change the
 * revision that would refuse a late save. So a rewind made before this device
 * knew of the mark goes as a regression alone, which moves the place and keeps
 * the mark, on servers of any age.
 */
export function progressSeekFlags(bookPosition: number, options: ProgressWriteOptions | undefined) {
  const intentionalSeek = options?.intentionalSeek === true;
  const intentionalRegression = options?.intentionalRegression === true;
  const keepsFinished = intentionalRegression && !options?.restartsFinished && bookPosition < NEAR_ZERO_PROGRESS_SECONDS;
  return { intentionalSeek: intentionalSeek && !keepsFinished, intentionalRegression };
}

export function acknowledgeProgressSeekIntent(
  storage: SeekStorage | null, server: string, user: string, book: string, id: string | undefined
) {
  if (!storage) return;
  try {
    if (id && readProgressSeekIntent(storage, server, user, book)?.id === id) {
      storage.removeItem(key(server, user, book));
    }
  } catch {
    // A failed acknowledgement leaves the pending seek available for retry.
  }
}
