import { useEffect, useRef, useState, type ReactNode } from "react";
import { AlertTriangle, ArrowUpRight, Check, ChevronDown, CircleDashed, LoaderCircle, NotebookText, Search, TextSearch } from "lucide-react";
import { ApiError, generateBookChapterNotes, getChapterNotesBooks, type ChapterNotesBook } from "./api";
import { groupNotesBooks, missingChapters, notesAction, notesGroup, type NotesGroupKind } from "./chapterNotesBooks";
import { countLabel, errorMessage } from "./formatting";
import { visibleInterval } from "./visibleInterval";

const IDLE_POLL_MS = 30_000;
const RUNNING_POLL_MS = 5_000;

const GROUPS: { kind: NotesGroupKind; title: string; icon: ReactNode; empty?: string; note?: string }[] = [
  { kind: "incomplete", title: "Incomplete", icon: <CircleDashed size={16} />, empty: "No half-finished books." },
  { kind: "none", title: "No notes yet", icon: <NotebookText size={16} />, empty: "No books are waiting for notes." },
  { kind: "complete", title: "Complete", icon: <Check size={16} />, empty: "Books with notes for every chapter will appear here." },
  { kind: "unavailable", title: "No text to work from", icon: <TextSearch size={16} />, note: "These need a follow-along map, or the follow-along add-on to transcribe them." }
];

const isRunning = (book: ChapterNotesBook) => book.generation?.state === "running";

/** Which books have chapter notes, which are missing some, and which have none. */
export function ChapterNotesOverview({ hasModel, onOpenBook, onChooseModel }: {
  hasModel: boolean;
  onOpenBook?: (bookId: string) => void;
  /** Opens the model settings, for an owner who can change them. */
  onChooseModel?: () => void;
}) {
  const [books, setBooks] = useState<readonly ChapterNotesBook[] | null>(null);
  const [unsupported, setUnsupported] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<{ bookId: string; message: string } | null>(null);
  const [busyBook, setBusyBook] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const request = useRef<AbortController | null>(null);

  async function refresh() {
    // The newest request wins, so a slow poll cannot undo what a button just started.
    request.current?.abort();
    const controller = new AbortController();
    request.current = controller;
    try {
      const next = await getChapterNotesBooks(controller.signal);
      if (controller.signal.aborted) return;
      setBooks(next.books);
      setError(null);
    } catch (failure) {
      if (controller.signal.aborted) return;
      if (failure instanceof ApiError && failure.status === 404) setUnsupported(true);
      else setError(errorMessage(failure, "Could not load chapter notes."));
    }
  }

  useEffect(() => {
    void refresh();
    return () => request.current?.abort();
  }, []);

  const running = books?.filter(isRunning).length ?? 0;
  const pollMs = running ? RUNNING_POLL_MS : IDLE_POLL_MS;
  useEffect(() => {
    if (unsupported) return;
    return visibleInterval(() => void refresh(), pollMs, () => void refresh());
  }, [pollMs, unsupported]);

  async function make(bookId: string) {
    setBusyBook(bookId);
    setActionError(null);
    try {
      await generateBookChapterNotes(bookId, "missing");
    } catch (failure) {
      setActionError({ bookId, message: errorMessage(failure, "Could not start making notes.") });
    }
    await refresh();
    setBusyBook(null);
  }

  if (unsupported) return <p className="admin-experiment-detail">Update this server to see which books have chapter notes.</p>;

  const all = groupNotesBooks(books ?? []);
  const needle = query.trim().toLowerCase();
  const shown = groupNotesBooks((books ?? []).filter(book => !needle
    || book.title.toLowerCase().includes(needle)
    || (book.author?.toLowerCase().includes(needle) ?? false)));
  const sum = (field: "written" | "total") => (books ?? []).reduce((total, book) => total + book[field], 0);
  const stats: [label: string, value: number][] = [
    ["Complete", all.complete.length],
    ["Incomplete", all.incomplete.length],
    ["No notes", all.none.length + all.unavailable.length],
    ["In progress", running]
  ];

  return (
    <div className="admin-sync-monitor chapter-notes-overview">
      <dl className="admin-sync-summary">
        {stats.map(([label, value]) => (
          <div className="admin-sync-stat" key={label}><dt>{label}</dt><dd>{books ? value : "—"}</dd></div>
        ))}
      </dl>

      {!hasModel ? (
        <p className="admin-sync-notice">
          <AlertTriangle size={14} aria-hidden="true" />
          <span>
            No model is set up, so books can be transcribed but no notes are written.
            {onChooseModel ? <> <button type="button" className="admin-sync-addon-link" onClick={onChooseModel}>Choose a model</button></> : null}
          </span>
        </p>
      ) : null}
      {error ? <p className="admin-sync-notice admin-sync-notice-warn" role="alert"><AlertTriangle size={14} aria-hidden="true" />{error} Retrying automatically…</p> : null}

      <section className="admin-sync-panel">
        <div className="admin-sync-panel-head">
          <h4>Books</h4>
          <label className="admin-sync-search">
            <Search size={13} aria-hidden="true" />
            <input type="search" value={query} placeholder="Filter by title or author" aria-label="Filter books" onChange={event => setQuery(event.target.value)} />
          </label>
        </div>
        {books ? (
          <p className="admin-experiment-detail">{sum("written").toLocaleString()} of {sum("total").toLocaleString()} chapters in the library have notes.</p>
        ) : !error ? <p className="admin-experiment-detail" role="status">Loading…</p> : null}
        {books ? (
          <div className="admin-sync-library">
            {GROUPS.filter(({ kind, empty }) => empty || all[kind].length > 0).map(({ kind, title, icon, empty, note }) => (
              <details key={kind} className="admin-sync-book-group" open>
                <summary>{icon}<span>{title}</span><span className="admin-sync-count">{shown[kind].length}</span><ChevronDown className="admin-sync-chevron" size={15} /></summary>
                {note ? <p className="admin-experiment-detail chapter-notes-group-note">{note}</p> : null}
                <div className="admin-sync-book-list">
                  {shown[kind].length === 0 ? <p className="admin-sync-empty">{needle ? "No matches." : empty}</p> : shown[kind].map(book => (
                    <NotesBookRow
                      key={book.id}
                      book={book}
                      action={notesAction(book, hasModel)}
                      busy={busyBook === book.id}
                      disabled={busyBook !== null}
                      error={actionError?.bookId === book.id ? actionError.message : null}
                      onMake={() => void make(book.id)}
                      onOpen={onOpenBook ? () => onOpenBook(book.id) : undefined}
                    />
                  ))}
                </div>
              </details>
            ))}
          </div>
        ) : null}
      </section>
    </div>
  );
}

function NotesBookRow({ book, action, busy, disabled, error, onMake, onOpen }: {
  book: ChapterNotesBook;
  action: string | null;
  busy: boolean;
  disabled: boolean;
  error: string | null;
  onMake: () => void;
  onOpen?: () => void;
}) {
  const running = isRunning(book);
  const partial = notesGroup(book) === "incomplete";
  const chapters = countLabel(book.total, "chapter");
  const problem = error ?? (running ? null : book.generation?.error);
  return (
    <div className="admin-sync-book-entry">
      <div className="admin-sync-book-row">
        <div className="admin-sync-book-info">
          {onOpen ? <button type="button" className="admin-sync-book-link" onClick={onOpen}>{book.title}<ArrowUpRight size={13} aria-hidden="true" /></button> : <strong>{book.title}</strong>}
          <span className="admin-sync-author">
            {book.author ? `${book.author} · ` : ""}{partial ? `${book.written} of ${chapters}` : chapters}
            {!book.written && book.saved ? ` · text saved for ${book.saved}` : ""}
          </span>
        </div>
        <div className="admin-sync-book-actions">
          {running ? (
            <span className="admin-sync-state-active admin-sync-job-state-running"><LoaderCircle size={11} className="spin-icon" aria-hidden="true" />In progress</span>
          ) : action ? (
            <button type="button" className="quiet-button" disabled={disabled} aria-label={`${action}: ${book.title}`} onClick={onMake}>
              {busy ? <LoaderCircle size={12} className="spin-icon" /> : null}{action}
            </button>
          ) : null}
        </div>
      </div>
      {partial || running ? (
        <div className="chapter-notes-gaps">
          {/* Where the gaps fall in the book, drawn to scale. */}
          <div className="chapter-notes-gaps-bar" aria-hidden="true">
            {book.missing.map(([first, last]) => (
              <i key={first} style={{ left: `${first / book.total * 100}%`, width: `${(last - first + 1) / book.total * 100}%` }} />
            ))}
          </div>
          <span>{running ? book.generation?.step : `Missing ${book.total - book.written === 1 ? "chapter" : "chapters"} ${missingChapters(book.missing)}${book.canMake ? "" : ". No text to work from."}`}</span>
        </div>
      ) : null}
      {problem ? <p className="admin-sync-schedule-error" role={error ? "alert" : undefined}>{problem}</p> : null}
    </div>
  );
}
