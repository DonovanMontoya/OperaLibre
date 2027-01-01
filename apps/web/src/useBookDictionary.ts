import { type RefObject, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ChapterNote } from "./api";
import {
  chapterStart,
  defineWords,
  glossaryEntries,
  noteEntries,
  ownEntries,
  type Reading,
  type SelectedWords
} from "./bookDictionary";
import type { EpubBook } from "./epub/index.ts";
import { type Glossary, isInGlossary, readGlossary, readWords, storyWords } from "./epubGlossary";
import type { Highlight } from "./highlights";

export type LoadChapterNotes = (signal: AbortSignal) => Promise<readonly ChapterNote[]>;

const NOTHING_READ: Reading = { words: new Set(), english: true };
const NO_NOTES: readonly ChapterNote[] = [];

/**
 * The words a book explains: in the reader's own notes, in its glossary and
 * in its chapter notes. Neither of the last two is read until `wanted`, so
 * opening a book costs nothing extra.
 */
export function useBookDictionary({
  epubRef,
  highlights,
  loadChapterNotes,
  heardSeconds,
  pageChapter,
  pageSection,
  range,
  wanted
}: {
  epubRef: RefObject<EpubBook | null>;
  highlights: readonly Highlight[];
  loadChapterNotes?: LoadChapterNotes;
  /** How much of the book has been listened to; past it, notes give things away. */
  heardSeconds: number;
  /** The title of the chapter on the page. */
  pageChapter: string | null;
  /** The file of the book on the page. */
  pageSection: number | null;
  /** The selected words, once their ends have settled. */
  range: Range | null;
  /** Something is selected. */
  wanted: boolean;
}) {
  const [glossary, setGlossary] = useState<Glossary | null>(null);
  const [earlier, setEarlier] = useState<{ before: number; words: Set<string> } | null>(null);
  const [notes, setNotes] = useState<readonly ChapterNote[]>(NO_NOTES);
  // Kept across selections, so putting one away does not start the reading over.
  const glossaryRef = useRef<Promise<Glossary> | null>(null);
  const filesRef = useRef(new Map<number, Promise<Set<string>>>());

  useEffect(() => {
    const book = epubRef.current;
    if (!wanted || glossaryRef.current || !book) return;
    glossaryRef.current = readGlossary(book);
    // A page that could not be fetched now is tried again with the next selection.
    glossaryRef.current.then(setGlossary, () => { glossaryRef.current = null; });
  }, [epubRef, wanted]);

  // Only a book with a glossary has its earlier pages searched for its names.
  useEffect(() => {
    const book = epubRef.current;
    if (!wanted || !glossary?.entries.length || !book || pageSection === null || earlier?.before === pageSection) return;
    let active = true;
    readWords(book, pageSection, glossary, filesRef.current, () => active).then(
      (words) => { if (active && words) setEarlier({ before: pageSection, words }); },
      () => undefined
    );
    return () => { active = false; };
  }, [earlier, epubRef, glossary, pageSection, wanted]);

  const loadRef = useRef(loadChapterNotes);
  loadRef.current = loadChapterNotes;
  useEffect(() => {
    if (!wanted || notes !== NO_NOTES || !loadRef.current) return;
    const controller = new AbortController();
    loadRef.current(controller.signal).then(
      (chapters) => { if (!controller.signal.aborted) setNotes(chapters); },
      () => undefined
    );
    return () => controller.abort();
  }, [notes, wanted]);

  const index = useMemo(
    () => [...ownEntries(highlights), ...glossaryEntries(glossary?.entries ?? []), ...noteEntries(notes)],
    [glossary, highlights, notes]
  );
  const pageSeconds = useMemo(() => chapterStart(notes, pageChapter), [notes, pageChapter]);
  const finished = heardSeconds === Number.POSITIVE_INFINITY;
  const reading = useMemo((): Reading | null => {
    const doc = range?.startContainer.ownerDocument;
    if (!range || !doc || !glossary?.entries.length || pageSection === null) return NOTHING_READ;
    const spans = glossary.spans.get(pageSection) ?? [];
    // Someone who has finished, or is reading the glossary itself, sees it as printed.
    if (finished || isInGlossary(range.startContainer, spans)) return null;
    const words = storyWords(doc, spans, range);
    if (earlier?.before === pageSection) earlier.words.forEach((word) => words.add(word));
    return { words, english: glossary.english };
  }, [earlier, finished, glossary, pageSection, range]);

  /** `at` is where the narration reads the selected words, when that is known. */
  return useCallback(
    (selected: SelectedWords, at: number) => defineWords(index, selected, Math.max(heardSeconds, pageSeconds, at), reading),
    [heardSeconds, index, pageSeconds, reading]
  );
}
