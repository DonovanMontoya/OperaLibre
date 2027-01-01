import { lazy, type RefObject, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { type DictionaryEntry, plainLookup } from "./bookDictionary";
import type { ColorVision } from "./colorVision";
import { copyText } from "./copyText";
import type { EpubBook, EpubLocation, EpubRendition } from "./epub/index.ts";
import { rangeInBlock, rangePassage } from "./epub/rangeText.ts";
import type { DocumentSearchIndex } from "./epubDocumentIndex";
import { EpubDefinitionSheet } from "./EpubDefinitionSheet";
import { EpubHighlightSheet, EpubPassageNotice, type HighlightListProps } from "./EpubHighlights";
import { EpubSelectionLayer } from "./EpubSelectionLayer";
import { type Highlight, newHighlight } from "./highlights";
import { hasDeviceDictionary, lookUpOnDevice } from "./nativeDictionary";
import { type ReaderTheme, savedHighlightStyle } from "./readerTheme";
import type { SyncFragment } from "./types";
import { type LoadChapterNotes, useBookDictionary } from "./useBookDictionary";
import { useHighlightMarks } from "./useHighlightMarks";
import { useHighlights } from "./useHighlights";
import { useReaderSelection } from "./useReaderSelection";
import "./readerPassages.css";

/** How long a removed highlight can be brought back. */
const UNDO_MS = 8_000;

const QuoteShareSheet = lazy(() => import("./QuoteShareSheet"));

export type ReaderBookDetails = {
  bookId: string;
  title: string;
  /** Named on a shared quote. */
  author: string | null;
  /** The extra file being read; null for the book's own ebook. */
  companionId: string | null;
  /** Keep highlights on the server as well as on this device. */
  syncHighlights: boolean;
  loadCover?: (signal: AbortSignal) => Promise<HTMLImageElement | null>;
  /** The book's chapter notes, whose people and terms explain its words. */
  loadChapterNotes?: LoadChapterNotes;
  /** How much of the book has been listened to. */
  heardSeconds: number;
};

/** Everything a reader can do with a stretch of text: select, highlight, annotate and quote it. */
export function useReaderPassages({
  book,
  storageScope,
  viewerRef,
  epubRef,
  renditionRef,
  location,
  relayoutTick,
  chapterRender,
  chapterOfRange,
  pageChapter,
  theme,
  colorVision,
  ensureSearchIndex,
  sentenceAtText,
  onPlaySentence,
  onGoTo
}: {
  book: ReaderBookDetails;
  storageScope: string;
  viewerRef: RefObject<HTMLDivElement | null>;
  epubRef: RefObject<EpubBook | null>;
  renditionRef: RefObject<EpubRendition | null>;
  location: EpubLocation | null;
  relayoutTick: number;
  /** Counts chapters put on the page, the same one again included. */
  chapterRender: number;
  /** The chapter some text on the page is in, whatever the narration is reading. */
  chapterOfRange: (range: Range) => string | null;
  /** The chapter on the page, which the narration may not have reached. */
  pageChapter: string | null;
  theme: ReaderTheme;
  colorVision: ColorVision;
  ensureSearchIndex: (doc: Document) => DocumentSearchIndex;
  /** The narrated sentence at a place in the chapter, if there is one. */
  sentenceAtText: (doc: Document, node: Node, offset: number) => SyncFragment | null;
  onPlaySentence: (sentence: SyncFragment) => void;
  onGoTo: (cfi: string) => void;
}) {
  const selecting = useReaderSelection({ viewerRef, renditionRef, location, relayoutTick });
  const { selection, clear } = selecting;
  const store = useHighlights({
    scope: storageScope,
    bookId: book.bookId,
    companionId: book.companionId,
    synced: book.syncHighlights
  });
  const [open, setOpen] = useState<{ highlight: Highlight; isNew: boolean } | null>(null);
  const [quote, setQuote] = useState<string | null>(null);
  const [defined, setDefined] = useState<{ entry: DictionaryEntry; marked: Highlight; term: string | null } | null>(null);
  const [copied, setCopied] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const highlightAt = useHighlightMarks({
    renditionRef,
    highlights: store.highlights,
    chapterKey: location ? `${chapterRender}:${location.start.index}` : "",
    ensureSearchIndex,
    style: useMemo(() => savedHighlightStyle(theme, colorVision), [colorVision, theme])
  });

  const fromSelection = (): Highlight | null => {
    if (!selection) return null;
    const text = rangePassage(selection.range);
    return text ? newHighlight({
      bookId: book.bookId,
      companionId: book.companionId,
      cfi: selection.contents.cfiFromRange(selection.range),
      text,
      chapter: chapterOfRange(selection.range)
    }) : null;
  };
  const highlight = () => {
    const marked = fromSelection();
    if (marked) store.save(marked);
    clear();
  };
  const annotate = () => {
    const marked = fromSelection();
    if (marked) setOpen({ highlight: marked, isNew: true });
    clear();
  };
  const copyTimerRef = useRef(0);
  const copy = useCallback(async () => {
    if (!selection) return;
    if (!await copyText(rangePassage(selection.range))) {
      setProblem("The text could not be copied.");
      return;
    }
    setCopied(true);
    window.clearTimeout(copyTimerRef.current);
    copyTimerRef.current = window.setTimeout(() => setCopied(false), 1600);
  }, [selection]);
  // The browser knows nothing of a selection the reader drew, so its own copy
  // shortcut would do nothing.
  useEffect(() => {
    if (!selection?.drawn) return;
    const onKey = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey || event.key.toLowerCase() !== "c") return;
      if (event.target instanceof Element && event.target.matches("input, textarea")) return;
      if (window.getSelection()?.isCollapsed === false) return;
      event.preventDefault();
      void copy();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [copy, selection?.drawn]);

  const [removed, setRemoved] = useState<Highlight | null>(null);
  useEffect(() => {
    if (!removed) return;
    const timer = window.setTimeout(() => setRemoved(null), UNDO_MS);
    return () => window.clearTimeout(timer);
  }, [removed]);

  const openHighlight = useCallback((picked: Highlight) => setOpen({ highlight: picked, isNew: false }), []);
  const list: HighlightListProps = {
    highlights: store.highlights,
    waiting: store.waiting,
    onGoTo: (picked) => onGoTo(picked.cfi),
    onEdit: openHighlight
  };

  const lookUpInBook = useBookDictionary({
    epubRef,
    highlights: store.highlights,
    loadChapterNotes: book.loadChapterNotes,
    heardSeconds: book.heardSeconds,
    pageChapter,
    pageSection: location?.start.index ?? null,
    range: selection && !selection.moving ? selection.range : null,
    wanted: selection !== null
  });
  const lookUpWord = (term: string) => {
    lookUpOnDevice(term).catch(() => setProblem("This device has no dictionary to look that up in."));
  };
  const sentence = selection && !selection.moving
    ? sentenceAtText(selection.contents.document, selection.range.startContainer, selection.range.startOffset)
    : null;
  const selected = useMemo(() => (selection && !selection.moving ? rangeInBlock(selection.range) : null), [selection]);
  const definition = selected ? lookUpInBook(selected, sentence?.startSeconds ?? 0) : null;
  const plainTerm = useMemo(() => (selected && hasDeviceDictionary() ? plainLookup(selected) : null), [selected]);
  const notice = store.error ?? problem;
  const layer = selection ? (
    <EpubSelectionLayer
      selection={selection}
      viewerRef={viewerRef}
      layoutKey={`${chapterRender}:${relayoutTick}:${location?.start.cfi}`}
      copied={copied}
      definition={definition}
      onDefinition={() => {
        const marked = fromSelection();
        if (definition && marked) setDefined({ entry: definition, marked, term: plainTerm });
        clear();
      }}
      onLookUp={plainTerm ? () => {
        lookUpWord(plainTerm);
        clear();
      } : null}
      onGrab={selecting.grab}
      onDrag={selecting.extend}
      onRelease={selecting.finish}
      onHighlight={highlight}
      onNote={annotate}
      onQuote={() => {
        setQuote(rangePassage(selection.range));
        clear();
      }}
      onCopy={() => void copy()}
      onPlay={sentence ? () => {
        onPlaySentence(sentence);
        clear();
      } : null}
    />
  ) : null;
  const sheets = (
    <>
      {open ? (
        <EpubHighlightSheet
          key={open.highlight.id}
          highlight={open.highlight}
          isNew={open.isNew}
          onSave={store.save}
          onRemove={() => {
            setRemoved(store.remove(open.highlight));
            setOpen(null);
          }}
          onQuote={() => {
            setQuote(open.highlight.text);
            setOpen(null);
          }}
          onClose={() => setOpen(null)}
        />
      ) : null}
      {defined ? (
        <EpubDefinitionSheet
          entry={defined.entry}
          onWrite={() => {
            const { entry, marked } = defined;
            setOpen(entry.highlight ? { highlight: entry.highlight, isNew: false } : { highlight: marked, isNew: true });
            setDefined(null);
          }}
          onLookUp={defined.term ? () => lookUpWord(defined.term ?? "") : null}
          onClose={() => setDefined(null)}
        />
      ) : null}
      {quote !== null ? (
        <Suspense fallback={null}>
          <QuoteShareSheet text={quote} title={book.title} author={book.author} loadCover={book.loadCover} onClose={() => setQuote(null)} />
        </Suspense>
      ) : null}
      {notice ? (
        <EpubPassageNotice
          message={notice}
          onDismiss={() => {
            store.dismissError();
            setProblem(null);
          }}
        />
      ) : removed ? (
        <EpubPassageNotice
          message="Highlight removed."
          onUndo={() => {
            store.save(removed);
            setRemoved(null);
          }}
          onDismiss={() => setRemoved(null)}
        />
      ) : null}
    </>
  );

  return {
    ...selecting,
    /** Something is selected or being written about, so the page has to stay. */
    holdsPage: selection !== null || open !== null || defined !== null || quote !== null,
    highlightAt,
    openHighlight,
    list,
    layer,
    sheets
  };
}
