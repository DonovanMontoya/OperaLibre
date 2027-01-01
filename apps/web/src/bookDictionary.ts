import type { ChapterNote } from "./api";
import type { GlossaryEntry } from "./epubGlossary";
import type { Highlight } from "./highlights";
import { LABEL_MATCH_THRESHOLD, parseReadalongLabel, readalongMatchScore } from "./readalong.ts";

/** What one book means by a word: the reader's own note, its printed glossary, or its chapter notes. */
export type DictionaryEntry = {
  term: string;
  definition: string;
  source: "yours" | "glossary" | "notes";
  /** The chapter whose notes it is from. */
  chapter?: string;
  /** The reader's highlight it is from. */
  highlight?: Highlight;
  /** All of it, when `definition` leaves out what may give the story away. */
  withheld?: string;
};

type Token = { word: string; start: number; end: number };
type IndexedEntry = {
  entry: DictionaryEntry;
  /** Every way the term is written, as words. */
  names: string[][];
  /** The term as written, for scripts that put no spaces between words. */
  plain: string;
  /** Found from any one of its words, not only when all of it is selected. */
  fromPart: boolean;
  person: boolean;
  /** Seconds into the narration from which it gives nothing away. */
  from: number;
};
export type DictionaryIndex = readonly IndexedEntry[];

/** A note on more words than this is about a passage, not a word. */
const OWN_TERM_WORDS = 4;
/** Longer selections are for quoting. */
const LOOKUP_WORDS = 6;

/** Words that come before a name without being part of it. */
const LEADING = new Set([
  "a", "an", "the", "mr", "mrs", "ms", "miss", "dr", "doctor", "sir", "lord", "lady", "king", "queen", "prince",
  "princess", "duke", "duchess", "baron", "baroness", "count", "countess", "captain", "father", "mother", "brother",
  "sister", "uncle", "aunt", "professor", "general", "colonel", "major", "sergeant", "lieutenant", "saint", "st"
]);
/** Words inside a name that say nothing about whose it is. */
const FILLER = new Set([...LEADING, "of", "and", "de", "la", "le", "von", "van", "der", "da", "di", "del", "young", "old", "elder", "younger"]);

function tokens(text: string): Token[] {
  return Array.from(text.matchAll(/[\p{L}\p{N}][\p{L}\p{N}\p{M}\u00AD'’ʼ]*/gu), (match) => ({
    word: match[0]
      .normalize("NFKD")
      .replace(/[\p{M}\u00AD]/gu, "")
      .toLowerCase()
      .replace(/['’ʼ]s$/, "")
      .replace(/['’ʼ]/g, ""),
    start: match.index,
    end: match.index + match[0].length
  }));
}

const words = (text: string) => tokens(text).map((token) => token.word);

function withoutLeading(name: string[]): string[] {
  let from = 0;
  while (from < name.length - 1 && LEADING.has(name[from])) from += 1;
  return name.slice(from);
}

/** A word, and the plural or singular it may be of. */
const formsOf = (word: string) => [word, ...[
  `${word}s`, `${word}es`, word.replace(/y$/, "ies"), word.replace(/s$/, ""), word.replace(/es$/, ""), word.replace(/ies$/, "y")
].filter((form) => Math.min(form.length, word.length) > 2)];
const sameWord = (a: string, b: string) => formsOf(a).includes(b);

/** "Tomas Velling (Ash'Kel)", "Ostrel, Marten" and "Tarn-Ivo / Maker" each go by more than one name. */
function namesOf(term: string): string[][] {
  const aside = Array.from(term.matchAll(/[([]([^)\]]+)[)\]]/g), (match) => match[1]);
  const main = term.replace(/[([][^)\]]*[)\]]?/g, " ");
  const written = [...main.split("/"), ...aside].flatMap((name) => {
    const parts = name.split(",");
    return parts.length === 2 ? [name, `${parts[1]} ${parts[0]}`] : [name];
  });
  const names = [term, ...written].map((name) => withoutLeading(words(name))).filter((name) => name.length > 0);
  return Array.from(new Map(names.map((name) => [name.join(" "), name])).values());
}

const plainText = (text: string) => text.normalize("NFKC").replace(/\u00AD/g, "").trim().toLowerCase();

function indexed(entry: DictionaryEntry, rest: Partial<IndexedEntry> = {}): IndexedEntry | null {
  const names = namesOf(entry.term);
  return names.length > 0 && entry.definition.trim()
    ? { entry, names, plain: plainText(entry.term), fromPart: true, person: false, from: 0, ...rest }
    : null;
}

const present = <T,>(value: T | null): value is T => value !== null;

/** A highlight of a word or a name, with a note on it, is the reader's own definition. */
export function ownEntries(highlights: readonly Highlight[]): DictionaryIndex {
  return highlights
    .filter((highlight) => highlight.note?.trim() && isOwnTerm(highlight.text))
    .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))
    .map((highlight) => indexed(
      { term: trimmedTerm(highlight.text), definition: highlight.note ?? "", source: "yours", highlight },
      // "he said" must not come up for every "said"; "Amber Warden" may for "Amber".
      { fromPart: highlight.text.split(/\s+/).every((word) => /^\P{L}*\p{Lu}/u.test(word)) }
    ))
    .filter(present);
}

/** Few enough words that a note on them defines them. */
export function isOwnTerm(text: string): boolean {
  const count = tokens(text).length;
  return count > 0 && count <= OWN_TERM_WORDS && !text.includes("\n");
}

/** Without the punctuation a held word brings along. */
function trimmedTerm(text: string): string {
  const term = text.trim().replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}).\]]+$/gu, "").replace(/\.+$/, "");
  return (/[([]/.test(term) ? term : term.replace(/[)\].]+$/, "")).replace(/['’]s$/, "") || text.trim();
}

export function glossaryEntries(entries: readonly GlossaryEntry[]): DictionaryIndex {
  return entries
    .map(({ term, definition, person = false }) => indexed({ term, definition, source: "glossary" }, { person }))
    .filter(present);
}

/**
 * What chapter notes say about a book's words, the entries to prefer first.
 * Newer notes define a word twice: as it first comes up, shown inside the
 * chapter, and as it stands at the end, shown once that is over, so the answer
 * grows as the book goes on. Older notes only have lines of "Name: what it
 * is", which may tell how the chapter ends, so they wait for its end.
 */
export function noteEntries(chapters: readonly ChapterNote[]): DictionaryIndex {
  const inOrder = [...chapters].sort((a, b) => a.startSeconds - b.startSeconds);
  const end = (note: ChapterNote) => note.endSeconds ?? Number.POSITIVE_INFINITY;
  const defined = (note: ChapterNote, level: "intro" | "known") => (note.dictionary ?? []).map(({ name, person, ...levels }) => indexed(
    { term: name, definition: levels[level], source: "notes", chapter: note.title },
    { person, from: level === "intro" ? note.startSeconds : end(note) }
  ));
  const read = (note: ChapterNote, line: string, person: boolean) => {
    const colon = line.search(/[:：]/);
    if (colon < 1) return null;
    const term = line.slice(0, colon).replace(/^[\s*_•-]+|[\s*_]+$/g, "");
    const definition = line.slice(colon + 1).replace(/^[\s*_]+/, "").trim();
    return indexed({ term, definition, source: "notes", chapter: note.title }, { person, from: end(note) });
  };
  return [
    ...[...inOrder].reverse().flatMap((note) => defined(note, "known")),
    ...inOrder.flatMap((note) => defined(note, "intro")),
    ...inOrder.filter((note) => !note.dictionary?.length).flatMap((note) => [
      ...(note.terms ?? []).map((line) => read(note, line, false)),
      ...(note.people ?? []).map((line) => read(note, line, true))
    ])
  ].filter(present);
}

/** Every word of a text, to look for names in. */
export function wordSet(text: string): Set<string> {
  return new Set(words(text));
}

/** What tells how someone ends up, or what was kept from the reader. */
const FATE = /\b(dies|died|dying|dead|deaths?|deceased|perish(es|ed)?|widow(s|ed|er)?|kill(s|ed|er|ing)?|murder(s|ed|er)?|slain|slays|slew|executed|sacrific(es|ed)|betray(s|ed|er|al)?|traitor|reveal(s|ed)?|secretly|in disguise|true identity|real name|actually|turns out|becomes?|became)\b/i;

/** Ends of sentences, but not the stop of "Dr." or an initial. */
const SENTENCES = /(?<=[.!?;][”"’')\]]*)(?<!(?<!\p{L})\p{Lu}\p{L}{0,2}\.)\s+/u;

const isCapital = (text: string, token: Token) => /^\p{Lu}/u.test(text.slice(token.start));

/** What the reader has come across. Null in its place shows a glossary as printed. */
export type Reading = {
  words: ReadonlySet<string>;
  /** The glossary is in English, the only language whose tellings are recognized. */
  english: boolean;
};

/**
 * A printed glossary's definition with only the parts that are safe where the
 * reader is. It was written for someone who has finished the book, so a
 * sentence waits when it tells someone's fate, or has a name in it that the
 * pages so far have not: any capitalized word, or a word of any listed term.
 * It errs towards holding back, since the reader can ask for the rest.
 */
export function withoutSpoilers(entry: DictionaryEntry, index: DictionaryIndex, chosen: string, { words: read, english }: Reading): DictionaryEntry {
  const met = wordSet(chosen);
  const isMet = (word: string) => formsOf(word).some((form) => read.has(form) || met.has(form));
  // "Bram (the Ferryman)" gives a secret away to someone who has met only one of the two.
  const givesName = entry.term.split(/[()[\]/]/).some((name) => {
    const own = tokens(name).filter((token) => isCapital(name, token) && !FILLER.has(token.word));
    return own.length > 0 && !own.some(({ word }) => isMet(word));
  });
  if (givesName) return { ...entry, term: trimmedTerm(chosen), definition: "", withheld: `${entry.term}: ${entry.definition}` };
  if (!english) return { ...entry, definition: "", withheld: entry.definition };

  const own = wordSet(entry.term);
  const listed = new Set(index.filter((item) => item.entry.source !== "yours").flatMap(({ names }) => names.flat()));
  const parts = entry.definition.split(SENTENCES);
  const safe = parts.filter((part) => !FATE.test(part) && tokens(part).every((token, at) => {
    const { word } = token;
    const names = (at > 0 && isCapital(part, token)) || formsOf(word).some((form) => listed.has(form));
    return !names || word.length < 2 || FILLER.has(word) || own.has(word) || isMet(word);
  }));
  return safe.length === parts.length ? entry : { ...entry, definition: safe.join(" ").replace(/;$/, "."), withheld: entry.definition };
}

/** Where the chapter on the page starts in the narration, or 0 when its title fits none or several. */
export function chapterStart(chapters: readonly ChapterNote[], label: string | null): number {
  if (!label) return 0;
  const target = parseReadalongLabel(label);
  const scored = chapters.map((note) => ({ note, score: readalongMatchScore(target, parseReadalongLabel(note.title)) }));
  const best = Math.max(0, ...scored.map(({ score }) => score));
  const fits = scored.filter(({ score }) => score === best);
  return best >= LABEL_MATCH_THRESHOLD && fits.length === 1 ? fits[0].note.startSeconds : 0;
}

export type SelectedWords = {
  /** The text the words are part of, and where they are in it. */
  text: string;
  start: number;
  end: number;
};

/** The run of words selected, taking in one that is only partly selected. */
function selectedTokens(all: Token[], { start, end }: SelectedWords): [number, number] | null {
  const first = all.findIndex((token) => token.end > start);
  let last = all.length - 1;
  while (last >= 0 && all[last].start >= end) last -= 1;
  return first >= 0 && last >= first ? [first, last + 1] : null;
}

/** The words to look up in a dictionary of the language; null when too much is selected. */
export function plainLookup(selected: SelectedWords): string | null {
  const term = trimmedTerm(selected.text.slice(selected.start, selected.end).replace(/\u00AD/g, "").replace(/\s+/g, " "));
  const count = tokens(term).length;
  return count > 0 && count <= 3 && term.length <= 60 ? term : null;
}

/** The longest name covering the selected words: "Amber" in "an Amber Warden" finds "Amber Warden". */
function longestMatch(index: DictionaryIndex, all: Token[], from: number, to: number): DictionaryEntry | null {
  let best: { entry: DictionaryEntry; length: number; exact: boolean } | null = null;
  for (const { entry, names, fromPart } of index) {
    for (const name of names) {
      if (name.length < to - from || (!fromPart && name.length !== to - from)) continue;
      if (best && (name.length < best.length || (name.length === best.length && best.exact))) continue;
      for (let at = Math.max(0, to - name.length); at <= from; at += 1) {
        const covers = name.every((word, step) => {
          const seen = all[at + step]?.word;
          return seen !== undefined && (step === name.length - 1 ? sameWord(seen, word) : seen === word);
        });
        if (!covers) continue;
        const exact = all[at + name.length - 1].word === name[name.length - 1];
        if (!best || name.length > best.length || exact) best = { entry, length: name.length, exact };
      }
    }
  }
  return best?.entry ?? null;
}

/** Whether two entries are on one person: "Tomas Velling" is also "Tomas J. Velling". */
const samePerson = (a: IndexedEntry, b: IndexedEntry) => a.names.some((one) => b.names.some((other) =>
  one.every((word) => other.includes(word)) || other.every((word) => one.includes(word))));

/** The one person a lone first or last name can mean, among those met so far. */
function namedPerson(index: DictionaryIndex, word: string): DictionaryEntry | null {
  if (word.length < 3 || FILLER.has(word)) return null;
  const people = index.filter(({ person, names }) => person && names.some((name) => name.includes(word)));
  return people.length > 0 && people.every((one) => people.every((other) => samePerson(one, other))) ? people[0].entry : null;
}

/**
 * What the book means by the selected words. The reader's own notes come
 * first, then the printed glossary, then chapter notes up to `position`
 * seconds into the narration.
 */
export function findEntry(index: DictionaryIndex, selected: SelectedWords, position: number): DictionaryEntry | null {
  const all = tokens(selected.text);
  const span = selectedTokens(all, selected);
  if (!span) return null;
  let [from] = span;
  const [, to] = span;
  if (to - from > LOOKUP_WORDS) return null;
  while (from < to - 1 && LEADING.has(all[from].word)) from += 1;

  const chosen = selected.text.slice(selected.start, selected.end);
  // "She will go" does not mean someone called Will.
  const lowercase = /\p{Ll}/u.test(chosen) && !/\p{Lu}/u.test(chosen);
  const open = index.filter((item) => item.from <= position && !(item.person && lowercase));
  const plain = plainText(chosen);
  for (const source of ["yours", "glossary", "notes"] as const) {
    const entries = open.filter(({ entry }) => entry.source === source);
    const found = entries.find((item) => item.plain === plain)?.entry ?? longestMatch(entries, all, from, to);
    if (found) return found;
  }
  const person = to - from === 1 && isCapital(selected.text, all[from]) ? namedPerson(open, all[from].word) : null;
  if (person) return person;
  // French and Italian run a short word into the next: "l’Ordre".
  const elided = /^\P{L}*\p{L}{1,3}['’ʼ](?=\p{L}{2})/u.exec(chosen)?.[0].length;
  return elided
    ? findEntry(index, { text: selected.text.slice(selected.start + elided), start: 0, end: chosen.length - elided }, position)
    : null;
}

/** What to tell the reader about the selected words, given what they have read. */
export function defineWords(index: DictionaryIndex, selected: SelectedWords, position: number, reading: Reading | null): DictionaryEntry | null {
  const found = findEntry(index, selected, position);
  if (found?.source !== "glossary" || !reading) return found;
  const safe = withoutSpoilers(found, index, selected.text.slice(selected.start, selected.end), reading);
  // Chapter notes that say something beat a glossary that may not.
  return safe.definition ? safe : findEntry(index.filter(({ entry }) => entry.source !== "glossary"), selected, position) ?? safe;
}
