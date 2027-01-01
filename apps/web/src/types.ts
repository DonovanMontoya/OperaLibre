/**
 * A listener's rating of a finished book: a heart, a thumbs up, or a thumbs
 * down. The thumbs down is spelled "fine", the word 0.5.8 used for its lowest
 * answer, so older apps and servers keep reading it.
 */
export type BookRating = "loved" | "liked" | "fine";

export type Track = {
  id: string;
  title: string;
  fileName: string;
  index: number;
  durationSeconds: number | null;
  streamUrl: string;
  downloadUrl?: string;
  chapters?: Chapter[];
  metadata?: MetadataSummary;
  /** App-private file copied from the iOS/Android document picker. */
  localFilePath?: string;
};

export type Book = {
  id: string;
  title: string;
  author: string | null;
  narrator: string | null;
  durationSeconds: number | null;
  trackCount: number;
  coverArtUrl: string | null;
  coverArtContentType: string | null;
  /** Absent on older servers, Jellyfin, and device-only books. */
  hasCoverOverride?: boolean;
  description: string | null;
  genres: string[];
  tags: BookTag[];
  publishedDate: string | null;
  asin: string | null;
  /** When this book was first added to the server's library, not when it was published. */
  addedAt: string;
  /** The companion read-along follows: the primary book-kind document. */
  readingFile: ReadingFile | null;
  /**
   * Every document and picture beside the audio, each classified as the
   * book's text, a picture supplement, or a loose image. Absent on servers
   * released before companion classification, on Jellyfin, and on device
   * books.
   */
  companions?: CompanionFile[];
  syncFile: SyncFile | null;
  chapters: Chapter[];
  metadata: MetadataSummary;
  tracks: Track[];
  progress: BookProgress | null;
  /**
   * What the other listeners on this server have done with the book. Omitted
   * by Jellyfin, by device-only books, and whenever the viewer has turned
   * progress sharing off.
   */
  sharedProgress?: SharedProgress[];
  /** Device books need no server; matched server books may retain a device copy. */
  source?: "server" | "device";
  deviceBookId?: string;
  /** Cover art extracted from an imported file's tags, stored in app storage. */
  localCoverPath?: string;
  /** Receipt-bound gift map and its exact local text/audio timeline. No URLs or
   * sender identities; validated again when the local reader opens the map. */
  localSyncMap?: {
    asset: { name: string; size: number; sha256: string };
    ebook: { name: string; size: number; sha256: string };
    audio: { name: string; size: number; sha256: string; durationSeconds: number }[];
  };
  /**
   * The viewer's own playback gain for this book, as a linear multiplier of the
   * file's level. Absent on Jellyfin, on device-only books, and on OperaLibre
   * servers released before per-book volume; all of those mean unity.
   */
  volumeGain?: number;
  /**
   * Where `volumeGain` came from: the listener's own level, the suggested gain
   * from the server's loudness analysis, or neither. Absent wherever
   * `volumeGain` is, and on servers released before loudness analysis.
   */
  volumeGainSource?: VolumeGainSource;
  /** The listener's switch for the suggested gain on this book. */
  autoVolume?: boolean;
  /** Present once the server has measured the book's current audio. */
  audioAnalysis?: AudioAnalysis;
};

/** A book without its reader's progress. */
export type BookInfo = Omit<Book, "progress">;

export type VolumeGainSource = "default" | "manual" | "auto";

export type AudioFlag = "quiet" | "inconsistent" | "lopsided";

export type AudioAnalysis = {
  integratedLufs: number;
  truePeakDbtp: number;
  /** Loudest minus quietest track; absent for single-track books. */
  trackSpreadLu?: number;
  /** Absent for mono files. 60 means one channel is silent. */
  channelImbalanceDb?: number;
  louderChannel?: "left" | "right";
  flags: AudioFlag[];
  /** Linear multiplier toward the speech target; 1 when nothing is needed. */
  suggestedGain: number;
};

export type BookTag = {
  name: string;
  position: string | null;
};

export type SharedProgress = {
  userId: string;
  username: string;
  status: "notStarted" | "inProgress" | "finished";
  percentComplete: number | null;
  updatedAt: string;
  /** Their heart, thumbs up ("liked") or thumbs down ("fine"). Older servers omit it. */
  rating?: BookRating;
};

export type BookMetadataUpdate = {
  title: string;
  author: string;
  narrator: string;
  description: string;
  genres: string[];
  publishedDate: string;
  publisher: string;
  series: string;
  seriesPosition: string;
  tags: BookTag[];
  asin: string;
};

export type ReadingFile = {
  id: string;
  fileName: string;
  extension: string;
  contentType: string;
  url: string;
};

export type CompanionKind = "book" | "supplement" | "image";

export type CompanionFile = {
  id: string;
  fileName: string;
  extension: string;
  contentType: string;
  url: string;
  kind: CompanionKind;
  sizeBytes: number;
  /** App-private document copied from the native document picker. */
  localFilePath?: string;
  pageCount?: number;
  imageCount?: number;
  textCharacters?: number;
  /** The document could not be opened, so its kind is a guess from the extension. */
  unreadable?: boolean;
};

export type SyncFile = {
  readalongExportUrl?: string;
  outdated?: boolean;
  fileName: string;
  /** `sidecar` and `generated` are both forced alignments. */
  source: "sidecar" | "generated" | string;
  url: string;
  /** Absent until the server has graded this map. */
  quality?: SyncQuality;
};

/** Worst first is `failed`; a book takes its worst chapter's grade. */
export type SyncGrade = "good" | "review" | "poor" | "failed";

export type SyncQuality = {
  grade: SyncGrade;
  /** Chapters graded below good. */
  flagged: number;
};

export type SyncChapterReport = {
  index: number;
  label: string;
  startSeconds: number;
  endSeconds: number;
  /** Share of the chapter's text that is highlighted, 0 to 1. */
  textCoverage: number;
  /** Audio in the chapter that no sentence was matched to. */
  gapSeconds: number;
  skippedText: number;
  /** `failed` and `kept-previous` chapters could not be aligned on their last run; `kept-previous` still has an earlier map's sentences. */
  status: "aligned" | "empty" | "failed" | "kept-previous" | string;
  /** First line of why the chapter could not be aligned. */
  error?: string | null;
  /** The whole error, when it runs past the first line. */
  errorDetail?: string | null;
  /** Why a Poor or Failed chapter went wrong, or which automatic fix its timing came from. */
  diagnosis?: SyncDiagnosis | null;
  /** Null for a chapter with no text to align. */
  grade: SyncGrade | null;
};

/** Stable codes for why a sync or a chapter went wrong; newer servers may add more. */
export type SyncCause =
  | "runtime-crash" | "noisy-audio" | "chapter-mismatch" | "language-mismatch" | "edition-mismatch"
  | "runtime-missing" | "audio-unreadable" | "timeout" | "language-guess" | "unknown";

export type SyncDiagnosis = {
  cause: SyncCause | string;
  /** Only the measures that informed the diagnosis are present. */
  evidence: {
    heardLanguage?: string;
    /** The language recognition was told to expect: the EPUB's, or the book's override. */
    labelledLanguage?: string;
    matchingChapter?: JobChapter;
    recognizedWords?: number;
    /** Share of recognized three-word runs found in the chapter's text, 0 to 1. */
    wordsInText?: number;
    windows?: number;
    unanchoredWindows?: number;
    recognitionRetries?: number;
  };
  fix: {
    /** `auto` fixes are tried by the run itself; `suggested` ones wait for an administrator. */
    kind: "auto" | "suggested" | "none";
    action?: "retry-other-model" | "larger-model" | "match-other-chapter" | "resync-language" | string;
    attempted: boolean;
    /** The chapter's timing came from that fix. */
    applied?: boolean;
  };
};

export type SyncReport = {
  mapGeneratedAt: string | null;
  mapSize: number;
  /** `estimate` grades an existing map without re-running alignment. */
  graded: "run" | "estimate";
  grade: SyncGrade | null;
  chapters: SyncChapterReport[];
  /** The language this book's narration is recognized in instead of the EPUB's label. */
  languageOverride?: string | null;
};

/** `[startSeconds, endSeconds, offsetUtf16, lengthUtf16]` inside the fragment text. */
export type SyncWord = [number, number, number, number];

export type SyncFragment = {
  startSeconds: number;
  endSeconds: number;
  href: string;
  text: string;
  words?: SyncWord[];
};

export type SyncRecoveryGap = { startSeconds: number; endSeconds: number };

export type SyncMap = {
  version: number;
  generator?: string | null;
  generatedAt?: string | null;
  /** `sentence` for a forced alignment; absent in version 1. Anything else is not followed. */
  precision?: "sentence" | string | null;
  fragments: SyncFragment[];
  /** Hold the reader here until a later reliable sentence, without stopping audio. */
  recoveryGaps?: SyncRecoveryGap[];
  /** Set here, never by a server: opened without word timings, which come chapter by chapter. Never stored. */
  wordsOmitted?: true;
};

export type AlignmentStatus = {
  enabled: boolean;
  cliPath: string | null;
};

export type FaststartBookSummary = {
  bookId: string;
  title: string;
  pendingFiles: number;
  pendingBytes: number;
  /** Somebody's position moved recently, so the book is left for a later run. */
  inUse: boolean;
};

export type FaststartStatus = {
  enabled: boolean;
  ffmpegPath: string | null;
  ffprobePath: string | null;
  /** Without ffprobe a conversion is only checked by container layout and size. */
  verificationLimited: boolean;
  mp4Files: number;
  optimizedFiles: number;
  pendingFiles: number;
  unreadableFiles: number;
  pendingBytes: number;
  books: FaststartBookSummary[];
  activeJobId: string | null;
};

export type BookProgress = {
  status: "notStarted" | "inProgress" | "finished";
  /** Explicit reader choice; null/undefined means infer completion from position. */
  finishedOverride?: boolean | null;
  bookPositionSeconds: number;
  durationSeconds: number | null;
  remainingSeconds: number | null;
  percentComplete: number | null;
  updatedAt: string;
  /** Client-only provenance for a locally summarized checkpoint; null means no known server revision. */
  serverUpdatedAt?: string | null;
  /** Original base of a pending edit when only its shelf summary is available. */
  baseUpdatedAt?: string;
};

export type Chapter = {
  id: string;
  title: string;
  trackId: string;
  trackIndex: number;
  startSeconds: number;
  endSeconds: number | null;
  source: string;
};

export type MetadataSummary = {
  album?: string | null;
  subtitle?: string | null;
  publisher?: string | null;
  publishedDate?: string | null;
  description?: string | null;
  language?: string | null;
  series?: string | null;
  seriesPosition?: string | null;
  genres?: string[];
  rawFields?: MetadataField[];
};

export type MetadataField = {
  key: string;
  value: string;
  description: string | null;
};

export type Progress = {
  bookId: string;
  trackId: string;
  positionSeconds: number;
  bookPositionSeconds: number;
  durationSeconds: number | null;
  updatedAt: string;
  /** Present only on a checkpoint PUT response; false means the server retained its copy. */
  accepted?: boolean;
  /** Identifies ordered checkpoints created by this local journal. */
  recording?: { id: string; sequence: number; editId?: string; parentEditId?: string; branchId?: string; priorBranches?: Record<string, number>; deliberate?: boolean };
  /** Device-only journal metadata; never compare a pending device clock to a server revision. */
  syncStatus?: "pending" | "synced";
  baseUpdatedAt?: string;
  acknowledgedUpdatedAt?: string;
  localUpdatedAt?: string;
  /** Local ownership; a fetched recording identifier must never be inherited. */
  localRecordingId?: string;
  localWriterId?: string;
  /**
   * The unanswered deliberate seek this position follows: the edit that made it
   * and where it aimed. Kept with the position because localStorage can refuse
   * the seek's own record while IndexedDB still takes the checkpoint.
   */
  unansweredSeek?: { editId: string; targetBookPosition: number | null };
  /** Explicit reader choice; null/undefined means infer completion from position. */
  finishedOverride?: boolean | null;
};

export type LibationAccount = {
  id: string;
  accountId: string;
  name: string | null;
  locale: string;
  scanLibrary: boolean;
  authenticated: boolean;
  managed: boolean;
  connectionState: "connected" | "needs_sign_in" | "signing_in" | "error" | string;
  lastSuccessfulAuth: string | null;
  lastSuccessfulRefresh: string | null;
  lastError: string | null;
  addedBy: string | null;
  addedAt: string | null;
};

export type LibationStatus = {
  enabled: boolean;
  cliPath: string | null;
  libationFilesDir: string | null;
  libraryRoot: string;
  accounts: LibationAccount[];
  authenticated: boolean;
  message: string | null;
  autoRefreshHours: number | null;
  manualRefreshesPerHour: number;
  lastSuccessfulRefresh?: number | null;
  autoImportAccountIds?: string[];
  pendingLogin?: LibationLoginStarted | null;
};

export type LibationLoginStarted = {
  sessionId: string;
  profileId: string;
  loginUrl: string;
  expiresAt: number;
};

export type LibationSetup = {
  checks: { id: string; label: string; ready: boolean; message: string; }[];
  canSignIn: boolean;
  busy: boolean;
};

export type LibroImportStatus = {
  folder: string | null;
  lastChecked: string | null;
  error: string | null;
  job: JobStatus | null;
  items: {
    name: string;
    status: "waiting" | "imported" | "review" | "missing";
    detail: string;
    importedAt: string | null;
  }[];
};

export type LibroAccountSummary = { email: string; nickname?: string; syncedAt: string | null };

export type LibroAccountStatus = {
  accounts?: LibroAccountSummary[];
  connected: boolean;
  email: string | null;
  syncedAt: string | null;
  jobs: JobStatus[];
  books: {
    accountEmail?: string;
    isbn: string;
    title: string;
    authors: string[];
    cover_url: string | null;
    audiobook_info: { narrators: string[]; duration: number | null };
    description: string;
    localBookId: string | null;
  }[];
};

export type LibationBook = {
  catalogId: string;
  profileId: string;
  profileName: string;
  accountId: string | null;
  asin: string;
  title: string;
  subtitle: string | null;
  authors: string | null;
  narrators: string | null;
  lengthMinutes: number | null;
  description: string | null;
  publisher: string | null;
  bookStatus: string | null;
  pdfStatus: string | null;
  contentType: string | null;
  locale: string | null;
  lastDownloaded: string | null;
  isAudiblePlus: boolean;
  coverArtUrl: string | null;
  localBookId: string | null;
};

export type LibationAccess = "direct" | "approval";

export type LibationAccessStatus = {
  enabled: boolean;
  libationAccess: LibationAccess;
  autoRefreshHours: number | null;
  manualRefreshesPerHour: number;
};

export type LibationDownloadRequest = {
  id: string;
  userId: string;
  username: string;
  asin: string;
  profileId: string | null;
  profileName: string | null;
  catalogId: string | null;
  title: string;
  status: "pending" | "approved" | "rejected" | string;
  requestedAt: string;
  decidedAt: string | null;
  decidedBy: string | null;
  jobId: string | null;
};

/** What a running job says it is doing, for a progress display. */
export type JobProgress = {
  /** One short line written for whoever started the job, not for an operator. */
  step: string;
  /** 0-1 where the job can estimate it. */
  fraction: number | null;
  /** Whole units of work finished and expected, where the job counts them. */
  completed: number | null;
  total: number | null;
};

export type JobStatus = {
  id: string;
  kind: string;
  targetId: string | null;
  status: "running" | "completed" | "failed" | string;
  startedAt: string;
  /** When a queued job began doing work. Older servers may omit it. */
  runningAt?: string | null;
  queuePosition?: number | null;
  pauseRequested?: boolean;
  finishedAt: string | null;
  exitCode: number | null;
  output: string;
  error: string | null;
  /** Only set while the job runs; cleared once it has a result. */
  progress?: JobProgress | null;
  /** Sync jobs that re-run only some chapters. Absent for a whole-book sync. */
  chapters?: JobChapter[];
  /** Chapters a completed sync could not align. */
  failedChapters?: JobChapter[];
  /** Why a failed sync stopped. */
  cause?: SyncCause | string | null;
  /** For a `language-mismatch` failure, the language the narration was heard in. */
  heardLanguage?: string | null;
};

export type JobChapter = {
  /** The chapter's `index` in the sync report. */
  index: number;
  label: string;
  /** Why a chapter in `failedChapters` could not be aligned. */
  cause?: SyncCause | string | null;
};

export type JobCreated = {
  jobId: string;
};

export type UpdateChannel = "stable" | "nightly";

/** The two servers that run on the same data: the standard one, and the one written in Blood. */
export type ServerEngine = "rust" | "blood";

/** The server a release offers to change to, which older servers do not know of. */
export type OtherServer = {
  engine: ServerEngine;
  version: string;
  canSwitch: boolean;
  message: string | null;
};

export type UpdateStatus = {
  engine?: ServerEngine;
  otherServer?: OtherServer | null;
  channel?: UpdateChannel;
  currentChannel?: UpdateChannel;
  lastUpdateResult?: string | null;
  currentVersion: string;
  latestVersion: string;
  updateAvailable: boolean;
  canAutoUpdate: boolean;
  platform: string | null;
  releaseUrl: string;
  publishedAt: string | null;
  notes: string | null;
  message: string | null;
};

export type UpdateInstallStarted = {
  version: string;
  restarting: boolean;
};

export type FrontendUpdateStatus = {
  currentVersion: string;
  latestVersion: string;
  updateAvailable: boolean;
  canAutoUpdate: boolean;
  releaseUrl: string;
  publishedAt: string | null;
  notes: string | null;
  message: string | null;
};

export type SyncAddonStatus = {
  id: "readalong-sync";
  installed: boolean;
  enabled: boolean;
  managed: boolean;
  canToggle?: boolean;
  installedVersion: string | null;
  latestVersion: string | null;
  updateAvailable: boolean;
  canInstall: boolean;
  packageBytes: number | null;
  releaseUrl: string | null;
  cliPath: string | null;
  message: string | null;
};

export type AuthUser = {
  /** Jellyfin download permission; unknown cached accounts must refresh first. */
  canDownload?: boolean;
  id: string;
  username: string;
  isAdmin: boolean;
  isOwner: boolean;
  canApproveLibationRequests: boolean;
  allowedBookIds: string[] | null;
  libationAccess: LibationAccess;
  /** Absent on servers released before progress sharing; treated as sharing. */
  shareProgress?: boolean;
  /**
   * Absent on servers released before the finish feed. Both default to on, so
   * a listener who is already sharing keeps the behaviour they would expect
   * rather than silently opting out of a feature they never saw.
   */
  announceFinishes?: boolean;
  notifyFinishes?: boolean;
  /**
   * The chosen picture's id, `null` for the initial. Absent where pictures
   * cannot be saved; see `supportsAvatars`.
   */
  avatar?: string | null;
  createdAt: string;
};

/** One "so-and-so finished X" entry in the shared activity feed. */
export type FinishEvent = {
  id: string;
  userId: string;
  username: string;
  bookId: string;
  bookTitle: string;
  finishedAt: string;
  /** False once the viewer has marked the feed read past this entry. */
  unseen: boolean;
};

export type FinishFeed = {
  entries: FinishEvent[];
  unseenCount: number;
  /** Send back to mark the feed read. Null when the feed is empty. */
  latestId: string | null;
};

export type ServerType = "operalibre" | "jellyfin";

export type AuthStatus = {
  setupRequired: boolean;
  /** True when the server requires the one-time console token for setup (`proxy` deployments). */
  setupTokenRequired?: boolean;
  /** True when this client must complete setup from the server machine instead. */
  setupLocalOnly?: boolean;
  user: AuthUser | null;
  /** Absent when connected to a server released before media tokens. */
  mediaToken?: string | null;
};

export type LoginResponse = {
  token: string;
  /** Absent when connected to a server released before media tokens. */
  mediaToken?: string;
  user: AuthUser;
};

export type ProfileStats = {
  totalHoursRead: number;
  booksFinished: number;
  totalTracksCompleted: number;
  currentStreakDays: number;
  longestStreakDays: number;
  avgDailyMinutes: number;
  lastListenedAt: string | null;
  favoriteNarrator: string | null;
  favoriteGenre: string | null;
  daysActive: number;
  memberSince: string;
  streakCalendar: StreakDay[];
  recentBooks: ProfileRecentBook[];
  /** First day the server measured listening, as YYYY-MM-DD. */
  measuringSince: string | null;
};

export type StreakDay = {
  date: string;
  minutes: number;
};

export type ProfileRecentBook = {
  id: string;
  title: string;
  coverArtUrl: string | null;
  hoursRead: number;
  finished: boolean;
  updatedAt: string;
};
