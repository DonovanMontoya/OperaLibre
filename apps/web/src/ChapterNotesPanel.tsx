import { useEffect, useState } from "react";
import { Check, ChevronDown, Ellipsis, Eye, EyeOff, LoaderCircle, NotebookText, RefreshCw, Trash2 } from "lucide-react";
import {
  deleteBookChapterNotes,
  generateBookChapterNotes,
  getBookChapterNotes,
  getChapterNotesStatus,
  type BookChapterNotes,
  type ChapterNote,
  type ChapterNotesStatus
} from "./api";
import { chapterNoteCoverage } from "./chapterNoteCoverage";
import { isDemoMode } from "./demo";
import { errorMessage } from "./formatting";
import type { Book } from "./types";

/** How long to wait between looks at a book whose notes are being made. */
const GENERATION_POLL_MS = 3_000;

type Reached = "heard" | "current" | "ahead";

function reachedFor(note: ChapterNote, book: Book): Reached {
  const progress = book.progress;
  if (progress?.finishedOverride === true) return "heard";
  const position = progress?.bookPositionSeconds ?? 0;
  const end = note.endSeconds ?? Number.POSITIVE_INFINITY;
  if (end <= position) return "heard";
  return note.startSeconds < position ? "current" : "ahead";
}

/** Chapter notes on a book's page. Summaries past where the listener has got
 * stay hidden until they ask to be spoiled. */
export function ChapterNotesPanel({ book }: { book: Book }) {
  return <BookNotes key={book.id} book={book} />;
}

function BookNotes({ book }: { book: Book }) {
  const [managing, setManaging] = useState(false);
  const [status, setStatus] = useState<ChapterNotesStatus | null>(null);
  const [notes, setNotes] = useState<BookChapterNotes | null>(null);
  const [spoilers, setSpoilers] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const onServer = book.source !== "device" && !isDemoMode();

  useEffect(() => {
    let cancelled = false;
    setNotes(null);
    setSpoilers(false);
    setExpanded(false);
    setError(null);
    if (!onServer) return;
    void getChapterNotesStatus().then(loaded => {
      if (cancelled) return;
      setStatus(loaded);
      if (!loaded.enabled) return;
      getBookChapterNotes(book.id).then(loadedNotes => { if (!cancelled) setNotes(loadedNotes); }, () => undefined);
    });
    return () => { cancelled = true; };
  }, [book.id, onServer]);

  const running = notes?.generation?.state === "running";
  useEffect(() => {
    if (!running || busy) return;
    let timer: number | undefined;
    let polling = new AbortController();
    // Keep the deadline across short tab switches. Zero means the panel
    // opened hidden or an in-flight check needs replacing on return.
    let nextPollAt = 0;
    function schedule(delay = GENERATION_POLL_MS) {
      const { signal } = polling;
      nextPollAt = Date.now() + delay;
      timer = window.setTimeout(() => poll(signal), delay);
    }
    function pause() {
      window.clearTimeout(timer);
      polling.abort();
    }
    async function poll(signal: AbortSignal) {
      if (signal.aborted || document.hidden) return;
      nextPollAt = 0;
      try {
        const next = await getBookChapterNotes(book.id, signal);
        if (signal.aborted) return;
        setNotes(next);
        if (next.generation?.state !== "running") return stop();
      } catch {
        // Retry transient failures on the normal cadence.
      }
      if (!signal.aborted) schedule();
    }
    function visibilityChanged() {
      if (document.hidden) pause();
      else if (polling.signal.aborted) {
        polling = new AbortController();
        const remaining = nextPollAt - Date.now();
        if (remaining > 0) schedule(Math.min(remaining, GENERATION_POLL_MS));
        else void poll(polling.signal);
      }
    }
    function stop() {
      document.removeEventListener("visibilitychange", visibilityChanged);
      pause();
    }
    if (document.hidden) pause();
    else schedule();
    document.addEventListener("visibilitychange", visibilityChanged);
    return stop;
  }, [book.id, running, busy]);

  if (!onServer || !status?.enabled || !notes) return null;
  if (notes.chapters.length === 0 && !status.canGenerate) return null;

  async function generate(mode: "missing" | "regenerate") {
    if (mode === "regenerate" && !window.confirm(`Regenerate all notes for ${book.title}? Existing notes will be replaced as each chapter finishes.`)) return;
    setManaging(false);
    setBusy(true);
    setError(null);
    try {
      setNotes(await generateBookChapterNotes(book.id, mode));
    } catch (failure) {
      setError(errorMessage(failure, "Could not start making notes."));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!window.confirm(`Remove the chapter notes for ${book.title}?\n\nTranscripts are removed too, so making notes again transcribes the book again.`)) return;
    setManaging(false);
    setExpanded(false);
    setSpoilers(false);
    setBusy(true);
    setError(null);
    try {
      await deleteBookChapterNotes(book.id);
      setNotes(await getBookChapterNotes(book.id));
    } catch (failure) {
      setError(errorMessage(failure, "Could not remove the notes."));
    } finally {
      setBusy(false);
    }
  }

  const generation = notes.generation;
  const { slots, summaries, count, missing, ranges } = chapterNoteCoverage(book, notes.chapters);
  const currentNote = summaries.find(note => reachedFor(note, book) === "current");
  const hasEntries = notes.chapters.length > 0;
  const canWrite = status.canGenerate && status.provider;
  const canAdd = status.canGenerate && missing > 0 && (status.provider || notes.chapters.length < slots.length);
  const addButton = canAdd && !running ? (
    <button type="button" className={count ? "quiet-button chapter-notes-add" : "download-btn"} disabled={busy} onClick={() => void generate("missing")}>
      {busy ? <LoaderCircle size={13} className="spin-icon" /> : null}
      {!status.provider ? "Transcribe" : count ? `Add ${missing} missing ${missing === 1 ? "note" : "notes"}` : "Build notes"}
    </button>
  ) : null;
  return (
    <section className="chapter-notes" aria-label="Chapter notes">
      <div className="chapter-notes-head">
        <span className="section-label"><NotebookText size={13} /> Chapter notes</span>
        {status.canGenerate && (hasEntries || running) ? (
          <button type="button" className="quiet-button" aria-label="Manage chapter notes" aria-expanded={managing}
            onClick={() => setManaging(value => !value)}><Ellipsis size={19} /></button>
        ) : null}
      </div>
      {managing && status.canGenerate ? (
        <div className="chapter-notes-management">
          {canWrite && count > 0 && !running ? (
            <button type="button" disabled={busy} onClick={() => void generate("regenerate")}>
              <RefreshCw size={17} />
              <span>Regenerate all notes… <small>Writes every chapter again</small></span>
            </button>
          ) : null}
          <button type="button" className="danger" disabled={busy} onClick={() => void remove()}>
            <Trash2 size={17} />
            <span>{running ? "Stop and delete notes and transcripts…" : "Delete notes and transcripts…"} <small>Making them again starts from scratch</small></span>
          </button>
        </div>
      ) : null}
      {count > 0 ? (
        <div className="chapter-notes-actions">
          <button type="button" className="download-btn" aria-expanded={expanded} onClick={() => setExpanded(value => !value)}>
            <ChevronDown size={14} /> {expanded ? "Hide" : "Show"} notes
          </button>
          {addButton}
          {expanded ? (
            <button type="button" className="quiet-button" aria-pressed={spoilers} onClick={() => setSpoilers(value => !value)}>
              {spoilers ? <EyeOff size={13} /> : <Eye size={13} />}
              {spoilers ? "Hide spoilers" : "Show spoilers"}
            </button>
          ) : null}
        </div>
      ) : null}
      {!expanded && currentNote ? <p className="chapter-notes-status">You are on {currentNote.title}</p> : null}
      {expanded ? (
        <ol className="chapter-notes-list">
          {summaries.map(note => {
            const reached = reachedFor(note, book);
            const hidden = reached !== "heard" && !spoilers;
            return (
              <li key={note.index} className={reached}>
                <details>
                  <summary>
                    <strong>{note.title}</strong>
                    {reached === "current" ? <em>You are here</em> : null}
                    {note.synopsis ? <span>{note.synopsis}</span> : null}
                  </summary>
                  {hidden ? (
                    <p className="chapter-notes-hidden">
                      {reached === "current" ? "You are partway through this chapter." : "You have not reached this chapter."} Show spoilers to read its summary.
                    </p>
                  ) : (
                    <>
                      {note.summary ? <p>{note.summary}</p> : null}
                      {note.people?.length ? (
                        <>
                          <h4>People</h4>
                          <ul>{note.people.map(person => <li key={person}>{person}</li>)}</ul>
                        </>
                      ) : null}
                      {note.terms?.length ? (
                        <>
                          <h4>Places and terms</h4>
                          <ul>{note.terms.map(term => <li key={term}>{term}</li>)}</ul>
                        </>
                      ) : null}
                      <p className="chapter-notes-source">
                        {note.source === "transcript" ? "From a transcript of the narration" : "From the book's text"}
                        {note.model ? ` · ${note.model}` : ""}
                        {note.textTruncated ? " · written from the first part of a very long chapter" : ""}
                      </p>
                    </>
                  )}
                </details>
              </li>
            );
          })}
        </ol>
      ) : null}
      <div className="chapter-notes-head" role="status">
        <strong>{count} of {slots.length} {slots.length === 1 ? "chapter" : "chapters"} with notes</strong>
        <span className="chapter-notes-status">
          {running ? "In progress" : generation?.state === "partial" ? "Finished with skipped chapters" : generation?.state === "failed" ? "Stopped" : missing ? `${missing} missing` : <><Check size={13} /> Complete</>}
        </span>
      </div>
      {count > 0 || running ? <ChapterMap slots={slots} /> : null}
      {missing > 0 && count > 0 ? (
        <p className="chapter-notes-status">
          Missing {missing === 1 ? "chapter" : "chapters"} {ranges.join(", ")}.
        </p>
      ) : null}
      {hasEntries && !count && !running ? (
        <p className="chapter-notes-empty">
          No summaries yet.{status.canGenerate && !status.provider ? " Choose a model under Experiments to write notes from saved text." : null}
        </p>
      ) : null}
      {generation ? (
        <p className="chapter-notes-status" role={running ? "status" : "alert"}>
          {running ? generation.step : generation.error ?? "Could not finish making notes."}
        </p>
      ) : null}
      {error ? <p className="chapter-notes-status" role="alert">{error}</p> : null}
      {!count && addButton ? <div className="chapter-notes-actions">{addButton}</div> : null}
    </section>
  );
}

const ROW_SIZE = 15;

function ChapterMap({ slots }: { slots: boolean[] }) {
  const rows = [];
  for (let start = 0; start < slots.length; start += ROW_SIZE) {
    const row = slots.slice(start, start + ROW_SIZE);
    rows.push(
      <div key={start}>
        <span>{start + 1}</span>
        <div style={{ gridTemplateColumns: `repeat(${ROW_SIZE}, minmax(0, 1fr))` }}>{row.map((saved, index) => (
          <i key={index} className={saved ? "saved" : undefined} title={`Chapter ${start + index + 1} · ${saved ? "Saved" : "Missing"}`} />
        ))}</div>
        <span>{start + row.length}</span>
      </div>
    );
  }
  return <div className="chapter-notes-map" aria-hidden="true">{rows}</div>;
}
