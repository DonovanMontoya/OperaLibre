import type { Progress } from "./types";
import type { progressSeekOptions } from "./progressSeekIntent";

type ProgressSaveResult = { attempted: Progress; saved: Progress };
export type LibraryProgressReplay = (ProgressSaveResult & { acknowledgements: ProgressSaveResult[] }) | null;

export type PendingSeek = { trackId: string; positionSeconds: number };
export type QueuedProgressSave = {
  bookId: string;
  progress: Progress;
  isPaused: boolean;
  intentionalSeekGeneration: number;
  /**
   * A seek CarPlay made. It takes no number from the phone's own count, which
   * would leave the phone's next seek looking already acknowledged.
   */
  carSeek?: boolean;
  seekIntentId?: string;
  // Whether the seek behind that generation also went backwards far enough to
  // need the server's near-zero reset guard lifted (see
  // shouldFlagIntentionalRegression). Decided when the save is queued, from
  // the seek's own target rather than from whatever the clock reads later.
  intentionalRegression: boolean;
  /** Queued by a page hide or close, which may be the last chance to send it. */
  keepalive?: boolean;
  /** The playback rate when this save was queued. */
  speed?: number;
  /** Runs when the server answers this save or one that replaced it. */
  onServerResponse?: (saved: Progress) => void;
};

/** Hands a save that got no answer to the retry in useProgressSync. */
export type RetryProgress = (progress: Progress, scope: string, error: unknown, serverRevision: string | undefined,
  seek?: ReturnType<typeof progressSeekOptions> | null, seekIntentId?: string) => void;
