import type { ChapterNote } from "./api";
import type { Book, Chapter } from "./types";

export function chapterNoteCoverage(
  book: { title: Book["title"]; chapters: Pick<Chapter, "title" | "startSeconds">[] },
  notes: readonly ChapterNote[]
) {
  const chapters = book.chapters.length ? book.chapters : [{ title: book.title, startSeconds: 0 }];
  const summaries = notes.filter(note => {
    const chapter = chapters[note.index];
    return chapter && chapter.title === note.title && chapter.startSeconds === note.startSeconds && note.summary?.trim();
  });
  const saved = new Set(summaries.map(note => note.index));
  const slots = chapters.map((_, index) => saved.has(index));
  const ranges: string[] = [];
  for (let i = 0; i < slots.length; i++) {
    if (slots[i]) continue;
    const start = i;
    while (slots[i + 1] === false) i++;
    ranges.push(start === i ? String(i + 1) : `${start + 1}–${i + 1}`);
  }
  return { slots, summaries, count: saved.size, missing: slots.length - saved.size, ranges };
}
