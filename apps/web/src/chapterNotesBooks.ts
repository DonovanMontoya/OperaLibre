import type { ChapterNotesBook } from "./api";

export type NotesGroupKind = "incomplete" | "none" | "unavailable" | "complete";

const isComplete = (book: ChapterNotesBook) => book.written >= book.total;

export function notesGroup(book: ChapterNotesBook): NotesGroupKind {
  if (isComplete(book)) return "complete";
  if (book.written > 0) return "incomplete";
  return book.canMake ? "none" : "unavailable";
}

/** Each group's books: incomplete ones nearest to done first, the rest by title. */
export function groupNotesBooks(books: readonly ChapterNotesBook[]) {
  const groups: Record<NotesGroupKind, ChapterNotesBook[]> = { incomplete: [], none: [], unavailable: [], complete: [] };
  for (const book of books) groups[notesGroup(book)].push(book);
  const byTitle = (a: ChapterNotesBook, b: ChapterNotesBook) => a.title.localeCompare(b.title);
  for (const group of Object.values(groups)) group.sort(byTitle);
  groups.incomplete.sort((a, b) => (a.total - a.written) - (b.total - b.written) || byTitle(a, b));
  return groups;
}

const MAX_RANGES = 6;

/** "3, 7–9", numbered from 1 as on the book's page, and cut short when the gaps are many. */
export function missingChapters(missing: ChapterNotesBook["missing"]) {
  const shown = missing.slice(0, MAX_RANGES)
    .map(([first, last]) => first === last ? String(first + 1) : `${first + 1}–${last + 1}`)
    .join(", ");
  const rest = missing.slice(MAX_RANGES).reduce((sum, [first, last]) => sum + last - first + 1, 0);
  return rest ? `${shown} and ${rest} more` : shown;
}

/** What a book's button does, or null when there is nothing it could add. */
export function notesAction(book: ChapterNotesBook, hasModel: boolean) {
  if (!book.canMake || isComplete(book)) return null;
  if (!hasModel) return book.saved < book.total ? "Transcribe" : null;
  return book.written ? `Add ${book.total - book.written} missing` : "Write notes";
}
