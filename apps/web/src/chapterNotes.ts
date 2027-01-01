import { type ChapterNote, getBookChapterNotes, getChapterNotesStatus } from "./api";
import { isDemoMode } from "./demo";

/** The notes written so far for a book's chapters; none where the experiment is off. */
export async function loadChapterNotes(bookId: string, signal: AbortSignal): Promise<readonly ChapterNote[]> {
  if (isDemoMode() || !(await getChapterNotesStatus()).enabled) return [];
  return (await getBookChapterNotes(bookId, signal)).chapters;
}
