import { AlertTriangle, ArrowDown, ArrowUp, Pause, Play, X, ArrowUpRight, BookOpen, Check, ChevronDown, Clock, LoaderCircle, Moon, PlayCircle, RefreshCw, Search } from "lucide-react";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { cancelBookSyncSchedule, controlSyncJob, removeSyncJob, generateSyncMap, getBooks, getSyncReport, getSyncSweep, listJobs, listSyncSchedules, runSyncSweep, scheduleBookSync, setSyncLanguage, setSyncSweep, type SyncSchedule, type SyncSweep } from "./api";
import { errorMessage, formatTime } from "./formatting";
import { jobElapsedMinutes } from "./jobTiming";
import {
  syncFeedChanged,
  syncJobPercent,
  syncJobPollDelay,
  sortSyncJobs
} from "./syncJobFeed";
import { canRerunChapter, chapterProblem, coveragePercent, gradeLabel, gradeTone, groupSyncedBooks, jobProblem, languageName, sortChapters, syncJobAttention, syncJobScope } from "./syncQuality";
import { hasPreciseSync } from "./syncGeneration";
import { SyncProblem } from "./SyncProblem";
import type { Book, JobStatus, SyncReport } from "./types";

type Feed = { jobs: JobStatus[]; now: number };
/** The book whose chapter grades are open, and what loading them returned. */
type OpenReport = { bookId: string; data?: SyncReport; error?: string };

/** The label and colour a job's state carries in the activity list. */
function jobState(status: string) {
  if (status === "running") return { label: "Running", tone: "running" };
  if (status === "queued") return { label: "Queued", tone: "queued" };
  if (status === "paused") return { label: "Paused", tone: "queued" };
  if (status === "completed") return { label: "Completed", tone: "done" };
  if (status === "failed") return { label: "Failed", tone: "failed" };
  if (status === "cancelled") return { label: "Cancelled", tone: "queued" };
  return { label: status, tone: "queued" };
}

const RELATIVE = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });

/** "in 7 hours" beside a scheduled start, so a date alone need not be decoded. */
function relativeTime(runAt: number, now: number) {
  const minutes = Math.round((runAt - now) / 60_000);
  if (Math.abs(minutes) < 60) return RELATIVE.format(minutes, "minute");
  const hours = Math.round(minutes / 60);
  if (Math.abs(hours) < 24) return RELATIVE.format(hours, "hour");
  return RELATIVE.format(Math.round(hours / 24), "day");
}

/**
 * A book's chapters, worst first, loaded when its grade is opened. With
 * `onRerun`, chapters below Good can be picked and aligned again on their own.
 * `onLanguage` sets the language the book's narration is recognized in and
 * re-syncs the chapters it affects, or with null, clears it.
 */
function SyncChapterGrades({ report, onRerun, onLanguage, canSync }: {
  report: OpenReport;
  onRerun?: (chapters: number[]) => Promise<void>;
  onLanguage: (language: string | null, chapters: number[]) => Promise<void>;
  /** Whether a sync of this book can start now. */
  canSync: boolean;
}) {
  const [selected, setSelected] = useState<number[]>([]);
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<{ message: string; failed: boolean } | null>(null);
  if (report.error) return <p className="admin-sync-schedule-error" role="alert">{report.error}</p>;
  if (!report.data) return <p className="admin-sync-chapters-note"><LoaderCircle size={12} className="spin-icon" aria-hidden="true" />Loading chapters…</p>;
  const { data } = report;
  const picking = !!onRerun && data.chapters.some(canRerunChapter);
  // The language is the book's, so one suggestion covers every chapter it explains.
  const misheard = data.chapters.filter((chapter) => chapterProblem(chapter)?.resyncLanguage);
  const heard = misheard.length ? chapterProblem(misheard[0])!.resyncLanguage! : null;

  async function act(work: () => Promise<void>, done: string, failure: string) {
    setBusy(true);
    setOutcome(null);
    try {
      await work();
      setOutcome({ message: done, failed: false });
      setSelected([]);
    } catch (err) {
      setOutcome({ message: errorMessage(err, failure), failed: true });
    } finally {
      setBusy(false);
    }
  }

  const rerun = () => act(() => onRerun!(selected),
    `Queued ${selected.length} ${selected.length === 1 ? "chapter" : "chapters"} to re-run.`, "Could not re-run these chapters.");

  return <>
    {data.graded === "estimate" ? <p className="admin-sync-chapters-note">Estimated grade, measured from the existing map. Re-sync for a full grade.</p> : null}
    {data.languageOverride ? <div className="admin-sync-chapter-actions">
      <button type="button" className="quiet-button" disabled={busy}
        onClick={() => void act(() => onLanguage(null, []), "Using the EPUB’s language from the next sync.", "Could not change the language.")}>
        <X size={12} />Use the EPUB’s language
      </button>
      <span className="admin-sync-chapters-note">Narration is recognized as {languageName(data.languageOverride)} for this book, not in the EPUB’s language.</span>
    </div> : null}
    {heard ? <div className="admin-sync-chapter-actions">
      <button type="button" className="quiet-button" disabled={busy || !canSync}
        onClick={() => void act(() => onLanguage(heard, misheard.map((chapter) => chapter.index)),
          `Re-syncing as ${languageName(heard)}.`, "Could not re-sync in that language.")}>
        {busy ? <LoaderCircle size={12} className="spin-icon" /> : <RefreshCw size={12} />}Re-sync as {languageName(heard)}
      </button>
      <span className="admin-sync-chapters-note">The narration sounds like {languageName(heard)}. This sets the book’s language and re-syncs {misheard.length === 1 ? "that chapter" : `those ${misheard.length} chapters`}; you can change it back here.</span>
    </div> : null}
    {data.chapters.length === 0 ? <p className="admin-sync-chapters-note">This book’s chapters could not be matched to its text, so they have no grades.</p> : (
      <ol className={picking ? "admin-sync-chapter-list admin-sync-chapter-list-pick" : "admin-sync-chapter-list"}>
        <li className="admin-sync-chapter-head" aria-hidden="true">{picking ? <span /> : null}<span className="admin-sync-chapter-label">Chapter</span><span>Text</span><span>Unmatched</span><span>Grade</span></li>
        {sortChapters(data.chapters).map((chapter) => {
          const problem = chapterProblem(chapter);
          return (
            <li key={chapter.index}>
              {picking ? <span>{canRerunChapter(chapter) ? <input
                type="checkbox"
                aria-label={`Re-run ${chapter.label}`}
                checked={selected.includes(chapter.index)}
                disabled={busy}
                onChange={(event) => {
                  const { checked } = event.target;
                  setSelected((current) => checked ? [...current, chapter.index] : current.filter((index) => index !== chapter.index));
                }}
              /> : null}</span> : null}
              <span className="admin-sync-chapter-label">{chapter.label}</span>
              {chapter.grade ? <>
                <span title="Share of the chapter’s text that is highlighted">{coveragePercent(chapter)}</span>
                <span title="Audio no sentence was matched to">{formatTime(chapter.gapSeconds)}</span>
                <span className={`admin-sync-job-state admin-sync-job-state-${gradeTone(chapter.grade)}`}>{gradeLabel(chapter.grade)}</span>
              </> : <span className="admin-sync-chapter-empty">No text to follow</span>}
              {problem ? <SyncProblem
                problem={problem}
                className={canRerunChapter(chapter) ? "admin-sync-chapter-error" : "admin-sync-chapter-error admin-sync-chapter-fixed"}
                brief={!!problem.resyncLanguage}
              /> : null}
            </li>
          );
        })}
      </ol>
    )}
    {picking ? <div className="admin-sync-chapter-actions">
      <button type="button" className="quiet-button" disabled={busy || selected.length === 0} onClick={() => void rerun()}>
        {busy ? <LoaderCircle size={12} className="spin-icon" /> : <RefreshCw size={12} />}Re-run selected chapters
      </button>
      <span className="admin-sync-chapters-note">Only these chapters are aligned again; the rest of the map stays as it is.</span>
    </div> : null}
    {outcome ? <p className={outcome.failed ? "admin-sync-schedule-error" : "admin-sync-sweep-outcome"} role={outcome.failed ? "alert" : "status"}>{outcome.message}</p> : null}
  </>;
}

/** One nightly rule and one "do it now" button for the whole library. */
function SyncSweepPanel({ syncEnabled, revision, onQueued }: {
  syncEnabled: boolean;
  revision: number;
  onQueued: () => void;
}) {
  const [sweep, setSweep] = useState<SyncSweep | null>(null);
  const [booksPerNight, setBooksPerNight] = useState(2);
  const [time, setTime] = useState("01:00");
  const [busy, setBusy] = useState<"run" | "rule" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<string | null>(null);
  const localTimeZone = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";

  useEffect(() => {
    let cancelled = false;
    let timer: number | undefined;
    let inFlight = false;
    // The pending count falls as the queue drains, so it is polled rather than
    // read once; the editable time is only adopted from the server on arrival,
    // never mid-edit.
    let adopted = false;
    async function refresh() {
      if (document.hidden || inFlight) return;
      inFlight = true;
      try {
        const next = await getSyncSweep();
        if (cancelled) return;
        setSweep(next);
        if (!adopted) { if (next.localTime) setTime(next.localTime); setBooksPerNight(next.booksPerNight ?? 2); adopted = true; }
        setError(null);
      } catch (err) {
        if (!cancelled) setError(errorMessage(err, "Could not load the nightly sync."));
      } finally {
        inFlight = false;
        if (!cancelled && !document.hidden) timer = window.setTimeout(() => void refresh(), 30_000);
      }
    }
    const onVisibilityChange = () => {
      if (!document.hidden) {
        window.clearTimeout(timer);
        void refresh();
      }
    };
    void refresh();
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [revision]);

  async function saveRule(enabled: boolean, atTime: string, limit = booksPerNight) {
    setBusy("rule");
    setError(null);
    try {
      setSweep(await setSyncSweep(
        enabled,
        atTime,
        sweep?.timeZone || localTimeZone,
        limit,
      ));
    } catch (err) {
      setError(errorMessage(err, "Could not save the nightly sync."));
    } finally {
      setBusy(null);
    }
  }

  async function runNow() {
    setBusy("run");
    setError(null);
    setOutcome(null);
    try {
      const result = await runSyncSweep();
      setOutcome(result.queued === 0
        ? result.skipped > 0 ? "Every book that needs a sync is already in the queue." : "Nothing to sync."
        : `Queued ${result.queued} ${result.queued === 1 ? "book" : "books"}.${result.skipped ? ` ${result.skipped} already in the queue.` : ""}`);
      if (result.error) setError(result.error);
      onQueued();
    } catch (err) {
      setError(errorMessage(err, "Could not start a full sync."));
    } finally {
      setBusy(null);
    }
  }

  const pending = sweep?.pendingCount ?? 0;
  return (
    <section className="admin-sync-panel admin-sync-sweep">
      <div className="admin-sync-panel-head">
        <h4>Full library sync</h4>
        <span className="admin-sync-panel-status">
          {sweep ? `${pending} of ${sweep.eligibleCount} ${sweep.eligibleCount === 1 ? "book needs" : "books need"} a sync` : "Loading…"}
        </span>
      </div>
      <div className="admin-sync-sweep-controls">
        {sweep && pending === 0 && busy !== "run" ? (
          <p className="admin-sync-sweep-outcome"><Check size={15} aria-hidden="true" /> No books need a new sync</p>
        ) : <button
          type="button"
          className="admin-sync-sweep-run"
          disabled={!syncEnabled || busy !== null || !sweep}
          onClick={() => void runNow()}
        >
          {busy === "run" ? <LoaderCircle size={15} className="spin-icon" /> : <PlayCircle size={15} />}
          {busy === "run" ? "Queueing…" : sweep ? `Sync all ${pending} now` : "Sync library now"}
        </button>}
        <div className="admin-sync-sweep-nightly">
          <label className="admin-sync-nightly-toggle">
            <input
              type="checkbox"
              checked={sweep?.enabled ?? false}
              disabled={!syncEnabled || busy !== null || !sweep}
              onChange={(event) => void saveRule(event.target.checked, time)}
            />
            <span><Moon size={13} aria-hidden="true" /> Nightly sync</span>
          </label>
          <label className="admin-sync-nightly-field">Time
            <input
              type="time"
              value={time}
              aria-label="Nightly sync time"
              disabled={!syncEnabled || busy !== null || !sweep}
              onChange={(event) => {
                setTime(event.target.value);
                if (sweep?.enabled) void saveRule(true, event.target.value);
              }}
            />
          </label>
          <label className="admin-sync-nightly-field">Books per night
            <select aria-label="Books per night" value={booksPerNight} disabled={!syncEnabled || busy !== null || !sweep}
              onChange={(event) => {
                const limit = Number(event.target.value);
                setBooksPerNight(limit);
                void saveRule(sweep?.enabled ?? false, time, limit);
              }}>
              {[...new Set([1, 2, 5, 10, 20, 50, 100, booksPerNight])].sort((a, b) => a - b).map((limit) => <option key={limit} value={limit}>{limit}</option>)}
            </select>
          </label>
          <span className="admin-sync-time-zone">{sweep?.timeZone || localTimeZone}</span>
        </div>
      </div>
      <p className="admin-experiment-detail">
        {sweep?.enabled && sweep.nextRunAt
          ? `Next sweep ${new Date(sweep.nextRunAt).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })} · ${relativeTime(sweep.nextRunAt, Date.now())}. `
          : "Nightly batches map new books and remap outdated ones. "}
        {sweep?.lastRunAt
          ? `Last sweep ${new Date(sweep.lastRunAt).toLocaleDateString([], { dateStyle: "medium" })} queued ${sweep.lastQueued ?? 0}.`
          : "Current maps are left alone."}
      </p>
      <p className="admin-experiment-detail">{pending > 0 ? `At ${booksPerNight} books per night, allow at least ${Math.ceil(pending / booksPerNight)} nights. ` : ""}Jobs run one at a time and may continue into the day. Disable the nightly rule to stop future batches.</p>
      {outcome ? <p className="admin-sync-sweep-outcome" role="status">{outcome}</p> : null}
      {error ? <p className="admin-sync-notice admin-sync-notice-warn" role="alert"><AlertTriangle size={14} aria-hidden="true" />{error}</p> : null}
      {sweep?.lastError && !error ? <p className="admin-sync-notice admin-sync-notice-warn" role="alert"><AlertTriangle size={14} aria-hidden="true" />{sweep.lastError}</p> : null}
    </section>
  );
}

export function SyncJobMonitor({ books, onOpenBook, syncEnabled, syncUnavailable = "Turn on Follow along to start or schedule a sync." }: {
  books: Book[];
  syncEnabled: boolean;
  syncUnavailable?: ReactNode;
  onOpenBook?: (bookId: string) => void;
}) {
  const [revision, setRevision] = useState(0);
  const [schedules, setSchedules] = useState<SyncSchedule[] | null>(null);
  const [scheduleError, setScheduleError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<{ bookId: string; message: string } | null>(null);
  const [busyBook, setBusyBook] = useState<string | null>(null);
  const [busyJob, setBusyJob] = useState<string | null>(null);
  const [queueError, setQueueError] = useState<string | null>(null);
  const [schedulingBook, setSchedulingBook] = useState<string | null>(null);
  const [scheduledTime, setScheduledTime] = useState("");
  const [query, setQuery] = useState("");
  const [feed, setFeed] = useState<Feed | null>(null);
  const [libraryBooks, setLibraryBooks] = useState(books);
  const [libraryError, setLibraryError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [openReport, setOpenReport] = useState<OpenReport | null>(null);
  const timeZone = Intl.DateTimeFormat().resolvedOptions().timeZone;

  async function toggleReport(bookId: string) {
    if (openReport?.bookId === bookId) { setOpenReport(null); return; }
    setOpenReport({ bookId });
    await loadReport(bookId);
  }

  async function loadReport(bookId: string) {
    let next: OpenReport;
    try {
      next = { bookId, data: await getSyncReport(bookId) };
    } catch (err) {
      next = { bookId, error: errorMessage(err, "Could not load this book’s chapter grades.") };
    }
    // Drop an answer for a book that was closed or switched away from meanwhile.
    setOpenReport((current) => current?.bookId === bookId ? next : current);
  }

  function openSchedule(bookId: string) {
    const next = new Date();
    next.setHours(1, 0, 0, 0);
    if (next.getTime() <= Date.now()) next.setDate(next.getDate() + 1);
    const local = new Date(next.getTime() - next.getTimezoneOffset() * 60_000);
    setScheduledTime(local.toISOString().slice(0, 16));
    setSchedulingBook(bookId);
    setActionError(null);
  }

  /** `language`, with a sync, first sets the language the book's narration is recognized in. */
  async function act(bookId: string, action: "sync" | "schedule" | "cancel", language?: string) {
    setBusyBook(bookId);
    setActionError(null);
    try {
      if (language) await changeLanguage(bookId, language);
      else if (action === "sync") await generateSyncMap(bookId);
      else if (action === "cancel") {
        await cancelBookSyncSchedule(bookId);
        setSchedules((entries) => entries?.filter((entry) => entry.bookId !== bookId) ?? null);
      }
      else {
        const runAt = new Date(scheduledTime).getTime();
        if (!Number.isFinite(runAt) || runAt <= Date.now()) throw new Error("Choose a future date and time.");
        const saved = await scheduleBookSync(bookId, runAt);
        setSchedules((entries) => [...(entries ?? []).filter((entry) => entry.bookId !== bookId), saved]);
      }
      setSchedulingBook(null);
      setRevision((value) => value + 1);
    } catch (err) {
      setActionError({ bookId, message: errorMessage(err, "Could not update this book’s sync.") });
    } finally {
      setBusyBook(null);
    }
  }

  async function rerunChapters(bookId: string, chapters: number[]) {
    await generateSyncMap(bookId, chapters);
    setRevision((value) => value + 1);
  }

  /**
   * Sets the language a book's narration is recognized in, or clears it with
   * null, then syncs the given chapters in it, or the whole book with none.
   */
  async function changeLanguage(bookId: string, language: string | null, chapters?: number[]) {
    const saved = await setSyncLanguage(bookId, language);
    try {
      if (language) await generateSyncMap(bookId, chapters?.length ? chapters : undefined);
    } catch (err) {
      try {
        await setSyncLanguage(bookId, saved.previousLanguageOverride, saved.languageOverride ?? undefined);
      } catch {
        const reason = errorMessage(err, "Could not queue the sync.");
        throw new Error(`${reason} The language could not be restored. Check the book’s language setting before retrying.`);
      }
      throw err;
    } finally {
      setRevision((value) => value + 1);
      if (openReport?.bookId === bookId) await loadReport(bookId);
    }
  }

  async function changeJob(jobId: string, action: "remove" | "up" | "down" | "pause" | "resume") {
    setBusyJob(jobId);
    setQueueError(null);
    try {
      if (action === "remove") await removeSyncJob(jobId);
      else await controlSyncJob(jobId, action);
      const received = await listJobs("sync-generate");
      setFeed({ jobs: sortSyncJobs(received), now: Date.now() });
      setRevision((value) => value + 1);
    } catch (err) {
      setQueueError(errorMessage(err, "Could not update the sync queue."));
    } finally { setBusyJob(null); }
  }

  useEffect(() => {
    let cancelled = false;
    let timer: number | undefined;
    let inFlight = false;
    let lastBooksFetchAt = 0;
    async function refresh(forceBooks = false) {
      if (document.hidden || inFlight) return;
      inFlight = true;
      try {
        try {
          const next = await listSyncSchedules();
          if (!cancelled) { setSchedules(next); setScheduleError(null); }
        } catch (err) {
          if (!cancelled) setScheduleError(errorMessage(err, "Could not load schedules."));
        }
        const now = Date.now();
        if (forceBooks || now - lastBooksFetchAt >= 60_000) {
          try {
            const freshBooks = await getBooks();
            if (!cancelled) {
              lastBooksFetchAt = Date.now();
              setLibraryBooks(freshBooks);
              setLibraryError(null);
            }
          } catch {
            if (!cancelled) setLibraryError("Could not refresh book sync status. Showing the last received library; retrying automatically…");
          }
        }
      } finally {
        inFlight = false;
        if (!cancelled && !document.hidden) timer = window.setTimeout(() => void refresh(), 30_000);
      }
    }
    const onVisibilityChange = () => {
      if (!document.hidden) {
        window.clearTimeout(timer);
        void refresh();
      }
    };
    void refresh(true);
    document.addEventListener("visibilitychange", onVisibilityChange);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibilityChange);
    };
  }, [revision]);

  useEffect(() => setLibraryBooks(books), [books]);

  useEffect(() => {
    let cancelled = false;
    let timer: number | undefined;
    // The last list this effect saw, so a repeat poll can be dropped without
    // reading it back out of React state.
    let seen: Feed | null = null;
    let inFlight = false;

    function schedule(delay: number) {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void refresh(), delay);
    }

    async function refresh() {
      // A backgrounded panel has nobody to inform. Polling it only burns a
      // request and a render, and on iOS the queued-up work lands in a burst
      // the moment the app comes forward.
      if (document.visibilityState === "hidden" || inFlight) return;
      inFlight = true;
      try {
        const received = await listJobs("sync-generate");
        if (cancelled) return;
        const next = sortSyncJobs(received.filter((job) => job.kind === "sync-generate"));
        const now = Date.now();
        if (syncFeedChanged(seen, next, now)) {
          seen = { jobs: next, now };
          setFeed(seen);
        }
        setError(null);
        schedule(syncJobPollDelay(next));
      } catch (err) {
        if (cancelled) return;
        setError(errorMessage(err, "Could not refresh sync jobs."));
        schedule(syncJobPollDelay(seen?.jobs ?? null));
      } finally {
        inFlight = false;
      }
    }

    // Coming back to the panel should show the current state at once rather
    // than after the next tick of whatever cadence was running.
    function wake() {
      if (document.visibilityState !== "hidden") schedule(0);
    }

    void refresh();
    document.addEventListener("visibilitychange", wake);
    window.addEventListener("focus", wake);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      document.removeEventListener("visibilitychange", wake);
      window.removeEventListener("focus", wake);
    };
  }, [revision]);

  const jobs = feed?.jobs ?? null;
  const running = jobs?.filter((job) => job.status === "running").length ?? 0;
  const queuedJobs = jobs?.filter((job) => job.status === "queued") ?? [];
  const queued = jobs?.filter((job) => job.status === "queued").length ?? 0;
  const booksById = useMemo(() => new Map(libraryBooks.map((book) => [book.id, book])), [libraryBooks]);

  const isSynced = (book: Book) => !book.syncFile?.outdated && hasPreciseSync(book);
  const eligibleBooks = useMemo(() => libraryBooks.filter((book) => book.source !== "device"
    && book.readingFile?.extension === "epub" && book.tracks.length > 0)
    .sort((a, b) => a.title.localeCompare(b.title)), [libraryBooks]);
  const activeJobs = new Map(jobs?.filter((job) => job.status === "running" || job.status === "queued" || job.status === "paused")
    .map((job) => [job.targetId, job]));

  const needle = query.trim().toLowerCase();
  const matches = (book: Book) => !needle
    || book.title.toLowerCase().includes(needle)
    || (book.author?.toLowerCase().includes(needle) ?? false);
  const visibleBooks = eligibleBooks.filter(matches);
  const { attention, synced } = groupSyncedBooks(visibleBooks.filter(isSynced));
  const groups = [
    ...(attention.length ? [{ title: "Needs attention", kind: "attention", items: attention, empty: "" }] : []),
    { title: "Ready to optimize", kind: "ready", items: visibleBooks.filter((book) => !isSynced(book)), empty: needle ? "No matches." : "Every eligible book has been synced." },
    { title: "Already synced", kind: "synced", items: synced, empty: needle ? "No matches." : "Synced books will appear here." },
  ];

  const syncedTotal = eligibleBooks.filter(isSynced).length;
  const pendingSchedules = schedules?.filter((entry) => entry.status === "scheduled" || entry.status === "dispatching").length ?? 0;
  const stats: { label: string; value: string }[] = [
    { label: "Sync maps", value: String(syncedTotal) },
    { label: "Ready", value: String(eligibleBooks.length - syncedTotal) },
    { label: "Running", value: jobs ? String(running) : "—" },
    { label: "Queued", value: jobs ? String(queued) : "—" },
    { label: "Scheduled", value: schedules ? String(pendingSchedules) : "—" },
  ];

  return (
    <div className="admin-sync-monitor">
      <dl className="admin-sync-summary">
        {stats.map((stat) => (
          <div className="admin-sync-stat" key={stat.label}>
            <dt>{stat.label}</dt>
            <dd>{stat.value}</dd>
          </div>
        ))}
      </dl>

      {!syncEnabled ? (
        <p className="admin-sync-notice"><AlertTriangle size={14} aria-hidden="true" />{syncUnavailable}</p>
      ) : null}
      {scheduleError ? <p className="admin-sync-notice admin-sync-notice-warn" role="alert"><AlertTriangle size={14} aria-hidden="true" />Schedules unavailable: {scheduleError} Retrying automatically…</p> : null}
      {libraryError ? <p className="admin-sync-notice admin-sync-notice-warn" role="alert"><AlertTriangle size={14} aria-hidden="true" />{libraryError}</p> : null}
      {error ? <p className="admin-sync-notice admin-sync-notice-warn" role="alert"><AlertTriangle size={14} aria-hidden="true" />{error} {jobs ? "Showing the last received status. " : ""}Retrying automatically…</p> : null}

      {queueError ? <p className="admin-sync-notice admin-sync-notice-warn" role="alert">{queueError}</p> : null}

      <SyncSweepPanel syncEnabled={syncEnabled} revision={revision} onQueued={() => setRevision((value) => value + 1)} />

      <section className="admin-sync-panel">
        <div className="admin-sync-panel-head">
          <h4>Sync activity</h4>
          <span className="admin-sync-panel-status" role="status">
            {jobs ? (running + queued > 0 ? `${running} running · ${queued} queued` : "Idle") : error ? "Unavailable" : "Loading…"}
          </span>
        </div>
        {jobs?.length === 0 ? (
          <p className="admin-sync-empty">Nothing has been synced yet. Pick a book below, or use Improve sync in a book’s reader.</p>
        ) : null}
        {jobs?.length ? <div className="admin-sync-jobs">
          {jobs.map((job) => {
            const book = job.targetId ? booksById.get(job.targetId) : undefined;
            const title = book?.title ?? (job.targetId ? `Unavailable book (${job.targetId})` : "Unknown book");
            const percent = syncJobPercent(job);
            const elapsed = jobElapsedMinutes(job, feed?.now ?? Date.now());
            const attention = syncJobAttention(job);
            const scope = syncJobScope(job, title);
            const problem = jobProblem(job);
            const finished = ["completed", "failed", "cancelled"].includes(job.status);
            // A finished sync with chapters it could not align is not all good news.
            const state = attention ? { ...jobState(job.status), tone: "queued" } : jobState(job.status);
            return (
              <article className={`admin-sync-job admin-sync-job-${state.tone}`} key={job.id}>
                <div className="admin-sync-job-heading">
                  {book && onOpenBook ? <button className="admin-sync-book-link" type="button" onClick={() => onOpenBook(book.id)}>{title}<ArrowUpRight size={13} aria-hidden="true" /></button> : <strong>{title}</strong>}
                  <div className="admin-sync-job-controls">
                    {job.status === "queued" ? <>
                      <button type="button" className="admin-sync-icon-button" disabled={busyJob !== null || queuedJobs[0]?.id === job.id} aria-label={`Move ${title} up in queue`} title="Move up" onClick={() => void changeJob(job.id, "up")}><ArrowUp size={14} /></button>
                      <button type="button" className="admin-sync-icon-button" disabled={busyJob !== null || queuedJobs[queuedJobs.length - 1]?.id === job.id} aria-label={`Move ${title} down in queue`} title="Move down" onClick={() => void changeJob(job.id, "down")}><ArrowDown size={14} /></button>
                    </> : null}
                    {job.status === "running" || job.status === "queued" ? <button type="button" className="admin-sync-icon-button" disabled={busyJob !== null || job.pauseRequested} aria-label={`Pause sync for ${title}`} title="Pause sync and keep completed sections" onClick={() => void changeJob(job.id, "pause")}><Pause size={14} /></button> : null}
                    {job.status === "paused" ? <button type="button" className="admin-sync-icon-button" disabled={busyJob !== null || !syncEnabled} aria-label={`Resume sync for ${title}`} title="Resume sync" onClick={() => void changeJob(job.id, "resume")}><Play size={14} /></button> : null}
                    <span className={`admin-sync-job-state admin-sync-job-state-${state.tone}`}>
                    {job.status === "running" ? <LoaderCircle size={11} className="spin-icon" aria-hidden="true" /> : null}
                    {job.pauseRequested && job.status === "running" ? "Pausing…" : state.label}
                    </span>
                    {job.status === "queued" || job.status === "paused" ? <button type="button" className="admin-sync-icon-button" disabled={busyJob !== null} aria-label={`Remove ${title} from sync queue`} title="Remove from queue" onClick={() => void changeJob(job.id, "remove")}><X size={14} /></button> : null}
                    {finished ? <button type="button" className="admin-sync-icon-button" disabled={busyJob !== null} aria-label={`Dismiss sync result for ${title}`} title="Dismiss result" onClick={() => void changeJob(job.id, "remove")}><X size={14} /></button> : null}
                  </div>
                </div>
                {scope ? <p className="admin-sync-job-step">{scope}</p> : null}
                {attention ? <p className="admin-sync-job-attention"><AlertTriangle size={13} aria-hidden="true" />{attention}</p> : null}
                {job.status === "running" ? (
                  <div className="sync-progress">
                    <div className="sync-progress-head">
                      <span className="sync-progress-step">{job.progress?.step ?? "Aligning the narration to the text"}</span>
                      {percent !== null ? <span className="sync-progress-percent">{percent}%</span> : null}
                    </div>
                    <div
                      className="sync-progress-track"
                      role="progressbar"
                      aria-label={`Sync progress for ${title}`}
                      aria-valuemin={0}
                      aria-valuemax={100}
                      aria-valuenow={percent ?? undefined}
                      aria-valuetext={percent === null ? "Working" : `${percent}% aligned`}
                    >
                      <div
                        className={percent === null ? "sync-progress-fill waiting" : "sync-progress-fill"}
                        style={percent === null ? undefined : { width: `${percent}%` }}
                      />
                    </div>
                    {elapsed !== null ? (
                      <div className="sync-progress-note">{elapsed < 1 ? "Less than a minute" : `${elapsed} min`} elapsed</div>
                    ) : null}
                  </div>
                ) : job.status === "queued" ? <p className="admin-sync-job-step">{job.progress?.step ?? "Waiting for another sync to finish."}</p> : null}
                {job.status === "running" && job.pauseRequested ? <p className="admin-sync-job-step">Stopping the current section; completed chapters or tracks stay saved.</p> : null}
                {job.status === "paused" ? <p className="admin-sync-job-step">{percent !== null ? `${percent}% saved. ` : "Completed sections are saved. "}Resume when ready; this sync stays paused across server restarts.</p> : null}
                {problem ? (
                  <div className="admin-sync-job-failure">
                    <SyncProblem problem={problem} />
                    {book ? <div className="admin-sync-job-failure-actions">
                      {problem.resyncLanguage ? (
                        <button type="button" className="quiet-button" disabled={!syncEnabled || busyBook !== null || activeJobs.has(book.id)} onClick={() => void act(book.id, "sync", problem.resyncLanguage!)}>
                          <RefreshCw size={12} />Re-sync as {languageName(problem.resyncLanguage)}
                        </button>
                      ) : null}
                      <button type="button" className="quiet-button" disabled={!syncEnabled || busyBook !== null || activeJobs.has(book.id)} onClick={() => void act(book.id, "sync")}>
                        {busyBook === book.id ? <LoaderCircle size={12} className="spin-icon" /> : <RefreshCw size={12} />}Try again
                      </button>
                    </div> : null}
                  </div>
                ) : null}
                {job.finishedAt && Number(job.finishedAt) > 0 ? <p className="admin-experiment-detail">Finished {new Date(Number(job.finishedAt)).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}</p> : null}
              </article>
            );
          })}
        </div> : null}
      </section>

      <section className="admin-sync-panel">
        <div className="admin-sync-panel-head">
          <h4>Books</h4>
          <label className="admin-sync-search">
            <Search size={13} aria-hidden="true" />
            <input type="search" value={query} placeholder="Filter by title or author" aria-label="Filter books" onChange={(event) => setQuery(event.target.value)} />
          </label>
        </div>
        <p className="admin-experiment-detail">Sync a book now or schedule it for later. Books need audio and an EPUB companion.</p>
        <div className="admin-sync-library">
        {groups.map((group) => (
          <details key={group.title} className={`admin-sync-book-group admin-sync-book-group-${group.kind}`} open>
            <summary>
              {group.kind === "attention" ? <AlertTriangle size={16} /> : group.kind === "synced" ? <Check size={16} /> : <BookOpen size={16} />}
              <span>{group.title}</span><span className="admin-sync-count">{group.items.length}</span><ChevronDown className="admin-sync-chevron" size={15} />
            </summary>
            <div className="admin-sync-book-list">
              {group.items.length === 0 ? <p className="admin-sync-empty">{group.empty}</p> : group.items.map((book) => {
                const schedule = schedules?.find((entry) => entry.bookId === book.id);
                const pending = schedule?.status === "scheduled" || schedule?.status === "dispatching";
                const job = activeJobs.get(book.id);
                const percent = job ? syncJobPercent(job) : null;
                const quality = book.syncFile?.quality;
                const reportOpen = openReport?.bookId === book.id;
                const rerunnable = syncEnabled && !job && book.syncFile?.source === "generated" && !book.syncFile.outdated;
                return (
                <div className="admin-sync-book-entry" key={book.id}>
                <div className="admin-sync-book-row">
                  <div className="admin-sync-book-info">
                    {onOpenBook ? <button type="button" className="admin-sync-book-link" onClick={() => onOpenBook(book.id)}>{book.title}<ArrowUpRight size={13} aria-hidden="true" /></button> : <strong>{book.title}</strong>}
                    {book.syncFile?.outdated || quality ? <span className="admin-sync-book-badges">
                      {book.syncFile?.outdated ? <span className="admin-sync-job-state admin-sync-job-state-queued" title="A mapping update is available. The existing map remains usable until you remap it.">Outdated map</span> : null}
                      {quality ? <button
                        type="button"
                        className={`admin-sync-job-state admin-sync-grade admin-sync-job-state-${gradeTone(quality.grade)}`}
                        aria-expanded={reportOpen}
                        aria-label={`${gradeLabel(quality.grade)} sync. ${reportOpen ? "Hide" : "Show"} chapter grades for ${book.title}`}
                        title={quality.flagged ? `${quality.flagged} ${quality.flagged === 1 ? "chapter is" : "chapters are"} below Good` : "Every chapter is Good"}
                        onClick={() => void toggleReport(book.id)}
                      >
                        {gradeLabel(quality.grade)}{quality.flagged ? ` · ${quality.flagged}` : ""}
                        <ChevronDown size={11} aria-hidden="true" />
                      </button> : null}
                    </span> : null}
                    {book.author ? <span className="admin-sync-author">{book.author}</span> : null}
                  </div>
                  <div className="admin-sync-book-actions">
                    {job ? <span className={`admin-sync-state-active admin-sync-job-state-${job.status === "running" ? "running" : "queued"}`}>
                      {job.status === "running"
                        ? <><LoaderCircle size={11} className="spin-icon" aria-hidden="true" />{percent !== null ? `Syncing ${percent}%` : "Syncing"}</>
                        : job.status === "paused" ? "Paused" : "Queued"}
                    </span> : <>
                      <button type="button" className="quiet-button" disabled={!syncEnabled || busyBook !== null || pending} onClick={() => void act(book.id, "sync")} aria-label={`Sync ${book.title} now`}>{busyBook === book.id ? <LoaderCircle size={12} className="spin-icon" /> : <RefreshCw size={12} />}{book.syncFile ? "Re-sync" : "Sync"}</button>
                      {!pending ? <button type="button" className="quiet-button admin-sync-schedule-button" disabled={!syncEnabled || busyBook !== null || schedules === null || !!scheduleError} onClick={() => openSchedule(book.id)} aria-label={`Schedule sync for ${book.title}`} title="Schedule sync"><Clock size={14} /></button> : null}
                    </>}
                  </div>
                </div>
                {pending ? <div className="admin-sync-scheduled">
                  <span>
                    <Clock size={12} aria-hidden="true" />
                    {schedule.status === "dispatching" ? "Submitting to queue…" : <>
                      {new Date(schedule.runAt).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}
                      <em>{relativeTime(schedule.runAt, Date.now())}</em>
                    </>}
                  </span>
                  <button type="button" className="admin-sync-book-link" disabled={busyBook !== null} onClick={() => void act(book.id, "cancel")} aria-label={`Cancel scheduled sync for ${book.title}`}>Cancel</button>
                </div> : null}
                {reportOpen && openReport ? <div className="admin-sync-chapters">
                  <SyncChapterGrades
                    key={book.id}
                    report={openReport}
                    onRerun={rerunnable ? (chapters) => rerunChapters(book.id, chapters) : undefined}
                    onLanguage={(language, chapters) => changeLanguage(book.id, language, rerunnable ? chapters : undefined)}
                    canSync={syncEnabled && !job}
                  />
                </div> : null}
                {actionError?.bookId === book.id ? <p role="alert" className="admin-sync-schedule-error">{actionError.message}</p> : null}
                {schedule?.error ? (() => {
                  // A schedule whose job failed says why in the job's words.
                  const failed = jobs?.find((entry) => entry.id === schedule.jobId);
                  // Dismissing or replacing its activity result also clears
                  // this copy of the notice; the saved book grade remains.
                  if (jobs && schedule.jobId && !failed) return null;
                  const problem = failed ? jobProblem(failed) : null;
                  return <div className="admin-sync-scheduled">
                    {problem
                      ? <SyncProblem problem={problem} className="admin-sync-schedule-problem" />
                      : <p className="admin-sync-schedule-error">{schedule.error}</p>}
                    <button type="button" className="admin-sync-icon-button" disabled={busyBook !== null || busyJob !== null}
                      aria-label={`Dismiss scheduled sync result for ${book.title}`} title="Dismiss result"
                      onClick={() => void (failed ? changeJob(failed.id, "remove") : act(book.id, "cancel"))}><X size={14} /></button>
                  </div>;
                })() : null}
                {schedulingBook === book.id ? <form className="admin-sync-schedule-form" onSubmit={(event) => { event.preventDefault(); void act(book.id, "schedule"); }}>
                  <label htmlFor={`sync-time-${book.id}`}>Start time · {timeZone}</label>
                  <input id={`sync-time-${book.id}`} type="datetime-local" required value={scheduledTime} onChange={(event) => setScheduledTime(event.target.value)} />
                  <p>Joins the queue at this time. The server must be running; starts missed by over 15 minutes are skipped. A job may run past the night.</p>
                  <div><button type="submit" disabled={busyBook !== null || !syncEnabled}>{busyBook === book.id ? "Scheduling…" : "Schedule sync"}</button><button type="button" className="quiet-button" disabled={busyBook !== null} onClick={() => setSchedulingBook(null)}>Cancel</button></div>
                </form> : null}
                </div>
              ); })}
            </div>
          </details>
        ))}
        </div>
      </section>

      <p className="admin-experiment-detail">Jobs run one at a time and continue when you close this view. The queue and latest result for each book survive server restarts. A new result replaces older results for that book. Dismiss a finished result with ×; books still needing a sync remain in the book list. Interrupted books resume from the last completed chapter or track when Follow along is enabled. Pause finishes the current section before saving; books without matched chapters may need to finish the whole track. Paused jobs stay paused across restarts. Existing maps remain available.</p>
    </div>
  );
}
