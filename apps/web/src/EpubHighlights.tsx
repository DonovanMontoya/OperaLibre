import { Pencil, Quote, Trash2, X } from "lucide-react";
import { type MouseEvent, type ReactNode, useState } from "react";
import { isOwnTerm } from "./bookDictionary";
import { type Highlight, HIGHLIGHT_NOTE_MAX } from "./highlights";
import { useModalFocus } from "./useModalFocus";

/**
 * iOS centres a field it focuses in what the keyboard leaves of the screen,
 * sliding the whole reader under the clock. The card is already placed above
 * the keyboard, so a tap focuses the note without that.
 */
function focusInPlace(event: MouseEvent<HTMLTextAreaElement>) {
  const field = event.currentTarget;
  if (document.activeElement === field || !document.documentElement.classList.contains("platform-ios")) return;
  event.preventDefault();
  field.focus({ preventScroll: true });
  field.setSelectionRange(field.value.length, field.value.length);
}

/** Pressing a button must not take focus from the note: the card would drop out from under the finger. */
function keepNoteFocused(event: MouseEvent<HTMLElement>) {
  if ((event.target as Element).closest("button")) event.preventDefault();
}

/** One highlight: the passage, its note, and what can be done with it. */
export function EpubHighlightSheet({
  highlight,
  isNew,
  onSave,
  onQuote,
  onRemove,
  onClose
}: {
  highlight: Highlight;
  /** Not saved yet: closing the sheet leaves nothing behind. */
  isNew: boolean;
  onSave: (highlight: Highlight) => void;
  onQuote: () => void;
  onRemove: () => void;
  onClose: () => void;
}) {
  const [note, setNote] = useState(highlight.note ?? "");
  const changed = isNew || note.trim() !== (highlight.note ?? "");
  const save = () => {
    if (changed) onSave({ ...highlight, note: note.trim() || null });
    onClose();
  };
  // A note already typed is kept however the sheet is closed.
  const dismiss = () => (isNew && !note.trim() ? onClose() : save());
  const sheetRef = useModalFocus<HTMLElement>(dismiss);
  return (
    <div className="epub-sheet-layer epub-passage-layer" role="presentation" onMouseDown={keepNoteFocused}>
      <button type="button" className="epub-sheet-scrim" aria-label="Close highlight" tabIndex={-1} onClick={dismiss} />
      <section className="epub-sheet epub-highlight-sheet" ref={sheetRef} role="dialog" aria-modal="true" aria-label={isNew ? "Add a note" : "Highlight"} data-modal-keep-scroll tabIndex={-1}>
        <div className="epub-sheet-grabber" aria-hidden="true" />
        {/* On top, where the keyboard and its bar cannot cover the way to save. */}
        <header className="epub-highlight-heading">
          <p>{highlight.chapter}</p>
          {/* Reading a note back must not raise the keyboard over it. */}
          <button type="button" className="epub-passage-button primary" data-modal-initial-focus={isNew ? undefined : ""} onClick={save}>{isNew || changed ? "Save" : "Done"}</button>
        </header>
        <blockquote>{highlight.text}</blockquote>
        <label className="epub-highlight-note">
          <span>Note</span>
          <textarea
            value={note}
            rows={3}
            maxLength={HIGHLIGHT_NOTE_MAX}
            placeholder={isOwnTerm(highlight.text) ? "A note or your own definition. It shows whenever you select this word." : "What do you want to remember?"}
            data-modal-initial-focus={isNew ? "" : undefined}
            onMouseDown={focusInPlace}
            onChange={(event) => setNote(event.target.value)}
          />
        </label>
        {isNew ? null : (
          <div className="epub-highlight-actions">
            <button type="button" className="epub-passage-button" onClick={onRemove}><Trash2 size={16} /><span>Remove</span></button>
            <button type="button" className="epub-passage-button" onClick={onQuote}><Quote size={16} /><span>Share quote</span></button>
          </div>
        )}
      </section>
    </div>
  );
}

export type HighlightListProps = {
  highlights: Highlight[];
  /** Saved here and not yet on the server. */
  waiting: ReadonlySet<string>;
  onGoTo: (highlight: Highlight) => void;
  onEdit: (highlight: Highlight) => void;
};

function EpubHighlightList({ highlights, waiting, onGoTo, onEdit, onPicked }: HighlightListProps & { onPicked?: () => void }) {
  return (
    <ul className="epub-highlight-list">
      {highlights.map((highlight, index) => (
        <li key={highlight.id}>
          {highlight.chapter && highlight.chapter !== highlights[index - 1]?.chapter ? <h4>{highlight.chapter}</h4> : null}
          <div className="epub-highlight-row">
            <button
              type="button"
              onClick={() => {
                onGoTo(highlight);
                onPicked?.();
              }}
            >
              <span className="epub-highlight-text">{highlight.text}</span>
              {highlight.note ? <span className="epub-highlight-remark">{highlight.note}</span> : null}
              {waiting.has(highlight.id) ? <small>Waiting for the server</small> : null}
            </button>
            <button
              type="button"
              className="epub-icon-button"
              aria-label={`Edit highlight: ${highlight.text.slice(0, 60)}`}
              onClick={() => onEdit(highlight)}
            >
              <Pencil size={16} />
            </button>
          </div>
        </li>
      ))}
    </ul>
  );
}

/** The table of contents, sharing its place with the highlights once there are some. */
export function EpubContentsTabs({ list, onPicked, children }: {
  list: HighlightListProps;
  onPicked?: () => void;
  children: ReactNode;
}) {
  const [picked, setPicked] = useState<"chapters" | "highlights">("chapters");
  if (list.highlights.length === 0) return children;
  return (
    <>
      <div className="epub-contents-tabs" role="group" aria-label="Show">
        <button type="button" aria-pressed={picked === "chapters"} onClick={() => setPicked("chapters")}>Chapters</button>
        <button type="button" aria-pressed={picked === "highlights"} onClick={() => setPicked("highlights")}>
          Highlights <span>{list.highlights.length}</span>
        </button>
      </div>
      {picked === "chapters" ? children : <EpubHighlightList {...list} onPicked={onPicked} />}
    </>
  );
}

export function EpubPassageNotice({ message, onUndo, onDismiss }: { message: string; onUndo?: () => void; onDismiss: () => void }) {
  return (
    <div className="epub-passage-notice" role={onUndo ? "status" : "alert"}>
      <span>{message}</span>
      {onUndo ? <button type="button" className="epub-passage-undo" onClick={onUndo}>Undo</button> : null}
      <button type="button" aria-label="Dismiss" onClick={onDismiss}><X size={16} /></button>
    </div>
  );
}
