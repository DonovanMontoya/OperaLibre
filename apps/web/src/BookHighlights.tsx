import { ChevronRight, Highlighter, LoaderCircle } from "lucide-react";
import type { Highlight } from "./highlights";
import type { CompanionFile } from "./types";
import { useHighlights } from "./useHighlights";
import "./bookHighlights.css";

/** Every passage marked in a book's files, on the book's own page. */
export default function BookHighlights({ bookId, scope, synced, readerOpen, files, ownFileId, onOpen }: {
  bookId: string;
  scope: string;
  synced: boolean;
  /** The reader keeps these highlights up to date while it is open. */
  readerOpen: boolean;
  files: readonly CompanionFile[];
  ownFileId: string | null;
  onOpen: (highlight: Highlight) => void;
}) {
  const { highlights, waiting, answer } = useHighlights({ scope, bookId, synced, paused: readerOpen });
  if (highlights.length === 0) {
    // Laid out as the clips beside it are when there are none.
    return (
      <div className="book-clips">
        {answer === "waiting" && !readerOpen ? (
          <p role="status"><LoaderCircle size={16} className="spin" /> Loading highlights…</p>
        ) : (
          <div className="book-clips-empty">
            <Highlighter size={20} aria-hidden="true" />
            <div>
              <strong>{answer === "unreachable" ? "No highlights on this device" : "No highlights yet"}</strong>
              <p>{answer === "unreachable"
                ? "Any you made on other devices will show here once your server can be reached."
                : "In the ebook reader, select some text, then choose Highlight or Note."}</p>
            </div>
          </div>
        )}
      </div>
    );
  }
  return (
    <ul className="book-highlights">
      {highlights.map((highlight, index) => {
        const fileId = highlight.companionId ?? ownFileId;
        const missing = !files.some((file) => file.id === fileId && file.extension === "epub");
        const previous = highlights[index - 1];
        return (
          <li key={highlight.id}>
            {highlight.chapter && highlight.chapter !== previous?.chapter ? <h4>{highlight.chapter}</h4> : null}
            <button type="button" disabled={missing} onClick={() => onOpen(highlight)}>
              <span className="book-highlight-copy">
                <span className="book-highlight-text">{highlight.text}</span>
                {highlight.note ? <span className="book-highlight-note">{highlight.note}</span> : null}
                {missing ? <small>Its ebook is no longer with this book</small>
                  : waiting.has(highlight.id) ? <small>Waiting for the server</small> : null}
              </span>
              {missing ? null : <ChevronRight size={16} aria-hidden="true" />}
            </button>
          </li>
        );
      })}
    </ul>
  );
}
