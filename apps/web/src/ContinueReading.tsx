import { memo, useMemo, useState } from "react";
import { ArrowUp, ChevronDown, Pause, Play, X } from "lucide-react";
import { CoverArt } from "./CoverArt";
import { compactProgressLabel } from "./bookProgress";
import { bookProgressLabel } from "./formatting";
import { readStoredValue, writeStoredValue } from "./appStorage";
import { progressTimestamp } from "./reliability";
import { moveQueuedBook, moveQueuedBookEarlier, queuedBooks } from "./readingQueue";
import { useQueueReorder } from "./useQueueReorder";
import { useReadingQueue } from "./useReadingQueue";
import type { Book } from "./types";

export const ContinueReading = memo(function ContinueReading({
  books,
  onContinue,
  playbackBookId,
  isPlaying,
  playPending,
  onTogglePlayback,
  storageKey,
  onOpenBook
}: {
  books: Book[];
  storageKey: string;
  onOpenBook: (id: string) => void;
  onContinue: (book: Book, play?: boolean) => void;
  playbackBookId: string | null;
  isPlaying: boolean;
  playPending: boolean;
  onTogglePlayback: () => void;
}) {
  const reading = useMemo(() => books
    .filter((book) => book.progress?.status === "inProgress")
    .sort((a, b) => Number(b.id === playbackBookId) - Number(a.id === playbackBookId) || progressTimestamp(b.progress!.updatedAt) - progressTimestamp(a.progress!.updatedAt)), [books, playbackBookId]);

  const [ids, saveIds] = useReadingQueue(storageKey);
  const [notice, setNotice] = useState("");
  // Folding the queue is a per-device view choice, kept beside the queue itself.
  const collapsedKey = `${storageKey}.collapsed`;
  const [collapsed, setCollapsed] = useState(() => readStoredValue(collapsedKey) === "1");
  function toggleCollapsed() {
    const next = !collapsed;
    setCollapsed(next);
    writeStoredValue(collapsedKey, next ? "1" : "0");
  }
  // A planned book that is now in progress is already listed with the others.
  const planned = queuedBooks(ids, books).filter(book => book.progress?.status !== "inProgress");
  // Planned IDs with no book to show (offline, or outside this library view)
  // stay stored; say so rather than letting the plan look silently shorter.
  const knownIds = new Set(books.map(book => book.id));
  const unavailable = ids.filter(id => !knownIds.has(id)).length;
  function save(next: string[], message: string) {
    setNotice(saveIds(next) ? message : "Your queue could not be saved. Check available device storage and try again.");
  }
  const plannedIds = planned.map(book => book.id);
  const [section, setSection] = useState<HTMLElement | null>(null);
  // A dragged book lands where it is seen, so only a failed save needs saying.
  useQueueReorder(section, plannedIds, (id, index) => save(moveQueuedBook(ids, id, index, plannedIds), ""));

  const noticeLine = <p className="queue-notice" role="status">{notice}</p>;

  const rows = [
    ...reading.map((book) => {
      const percent = book.progress?.percentComplete;
      const progress = percent == null ? null : Math.min(100, Math.max(0, percent));
      return (
        <li key={book.id} className={`continue-reading-row${book.id === playbackBookId ? " is-playback-book" : ""}`}>
          <button
            type="button"
            className="continue-reading-book"
            aria-label={`Continue reading ${book.title}`}
            onClick={() => onContinue(book)}
          >
            <CoverArt book={book} size="small" />
            <span className="continue-reading-copy">
              <strong>{book.title}</strong>
              {book.author ? <span className="continue-reading-author">{book.author}</span> : null}
              <span className="continue-reading-progress">
                <span>{bookProgressLabel(book)}</span>
                {progress !== null ? <span>{compactProgressLabel(book)}</span> : null}
              </span>
              {progress !== null ? (
                <span className="continue-reading-meter" aria-hidden="true">
                  <i style={{ width: `${progress}%` }} />
                </span>
              ) : null}
            </span>
          </button>
          <button
            type="button"
            className="continue-reading-play"
            aria-label={`${book.id === playbackBookId && (isPlaying || playPending) ? "Pause" : "Play"} ${book.title}`}
            onClick={() => book.id === playbackBookId ? onTogglePlayback() : onContinue(book, true)}
          >
            {book.id === playbackBookId && (isPlaying || playPending) ? <Pause size={14} fill="currentColor" aria-hidden="true" /> : <Play size={14} fill="currentColor" aria-hidden="true" />}
          </button>
        </li>
      );
    }),
    ...planned.map((book, index) => (
      <li key={book.id} className="continue-reading-row queue-row" data-queue-id={book.id}>
        <button
          type="button"
          className="continue-reading-book"
          aria-label={`Open ${book.title}`}
          onClick={() => onOpenBook(book.id)}
        >
          <CoverArt book={book} size="small" />
          <span className="continue-reading-copy">
            <strong>{book.title}</strong>
            {book.author ? <span className="continue-reading-author">{book.author}</span> : null}
            <span className="continue-reading-progress">{bookProgressLabel(book)}</span>
          </span>
        </button>
        <span className="queue-actions">
          <button type="button" className="queue-move" disabled={index === 0} aria-label={`Move ${book.title} earlier`} title="Move earlier" onClick={() => save(moveQueuedBookEarlier(ids, book.id, plannedIds), `${book.title} moved earlier.`)}><ArrowUp size={16} aria-hidden="true" /></button>
          <button type="button" className="queue-remove" aria-label={`Remove ${book.title} from Up Next`} title="Remove from Up Next" onClick={() => save(ids.filter(id => id !== book.id), `${book.title} removed from Up Next.`)}><X size={16} aria-hidden="true" /></button>
        </span>
        <button
          type="button"
          className="continue-reading-play"
          aria-label={`Start ${book.title}`}
          onClick={() => onContinue(book, true)}
        >
          <Play size={14} fill="currentColor" aria-hidden="true" />
        </button>
      </li>
    ))
  ];

  const upNextToggle = (count: number) => (
    <button type="button" className="continue-reading-toggle" aria-expanded={!collapsed} onClick={toggleCollapsed}>
      <ChevronDown className="continue-reading-chevron" size={14} strokeWidth={2} aria-hidden="true" />
      Up next <span>{count}</span>
    </button>
  );
  // With nothing in progress the whole list is the queue, so folding hides all of it.
  const queueOnly = !reading.length;

  return (
    <>
      {rows.length + unavailable > 0 ? <section ref={setSection} className={`continue-reading${collapsed ? " is-collapsed" : ""}`} aria-label="Listening and queue">
        <header className="continue-reading-heading">
          <h2>{queueOnly ? upNextToggle(rows.length) : "Now listening"}</h2>
        </header>
        {/* The first book stands apart so the open Duo can give it a leaf while the
            rest scroll in a row beside it. */}
        {rows.length > 0 && !(queueOnly && collapsed) ? <ul className="continue-reading-list continue-reading-lead">{rows[0]}</ul> : null}
        {rows.length > 1 ? <div className="continue-reading-up-next">{queueOnly ? null : <h3>{upNextToggle(rows.length - 1)}</h3>}{collapsed ? null : <ul className="continue-reading-list continue-reading-rest">{rows.slice(1)}</ul>}</div> : null}
        {rows.length === 1 && !(queueOnly && collapsed) ? <div className="queue-hint"><strong>Up next</strong><p>Open a book and choose Add to Up Next to line it up here.</p></div> : null}
        {unavailable > 0 ? <p className="queue-unavailable">{unavailable === 1 ? "1 planned book isn’t available right now." : `${unavailable} planned books aren’t available right now.`} {unavailable === 1 ? "It stays" : "They stay"} in your plan.</p> : null}
        {noticeLine}
      </section> : noticeLine}
      <h2 className="continue-reading-library-heading">Library</h2>
    </>
  );
});
