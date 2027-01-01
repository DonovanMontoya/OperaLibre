import type { AuthUser, Book, BookProgress, LoginResponse, Progress } from "./types";

export type ProgressWrite = Pick<Progress, "trackId" | "positionSeconds" | "bookPositionSeconds" | "durationSeconds">
  & Partial<Pick<Progress, "updatedAt" | "baseUpdatedAt" | "recording">>;
export type ProgressWriteOptions = {
  isPaused?: boolean;
  intentionalRegression?: boolean;
  intentionalSeek?: boolean;
  signal?: AbortSignal;
  /** A save the app sends again by itself. Servers that could not refuse an outdated one do not know the route. */
  resend?: boolean;
  /**
   * Let the save outlive a closing page. Browsers cap all outstanding
   * keepalive bodies together at 64 KB and keep a timed-out one open, so only
   * the save queued when the page hides or closes asks for it.
   */
  keepalive?: boolean;
  /** The playback rate when this checkpoint was queued, not when it is sent. */
  speed?: number;
};

/** The client contract. Server protocols and credential formats stay in adapters. */
export interface ServerBackend {
  login(username: string, password: string): Promise<LoginResponse>;
  logout(): Promise<unknown>;
  user(): Promise<AuthUser>;
  books(): Promise<Book[]>;
  progress(bookId: string, timeoutMs?: number): Promise<Progress | null>;
  freshProgress(book: Book, timeoutMs?: number): Promise<Progress | null>;
  saveProgress(bookId: string, progress: ProgressWrite, options?: ProgressWriteOptions): Promise<Progress>;
  completion(book: Book, finished: boolean, progress?: ProgressWrite): Promise<BookProgress>;
  mediaPath(path: string, token: string | null): string;
}
