import type { Progress } from "./types";

type ProgressSaveResult = { attempted: Progress; saved: Progress };
export type LibraryProgressReplay = (ProgressSaveResult & { acknowledgements: ProgressSaveResult[] }) | null;

export type PendingSeek = { trackId: string; positionSeconds: number };
/** A place in a file, and when (`performance.now()`) it was known to be right. */
export type KnownPlace = PendingSeek & { at: number };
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
  /** Sent again by itself, on the route that only takes a place it can order. */
  resend?: boolean;
  /** The playback rate when this save was queued. */
  speed?: number;
  /** Runs when the server answers this save or one that replaced it. */
  onServerResponse?: (saved: Progress) => void;
};
