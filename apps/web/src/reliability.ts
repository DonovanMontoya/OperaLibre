import type { BookProgress, Progress, ServerType } from "./types";

const PROGRESS_CHECKPOINT_PREFIX = "operalibre.progressCheckpoint.v1";

type ProgressStorage = Pick<Storage, "getItem" | "setItem">;

export function serverStorageKey(serverType: ServerType, serverUrl: string): string {
  const value = `${serverType}:${serverUrl.toLowerCase()}`;
  let hash = 0x811c9dc5;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193);
  }
  return `${serverType}-${(hash >>> 0).toString(16).padStart(8, "0")}`;
}

export function progressTimestamp(value: string): number {
  const numeric = Number(value);
  if (Number.isFinite(numeric)) {
    return numeric < 1_000_000_000_000 ? numeric * 1000 : numeric;
  }
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : 0;
}

/**
 * Offset from UTC in minutes, east positive — the negation of the sign
 * JavaScript uses. The server buckets listening activity by calendar day, and
 * without this an evening session west of UTC is filed under tomorrow.
 */
export function tzOffsetMinutes(now: Date = new Date()): number {
  const offset = -now.getTimezoneOffset();
  return Number.isFinite(offset) ? offset : 0;
}

function progressCheckpointKey(serverKey: string, userId: string, bookId: string): string {
  return [PROGRESS_CHECKPOINT_PREFIX, serverKey, userId, bookId]
    .map((part) => encodeURIComponent(part))
    .join(".");
}

function isProgress(value: unknown): value is Progress {
  if (!value || typeof value !== "object") return false;
  const progress = value as Partial<Progress>;
  return typeof progress.bookId === "string"
    && typeof progress.trackId === "string"
    && Number.isFinite(progress.positionSeconds)
    && Number.isFinite(progress.bookPositionSeconds)
    && (progress.durationSeconds === null || Number.isFinite(progress.durationSeconds))
    && typeof progress.updatedAt === "string"
    && (
      progress.finishedOverride === undefined
      || progress.finishedOverride === null
      || typeof progress.finishedOverride === "boolean"
    );
}

/**
 * A synchronous, media-independent playback checkpoint. IndexedDB and the
 * server remain the long-term copies; this small journal survives a page being
 * killed before either asynchronous write finishes.
 */
export function writeProgressCheckpoint(
  storage: ProgressStorage,
  serverKey: string,
  userId: string,
  progress: Progress
): boolean {
  try {
    storage.setItem(
      progressCheckpointKey(serverKey, userId, progress.bookId),
      JSON.stringify(progress)
    );
    return true;
  } catch {
    // Storage can be unavailable in private browsing or under quota pressure.
    return false;
  }
}

function randomProgressId(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)),
    value => value.toString(16).padStart(2, "0")).join("");
}

// A reload creates a new writer but can still replay an earlier edit verbatim.
let writerId: string | undefined;
function localWriterId(): string {
  return writerId ??= randomProgressId();
}

export function fromOtherProgressWriter(progress: Progress | null): boolean {
  return !!progress?.localWriterId && progress.localWriterId !== localWriterId();
}

// Only the next edit of our last issued tip may stay on its branch. A stale
// read in this window forks just like a second window or a cold start.
let lastIssuedEdit: string | undefined;
function newProgressRecording(): NonNullable<Progress["recording"]> {
  const id = randomProgressId();
  lastIssuedEdit = id;
  return { id, sequence: 1, editId: id, branchId: id };
}

function ownedProgressRecording(progress: Progress | null): Progress["recording"] {
  const recording = progress?.recording;
  return recording && recording.id === progress.localRecordingId
    && /^[a-f0-9]{32}$/i.test(recording.id)
    && Number.isSafeInteger(recording.sequence) && recording.sequence > 0
    ? recording : undefined;
}

export function identifyProgressRecording(progress: Progress): Progress {
  if (ownedProgressRecording(progress)) return progress;
  const recording = newProgressRecording();
  return { ...progress, recording, localRecordingId: recording.id, localWriterId: localWriterId() };
}

/** Journal the wire identity before sending, without replacing an intervening edit. */
export function journalProgressAttempt(storage: ProgressStorage, serverKey: string, userId: string,
  attempted: Progress, observed: Progress | null): boolean {
  const current = readProgressCheckpoint(storage, serverKey, userId, attempted.bookId);
  return progressAfterSave(current, observed, attempted) === attempted
    && writeProgressCheckpoint(storage, serverKey, userId, attempted);
}

export function readProgressCheckpoint(
  storage: ProgressStorage,
  serverKey: string,
  userId: string,
  bookId: string
): Progress | null {
  try {
    const parsed = JSON.parse(
      storage.getItem(progressCheckpointKey(serverKey, userId, bookId)) ?? "null"
    ) as unknown;
    return isProgress(parsed) && parsed.bookId === bookId ? parsed : null;
  } catch {
    return null;
  }
}

/**
 * Which book the shelf should reopen on. Progress timestamps arrive as epoch
 * seconds as well as ISO strings, so they must go through progressTimestamp —
 * `new Date("1783894082")` is Invalid Date, and a NaN comparator leaves the
 * list in library order, handing the play bar whichever book sorts first.
 */
function mostRecentlyListenedBookId(
  books: Array<{ id: string; progress?: { updatedAt: string } | null }>
): string | null {
  return books
    .filter((book) => book.progress?.updatedAt)
    .sort(
      (a, b) =>
        progressTimestamp(b.progress!.updatedAt) - progressTimestamp(a.progress!.updatedAt)
    )[0]?.id ?? null;
}

export function resolveBookId(
  books: Array<{ id: string; progress?: { updatedAt: string } | null }>,
  preferredId: string | null,
  fallbackId: string | null = null
): string | null {
  if (preferredId && books.some((book) => book.id === preferredId)) {
    return preferredId;
  }
  if (fallbackId && books.some((book) => book.id === fallbackId)) {
    return fallbackId;
  }
  return mostRecentlyListenedBookId(books) ?? books[0]?.id ?? null;
}

/**
 * Restore only a real, unfinished playback session. Library selection and
 * playback ownership are intentionally separate: a finished or removed book
 * may remain selected on the shelf without occupying the Reading tab.
 */
export function resolveActivePlaybackBookId(
  books: Array<{
    id: string;
    tracks: Array<unknown>;
    progress?: { status: string } | null;
  }>,
  preferredId: string | null,
  // While audio is actually running, a listing that calls the book finished
  // (a stale summary, or the final-position save landing mid-refresh) must not
  // tear the session down under the listener. Only its disappearance from the
  // library can end a playing session.
  isPlaying = false
): string | null {
  if (!preferredId) return null;
  const book = books.find((candidate) => candidate.id === preferredId);
  if (!book || book.tracks.length === 0) return null;
  return isPlaying || book.progress?.status !== "finished" ? book.id : null;
}

/**
 * The library listing embeds each book's server-side progress summary. It has
 * no track id, but resolveProgressLocation can map the whole-book offset, so
 * it works as a resume point when `/progress` itself cannot be fetched — the
 * exact state of a reinstalled app whose local copies were wiped.
 */
export function progressFromBookSummary(
  bookId: string,
  summary:
    | { status: string; bookPositionSeconds: number; durationSeconds: number | null; updatedAt: string; serverUpdatedAt?: string | null; baseUpdatedAt?: string }
    | null
    | undefined
): Progress | null {
  if (!summary || summary.status === "notStarted") return null;
  return {
    bookId,
    trackId: "",
    positionSeconds: 0,
    bookPositionSeconds: Math.max(0, summary.bookPositionSeconds),
    durationSeconds: summary.durationSeconds,
    updatedAt: summary.updatedAt,
    ...(summary.baseUpdatedAt !== undefined || (summary.serverUpdatedAt !== undefined && summary.serverUpdatedAt !== summary.updatedAt)
      ? { baseUpdatedAt: summary.baseUpdatedAt ?? summary.serverUpdatedAt ?? "",
          acknowledgedUpdatedAt: summary.serverUpdatedAt ?? undefined }
      : {})
  };
}

/**
 * Whether the shelf's primary action is a resume rather than a fresh start.
 * The button already labels itself "Resume · 6h 32m left" from this same
 * summary, so the handler has to read it the same way — otherwise the promise
 * on the button and the position it opens disagree.
 */
export function shouldResumeSavedPosition(
  summary: { status: string; bookPositionSeconds: number } | null | undefined
): boolean {
  return !!summary && summary.status === "inProgress" && summary.bookPositionSeconds > 0;
}

export function freshestProgress(
  ...candidates: Array<Progress | null | undefined>
): Progress | null {
  const available = candidates.filter((value): value is Progress => !!value);
  // Acknowledgements retain the device recording time so an older pending
  // cache/native mirror cannot outrank its own accepted server revision.
  const acknowledgedAt = Math.max(0, ...available
    .filter((value) => value.syncStatus === "synced" && value.localUpdatedAt)
    .map((value) => progressTimestamp(value.localUpdatedAt!)));
  const pending = available.filter((value) => value.syncStatus === "pending"
    && progressTimestamp(value.localUpdatedAt ?? value.updatedAt) > acknowledgedAt);
  if (pending.length) {
    return pending.sort((a, b) => progressTimestamp(b.localUpdatedAt ?? b.updatedAt)
      - progressTimestamp(a.localUpdatedAt ?? a.updatedAt))[0];
  }
  return available.filter((value) => value.syncStatus !== "pending")
    .sort((a, b) => progressTimestamp(b.updatedAt) - progressTimestamp(a.updatedAt))[0] ?? null;
}

/** Preserve the causal baseline until this device's mutation is acknowledged. */
export function pendingProgress(
  progress: Progress, previous: Progress | null, serverUpdatedAt?: string, intentionalSeek = false,
  seekTarget?: number, seenFinishedMark = 0
): Progress {
  // Both candidates are server revisions. Device recording times must never
  // supply a causal base, even when the shelf displays a local checkpoint.
  const previousAcknowledged = previous?.acknowledgedUpdatedAt
    ?? (previous?.syncStatus === "synced" ? previous.updatedAt : undefined);
  const acknowledgedUpdatedAt = previousAcknowledged === undefined
    || (serverUpdatedAt !== undefined && progressTimestamp(serverUpdatedAt) > progressTimestamp(previousAcknowledged))
    ? serverUpdatedAt : previousAcknowledged;
  const inheritedBase = previous?.syncStatus
    ? previous.baseUpdatedAt ?? (previous.syncStatus === "synced" ? previous.updatedAt : undefined)
    : serverUpdatedAt ?? (previous ? undefined : "");
  const previousRecording = ownedProgressRecording(previous);
  const inheritedRecording = previousRecording
    && previousRecording.sequence < Number.MAX_SAFE_INTEGER ? previousRecording : null;
  let recording: NonNullable<Progress["recording"]>;
  if (inheritedRecording) {
    const editId = randomProgressId();
    const continues = inheritedRecording.editId === lastIssuedEdit && inheritedRecording.branchId;
    let priorBranches = previous?.syncStatus === "pending" ? inheritedRecording.priorBranches : undefined;
    if (!continues && inheritedRecording.branchId) {
      priorBranches = { ...priorBranches, [inheritedRecording.branchId]: inheritedRecording.sequence };
    }
    recording = { id: inheritedRecording.id, sequence: inheritedRecording.sequence + 1,
      parentEditId: inheritedRecording.editId ?? inheritedRecording.id, editId,
      branchId: continues || editId, priorBranches };
    lastIssuedEdit = editId;
  } else {
    recording = newProgressRecording();
  }
  const unansweredSeek = intentionalSeek
    ? { editId: recording.editId!, targetBookPosition: seekTarget ?? null, ...(seenFinishedMark ? { seenFinishedMark } : {}) }
    : previous?.syncStatus === "pending" ? previous.unansweredSeek : undefined;
  return {
    ...progress,
    unansweredSeek,
    syncStatus: "pending",
    // A rejected checkpoint may know the new revision without its engine
    // having adopted that position. Automatic/native updates retain the old
    // base; only a new listener seek may deliberately build on the reply.
    baseUpdatedAt: intentionalSeek ? acknowledgedUpdatedAt ?? inheritedBase : inheritedBase,
    acknowledgedUpdatedAt,
    recording,
    localRecordingId: recording.id,
    localWriterId: localWriterId(),
    localUpdatedAt: new Date(Math.max(progressTimestamp(progress.updatedAt),
      progressTimestamp(previous?.localUpdatedAt ?? "0") + 1)).toISOString()
  };
}

/** The finished mark on a book: 0 for none, 1 for one the server gave no name, otherwise its finishedMarkedAt. */
export function finishedMark(progress: Pick<BookProgress, "finishedOverride" | "finishedMarkedAt"> | null | undefined): number {
  return progress?.finishedOverride === true ? progress.finishedMarkedAt ?? 1 : 0;
}

export function serverRevisionFromSummary(summary: Pick<BookProgress, "updatedAt" | "serverUpdatedAt"> | null | undefined): string | undefined {
  return summary?.serverUpdatedAt === undefined ? summary?.updatedAt : summary.serverUpdatedAt ?? undefined;
}

export function syncedProgress(progress: Progress, localUpdatedAt = new Date().toISOString(), attempted?: Progress | null): Progress {
  const owned = progress.accepted === true && progress.recording
    && progress.recording.id === attempted?.localRecordingId
    && progress.recording.sequence === attempted.recording?.sequence
    && (!progress.recording.editId || progress.recording.editId === attempted.recording?.editId);
  return { ...progress, localRecordingId: owned ? attempted.localRecordingId : undefined,
    localWriterId: owned ? attempted.localWriterId : undefined,
    syncStatus: "synced", baseUpdatedAt: progress.updatedAt,
    acknowledgedUpdatedAt: progress.updatedAt, localUpdatedAt };
}

/** Only adopting a position in the player lets its next tick use that revision. */
export function adoptedProgressBaseline(progress: Progress | null, fromServer: boolean): Progress | null {
  if (!progress) return null;
  // A shelf fallback has no track ID. Its display clock can come from an
  // offline edit even when the position was actually adopted by the player.
  if (!progress.trackId && progress.baseUpdatedAt !== undefined) return { ...progress, syncStatus: "pending" };
  if (progress.syncStatus === "synced") return { ...progress, baseUpdatedAt: progress.updatedAt };
  return fromServer ? syncedProgress(progress) : progress;
}

/** Old unmarked journals keep their timestamp fallback; acknowledged copies never need a replay. */
export function progressNeedsSync(local: Progress | null, server: { updatedAt: string } | null | undefined): boolean {
  if (!local || local.syncStatus === "synced") return false;
  return local.syncStatus === "pending" || !server
    || progressTimestamp(local.updatedAt) > progressTimestamp(server.updatedAt);
}

/** Any reply to a seek, refusals included, settles it for the edits made since. */
function withoutAnsweredSeek(local: Progress, attempted: Progress): Progress {
  return local.unansweredSeek && local.unansweredSeek.editId === attempted.unansweredSeek?.editId
    ? { ...local, unansweredSeek: undefined } : local;
}

/** A recording can fork after seeing another branch, even in the same tab. */
export function recordingIncludesBranch(
  recording: NonNullable<Progress["recording"]>, prior: NonNullable<Progress["recording"]>
): boolean {
  return !!prior.branchId && recording.id === prior.id && (
    recording.branchId === prior.branchId
    || (!!prior.editId && recording.parentEditId === prior.editId)
    || (recording.priorBranches?.[prior.branchId] ?? 0) >= prior.sequence
  );
}

/**
 * A successful earlier save advances the baseline of edits queued behind it,
 * not their position. The server's explicit `accepted` flag is the signal: it
 * may have normalized the position it stored (a media clock past the track's
 * tagged end is clamped), and the new revision is still the one queued edits
 * descend from.
 */
export function rebasePendingProgress(current: Progress, attempted: Progress, saved: Progress): Progress {
  const local = withoutAnsweredSeek(current, attempted);
  if (saved.accepted !== true || local.syncStatus !== "pending" || local.baseUpdatedAt !== attempted.baseUpdatedAt
    || saved.trackId !== attempted.trackId) return local;
  const previousRecording = ownedProgressRecording(local);
  const receipt = saved.recording;
  if (previousRecording?.branchId && receipt?.branchId) {
    if (!recordingIncludesBranch(previousRecording, receipt)
      && (receipt.deliberate || local.localWriterId !== attempted.localWriterId)) return local;
  }
  // Recovery can read an older journal when cache reads or journal writes
  // fail. An actual accepted receipt orders its newer edit after that save.
  let recording = previousRecording;
  if (recording && receipt?.id === recording.id && recording.sequence <= receipt.sequence) {
    recording = receipt.sequence < Number.MAX_SAFE_INTEGER
      ? { ...recording, sequence: receipt.sequence + 1, parentEditId: receipt.editId ?? receipt.id }
      : newProgressRecording();
  }
  return { ...local, baseUpdatedAt: saved.updatedAt, acknowledgedUpdatedAt: saved.updatedAt,
    ...(recording ? { recording, localRecordingId: recording.id } : {}) };
}

/** Matches the server's PROGRESS_NEAR_ZERO_SECONDS. */
export const NEAR_ZERO_PROGRESS_SECONDS = 60;
export const PROGRESS_RESET_GUARD_SECONDS = 300;

function isSameProgressRevision(left: Progress, right: Progress): boolean {
  return left.updatedAt === right.updatedAt
    && left.localUpdatedAt === right.localUpdatedAt
    && left.recording?.id === right.recording?.id
    && left.recording?.sequence === right.recording?.sequence
    && left.recording?.editId === right.recording?.editId
    && left.trackId === right.trackId
    && left.positionSeconds === right.positionSeconds
    && left.bookPositionSeconds === right.bookPositionSeconds;
}

/**
 * Reconcile an asynchronous save response with the synchronous checkpoint.
 * If the checkpoint still matches the request, the response is authoritative
 * even when its timestamp is older: the server may have rejected a stale or
 * regressive write, or capped a future-skewed device clock. A genuinely newer
 * local checkpoint still wins while the request is in flight.
 */
export function progressAfterSave(
  local: Progress | null,
  attempted: Progress | null,
  saved: Progress
): Progress {
  if (!local || (attempted && isSameProgressRevision(local, attempted))) return saved;
  // A different synchronous checkpoint was created after this request was
  // queued. Request completion time is not mutation order, so even a newer
  // server-issued revision must not replace that later local position.
  return local;
}

/**
 * Whether a session returning to the foreground should quietly adopt the
 * server's copy — the position another device recorded while this app was in
 * the background. Deliberately conservative: the caller only asks while
 * playback is paused and no local save is pending, and this adopts nothing
 * unless the server's revision is strictly newer AND the position materially
 * differs. Within the slack the local player is already in the right place,
 * and moving it would make a paused clock twitch for no benefit. A newer
 * server copy that is *behind* is adopted too: it can only be another
 * device's deliberate rewind or restart, which the server's own regression
 * guards have already vetted.
 */
export function adoptableServerProgress(
  local: Progress | null,
  server: Progress | null
): Progress | null {
  if (!server) return null;
  if (!local) return server;
  if (local.syncStatus === "pending") return null;
  if (progressTimestamp(server.updatedAt) <= progressTimestamp(local.updatedAt)) {
    return null;
  }
  return Math.abs(server.bookPositionSeconds - local.bookPositionSeconds)
    > FOREGROUND_ADOPTION_SLACK_SECONDS
    ? server
    : null;
}

/** Mirrors the server's PROGRESS_AUTOMATIC_REGRESSION_SLACK_SECONDS. */
const FOREGROUND_ADOPTION_SLACK_SECONDS = 2;

/**
 * Whether the server kept its own copy over a save — typically the checkpoint
 * a pause wrote just before the app was backgrounded, suspended with the
 * WebView and delivered on return after another device moved on, or that
 * position re-stamped on resume and refused as a regression. Healing the
 * checkpoint with that answer leaves the player on the refused position, so
 * foreground adoption has to measure the server against the refused save
 * rather than the healed checkpoint, which already matches the server.
 */
export function saveWasOverruled(attempted: Progress, saved: Progress): boolean {
  return Math.abs(saved.bookPositionSeconds - attempted.bookPositionSeconds)
    > FOREGROUND_ADOPTION_SLACK_SECONDS;
}

/**
 * Whether a deliberate seek also needs the server's reset guard lifted.
 * `intentionalSeek` alone already lets a write move backwards; only
 * `intentionalRegression` lets a near-zero position replace substantial
 * progress. Sending both for every seek meant a +30 s tap armed the reset
 * guard for the next write, and a stale near-zero clock that followed it
 * became the authoritative copy. So the guard is lifted only when the seek
 * itself went near the start, or behind the position the server last
 * acknowledged — a forward tap never lifts it.
 */
export function shouldFlagIntentionalRegression(
  seekTargetBookPosition: number | null | undefined,
  acknowledgedServerBookPosition: number | null | undefined
): boolean {
  if (seekTargetBookPosition === null || seekTargetBookPosition === undefined) {
    return false;
  }
  if (!Number.isFinite(seekTargetBookPosition)) return false;
  if (seekTargetBookPosition < NEAR_ZERO_PROGRESS_SECONDS) return true;
  return (
    acknowledgedServerBookPosition !== null &&
    acknowledgedServerBookPosition !== undefined &&
    Number.isFinite(acknowledgedServerBookPosition) &&
    seekTargetBookPosition < acknowledgedServerBookPosition
  );
}

/**
 * Whether an `ended` event can be trusted as the end of the track. A stream
 * cut short by the network (a truncated response, a proxy timeout) ends the
 * element too, and advancing on it would mark the book finished with an hour
 * unheard. A truncated stream ends with the clock well short of the length
 * the element itself declared; that is the only comparison made. The
 * catalogue's tag-derived estimate is not a substitute: for a VBR MP3
 * without a Xing header it runs minutes past the real length, and measuring
 * against it stopped every track "early" instead of advancing.
 */
export function endedShortOfTrack(
  currentTimeSeconds: number,
  elementDurationSeconds: number | null | undefined,
  toleranceSeconds = 60
): boolean {
  if (
    elementDurationSeconds === null ||
    elementDurationSeconds === undefined ||
    !Number.isFinite(elementDurationSeconds) ||
    elementDurationSeconds <= 0 ||
    !Number.isFinite(currentTimeSeconds)
  ) {
    return false;
  }
  return elementDurationSeconds - currentTimeSeconds > toleranceSeconds;
}

/**
 * A local copy at the very start of the book that outranks substantial server
 * progress by timestamp alone is the signature of a device that once failed
 * to restore and then persisted near-zero. A listener who deliberately
 * started over synced that restart to the server too, so the two copies
 * agree and this never fires. Preferring the server's position here can only
 * discard a restart-to-zero — never real listening.
 */
export function isSuspectProgressReset(
  local: Progress | null | undefined,
  reference: Progress | null | undefined
): boolean {
  return (
    !!local &&
    !!reference &&
    local.bookPositionSeconds < NEAR_ZERO_PROGRESS_SECONDS &&
    reference.bookPositionSeconds - local.bookPositionSeconds > PROGRESS_RESET_GUARD_SECONDS
  );
}

/** Recover from a changed/missing track id using the durable whole-book offset. */
export function resolveProgressLocation(
  tracks: Array<{ id: string; durationSeconds: number | null }>,
  progress: Progress | null
): { trackId: string; positionSeconds: number } | null {
  if (!tracks.length) return null;
  if (!progress) return { trackId: tracks[0].id, positionSeconds: 0 };

  const savedTrack = tracks.find((track) => track.id === progress.trackId);
  if (savedTrack) {
    // Older offline catalogues and imported files can carry zero when the
    // duration could not be measured. Only a positive length bounds a seek.
    const upperBound = savedTrack.durationSeconds !== null && savedTrack.durationSeconds > 0
      ? savedTrack.durationSeconds
      : progress.positionSeconds;
    return {
      trackId: savedTrack.id,
      positionSeconds: Math.max(0, Math.min(progress.positionSeconds, upperBound))
    };
  }

  return resolveBookPosition(tracks, progress.bookPositionSeconds);
}

/** Whole-book seeks and restoration share the same final-track boundary rule. */
export function resolveBookPosition(
  tracks: Array<{ id: string; durationSeconds: number | null }>,
  value: number
): { trackId: string; positionSeconds: number } | null {
  if (!tracks.length) return null;
  const bookPosition = Math.max(0, value);
  let offset = 0;
  for (const [index, track] of tracks.entries()) {
    const duration = Math.max(0, track.durationSeconds ?? 0);
    const isLast = index === tracks.length - 1;
    // A missing duration does not erase a track's known start boundary.
    if (isLast || bookPosition === offset || (duration > 0 && bookPosition < offset + duration)) {
      return {
        trackId: track.id,
        positionSeconds: Math.max(0, Math.min(bookPosition - offset, duration || bookPosition))
      };
    }
    offset += duration;
  }

  return { trackId: tracks[0].id, positionSeconds: 0 };
}

// A partial sum can falsely finish a book mid-playback.
function knownTrackDuration(tracks: Array<{ durationSeconds: number | null }>) {
  const allKnown = tracks.length > 0
    && tracks.every((track) => track.durationSeconds !== null && track.durationSeconds > 0);
  return allKnown ? tracks.reduce((total, track) => total + track.durationSeconds!, 0) : null;
}

export function summarizeBookProgress(
  book: {
    durationSeconds: number | null;
    tracks: Array<{ durationSeconds: number | null }>;
  },
  progress: Progress | null
): BookProgress | null {
  if (!progress) return null;
  const duration = book.durationSeconds !== null && book.durationSeconds > 0
    ? book.durationSeconds
    : knownTrackDuration(book.tracks);
  const position = duration !== null
    ? Math.min(duration, Math.max(0, progress.bookPositionSeconds))
    : Math.max(0, progress.bookPositionSeconds);
  const remaining = duration !== null ? Math.max(0, duration - position) : null;
  const percent = duration !== null && duration > 0
    ? Math.min(100, Math.max(0, (position / duration) * 100))
    : null;
  const inferredFinished =
    duration !== null
    && duration > 0
    && (remaining! <= 30 || percent! >= 99.5);
  const status =
    progress.finishedOverride === true
      ? "finished"
      : progress.finishedOverride === false
        ? position > 0 ? "inProgress" : "notStarted"
        : inferredFinished
          ? "finished"
          : position > 0 ? "inProgress" : "notStarted";
  return {
    status,
    finishedOverride: progress.finishedOverride ?? null,
    finishedMarkedAt: progress.finishedMarkedAt,
    bookPositionSeconds: position,
    durationSeconds: duration,
    remainingSeconds: remaining,
    percentComplete: percent,
    updatedAt: progress.updatedAt,
    ...(progress.syncStatus === "pending" && progress.baseUpdatedAt !== undefined ? { baseUpdatedAt: progress.baseUpdatedAt } : {}),
    serverUpdatedAt: progress.acknowledgedUpdatedAt
      ?? (progress.syncStatus === "synced" ? progress.updatedAt : null)
  };
}

export function normalizedBookTitle(value: string): string {
  return value.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
}

function normalizedTrackName(value: string): string {
  return value
    .replace(/\.[^.]+$/, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

function durationsMatch(left: number | null, right: number | null): boolean {
  if (!Number.isFinite(left) || !Number.isFinite(right) || left === null || right === null) {
    return false;
  }
  const tolerance = Math.max(2, Math.max(left, right) * 0.005);
  return Math.abs(left - right) <= tolerance;
}

export function normalizedAsin(asin: string | null | undefined) {
  return asin?.trim().toUpperCase() || null;
}

export function deviceBookMatchesServer(
  device: {
    title: string;
    trackCount: number;
    durationSeconds?: number | null;
    asin?: string | null;
    tracks?: Array<{ fileName: string; durationSeconds: number | null }>;
  },
  server: {
    title: string;
    trackCount: number;
    durationSeconds?: number | null;
    asin?: string | null;
    tracks?: Array<{ fileName: string; durationSeconds: number | null }>;
  }
): boolean {
  const deviceAsin = normalizedAsin(device.asin);
  const serverAsin = normalizedAsin(server.asin);
  if (deviceAsin && serverAsin) {
    return deviceAsin === serverAsin;
  }
  if (
    normalizedBookTitle(device.title) !== normalizedBookTitle(server.title)
    || device.trackCount !== server.trackCount
    || !durationsMatch(device.durationSeconds ?? null, server.durationSeconds ?? null)
  ) {
    return false;
  }
  if (
    !device.tracks
    || !server.tracks
    || device.tracks.length !== device.trackCount
    || server.tracks.length !== server.trackCount
  ) {
    return false;
  }
  return device.tracks.every((track, index) => {
    const serverTrack = server.tracks![index];
    return normalizedTrackName(track.fileName) === normalizedTrackName(serverTrack.fileName)
      && durationsMatch(track.durationSeconds, serverTrack.durationSeconds);
  });
}

export function splitRoundedHours(hours: number) {
  if (!Number.isFinite(hours) || hours <= 0) {
    return { whole: "0", minutes: 0 };
  }
  const totalMinutes = Math.round(hours * 60);
  return {
    whole: Math.floor(totalMinutes / 60).toString(),
    minutes: totalMinutes % 60
  };
}
