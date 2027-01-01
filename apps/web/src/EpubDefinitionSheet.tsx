import { BookOpenText, NotebookPen } from "lucide-react";
import type { DictionaryEntry } from "./bookDictionary";
import { useState } from "react";
import { useModalFocus } from "./useModalFocus";

function provenance({ source, chapter }: DictionaryEntry): string {
  if (source === "yours") return "Your note";
  if (source === "glossary") return "From this book’s glossary";
  return chapter ? `From the chapter notes for ${chapter}` : "From the chapter notes";
}

/** Everything a book says about a word, with the reader's own words a tap away. */
export function EpubDefinitionSheet({
  entry,
  onWrite,
  onLookUp,
  onClose
}: {
  entry: DictionaryEntry;
  /** Opens the reader's note on this word, a new one unless it already has one. */
  onWrite: () => void;
  onLookUp: (() => void) | null;
  onClose: () => void;
}) {
  const [showAll, setShowAll] = useState(false);
  const sheetRef = useModalFocus<HTMLElement>(onClose);
  return (
    <div className="epub-sheet-layer epub-passage-layer" role="presentation">
      <button type="button" className="epub-sheet-scrim" aria-label="Close definition" tabIndex={-1} onClick={onClose} />
      <section className="epub-sheet epub-definition-sheet" ref={sheetRef} role="dialog" aria-modal="true" aria-label={entry.term} tabIndex={-1}>
        <div className="epub-sheet-grabber" aria-hidden="true" />
        <header className="epub-highlight-heading">
          <h2>{entry.term}</h2>
          <button type="button" className="epub-passage-button primary" onClick={onClose}>Done</button>
        </header>
        {entry.definition || showAll ? <p className="epub-definition-text">{showAll ? entry.withheld : entry.definition}</p> : null}
        {entry.withheld && !showAll ? (
          <p className="epub-definition-text">
            {entry.definition ? "The rest" : "The book’s definition"} mentions things you may not have read yet.{" "}
            <button type="button" className="epub-definition-rest" onClick={() => setShowAll(true)}>Show it anyway</button>
          </p>
        ) : null}
        <small>{provenance(entry)}</small>
        <div className="epub-highlight-actions">
          <button type="button" className="epub-passage-button" onClick={onWrite}>
            <NotebookPen size={16} /><span>{entry.source === "yours" ? "Edit note" : "Write my own"}</span>
          </button>
          {onLookUp ? (
            <button type="button" className="epub-passage-button" onClick={onLookUp}><BookOpenText size={16} /><span>Look up</span></button>
          ) : null}
        </div>
      </section>
    </div>
  );
}
