import { pause, RETRY_WAITS_MS } from "./chapterRetry.ts";
import type { SyncFragment, SyncWord } from "./types.ts";

/** Fetches one chapter's sentences with their word timings. */
export type LoadChapterWords = (href: string, signal: AbortSignal) => Promise<SyncFragment[]>;

// Words are kept beside the map, never written into it, so a map opened
// without them cannot be taken for a complete one. They go when the map does.
const wordsBySentence = new WeakMap<SyncFragment, SyncWord[]>();
const finishedChapters = new WeakMap<SyncFragment[], Set<string>>();

const sectionOf = (href: string) => href.split("#")[0];

/** The sentence with the word timings known for it so far. */
export function sentenceWithWords(fragment: SyncFragment): SyncFragment {
  const words = fragment.words?.length ? undefined : wordsBySentence.get(fragment);
  return words ? { ...fragment, words } : fragment;
}

/** The chapter narrated at a moment and the one after it, in narration order. */
export function chaptersNeedingWords(fragments: SyncFragment[], seconds: number): string[] {
  if (!fragments.length) return [];
  let low = 0;
  let high = fragments.length - 1;
  while (low < high) {
    const middle = (low + high + 1) >> 1;
    if (fragments[middle].startSeconds <= seconds) low = middle;
    else high = middle - 1;
  }
  const current = sectionOf(fragments[low].href);
  for (let index = low + 1; index < fragments.length; index += 1) {
    const next = sectionOf(fragments[index].href);
    if (next !== current) return [current, next];
  }
  return [current];
}

/**
 * Accept a chapter's words only when every one of its sentences is the same in
 * both answers. Otherwise a new sync replaced the map between the requests, and
 * the reader keeps the sentence timings it opened with.
 */
export function addChapterWords(fragments: SyncFragment[], href: string, chapter: SyncFragment[]): boolean {
  const mine = fragments.filter((fragment) => sectionOf(fragment.href) === href);
  const same = mine.length === chapter.length && mine.every((fragment, index) => {
    const other = chapter[index];
    return fragment.startSeconds === other.startSeconds && fragment.endSeconds === other.endSeconds
      && fragment.href === other.href && fragment.text === other.text;
  });
  if (!same) return false;
  mine.forEach((fragment, index) => {
    const words = chapter[index].words;
    if (words?.length) wordsBySentence.set(fragment, words);
  });
  return true;
}

/** Fetch the words of these chapters one after another, each at most once per map. */
export async function loadChapterWords(
  fragments: SyncFragment[],
  hrefs: string[],
  load: LoadChapterWords,
  signal: AbortSignal
) {
  let finished = finishedChapters.get(fragments);
  if (!finished) finishedChapters.set(fragments, finished = new Set());
  for (const href of hrefs) {
    for (const wait of [...RETRY_WAITS_MS, null]) {
      if (signal.aborted) return;
      if (finished.has(href)) break;
      const chapter = await load(href, signal).catch(() => null);
      if (signal.aborted) return;
      if (chapter) {
        addChapterWords(fragments, href, chapter);
        finished.add(href);
      } else if (wait !== null) {
        await pause(wait, signal);
      }
    }
  }
}
