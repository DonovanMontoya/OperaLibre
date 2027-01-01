import type { EpubBook, EpubSection } from "./epub/index.ts";
import { wordSet } from "./bookDictionary.ts";
import { blockOf, textNodesIn } from "./epub/rangeText.ts";
import { anchorId, type FlattenedTocItem, flattenToc } from "./epubDocumentIndex.ts";

export type GlossaryEntry = {
  term: string;
  definition: string;
  /** From a list of characters, who may go by one of their names. */
  person?: boolean;
};

/** The part of a file a glossary takes up, between two element ids; null is the file's own start or end. */
type Span = { from: string | null; until: string | null };
const WHOLE_FILE: Span = { from: null, until: null };

/** The glossary, and where in each file of the book it is printed: it may share one with the story. */
export type Glossary = { entries: GlossaryEntry[]; spans: ReadonlyMap<number, readonly Span[]>; english: boolean };

/** What books call the part that explains their words and people. */
const TITLE = /\bglos+ar|\bglosar|\bterminolog|\blexi[ck]on|\blexique|\bdictionary\b|\bwörterbuch|\bvocabular|\bdramatis person|\b(cast|list|index|table) of (characters|terms|names)|^(the )?(main |principal )?characters$|\bwho[’']?s who\b|\bars arcanum\b/iu;
const PEOPLE = /character|dramatis|who[’']?s who/i;
const MARKED = /doc-glossary|epub:type\s*=\s*["'][^"']*\bglossary\b/i;

/** Sections looked through at the back of a book whose contents name no glossary. */
const BACK_SECTIONS = 8;
/** Files one glossary may be split over. */
const GLOSSARY_FILES = 12;
/** Fewer than this and the page is something else under a fitting title. */
const MIN_ENTRIES = 4;
const MAX_ENTRIES = 5_000;
const TERM_WORDS = 7;
const DEFINITION_MAX = 2_000;

const BLOCKS = "p, li, div, h1, h2, h3, h4, h5, h6, dt, dd, td, th, blockquote, section, article, table, ul, ol, dl";
const EMPHASIS = new Set(["b", "strong", "i", "em", "dfn", "span", "a", "small"]);
const BOLD = new Set(["b", "strong", "dfn"]);

const readable = (value: string | null | undefined) =>
  (value ?? "").replace(/\u00AD/g, "").replace(/\s+/g, " ").trim();

function entry(term: string, definition: string): GlossaryEntry | null {
  const name = readable(term).replace(/^[\s•·*–—-]+|[\s:;,.–—-]+$/g, "");
  const meaning = readable(definition).replace(/^[\s:;,.–—-]+/, "");
  if ((name.match(/\p{L}/gu)?.length ?? 0) < 2 || name.split(" ").length > TERM_WORDS || TITLE.test(name)) return null;
  return meaning ? { term: name, definition: meaning.slice(0, DEFINITION_MAX) } : null;
}

/** "TERM: what it is", or a term set in bold or italics at the start of its paragraph. */
function fromParagraph(block: Element): GlossaryEntry | null {
  const text = readable(block.textContent);
  const lead = Array.from(block.childNodes).find((node) => readable(node.textContent));
  if (lead?.nodeType === 1 && EMPHASIS.has((lead as Element).localName)) {
    const term = readable(lead.textContent);
    const rest = text.slice(term.length);
    // Bold alone sets a term apart; italics open ordinary sentences too.
    const separated = /[:.–—-]$/.test(term) || /^\s*[:.–—(-]/.test(rest);
    const found = rest && (separated || BOLD.has((lead as Element).localName)) ? entry(term, rest) : null;
    if (found) return found;
  }
  const split = /^(.{2,80}?)(?:\s*[:：]\s*|\s*[–—]\s*|\s+-\s+)(\S.*)$/u.exec(text);
  return split ? entry(split[1], split[2]) : null;
}

function isInside(doc: Document, span: Span): (node: Node) => boolean {
  const from = span.from ? doc.getElementById(span.from) : null;
  const until = span.until ? doc.getElementById(span.until) : null;
  return (node) => (!from || node === from || !!(from.compareDocumentPosition(node) & 4))
    && (!until || !!(until.compareDocumentPosition(node) & 2));
}

export function isInGlossary(node: Node, spans: readonly Span[]): boolean {
  const doc = node.ownerDocument;
  return !!doc && spans.some((span) => isInside(doc, span)(node));
}

/** The terms on a page, and how many of its paragraphs are neither a term nor its meaning. */
type Parsed = { entries: GlossaryEntry[]; loose: number };

/** Prose has a few sentences that read like "term: meaning"; a glossary has little else. */
const isList = ({ entries, loose }: Parsed) => entries.length >= MIN_ENTRIES && entries.length >= loose;

function parseGlossary(doc: Document, span: Span = WHOLE_FILE): Parsed {
  const inside = isInside(doc, span);
  const all = (selector: string) => Array.from(doc.querySelectorAll(selector)).filter(inside);
  const found: (GlossaryEntry | null)[] = [];

  for (const term of all("dt")) {
    let next = term.nextElementSibling;
    // Two terms may share one definition.
    while (next?.localName === "dt") next = next.nextElementSibling;
    const meanings: string[] = [];
    for (; next?.localName === "dd"; next = next.nextElementSibling) meanings.push(readable(next.textContent));
    found.push(entry(term.textContent ?? "", meanings.join(" ")));
  }
  // A table may also only lay out a page whose paragraphs hold the terms.
  const termRows = new Set<Element>();
  for (const row of all("tr")) {
    const cells = Array.from(row.children);
    const pair = cells.length === 2 ? entry(cells[0].textContent ?? "", cells[1].textContent ?? "") : null;
    if (!pair) continue;
    found.push(pair);
    termRows.add(row);
  }
  const paragraphs = all("p, li, div, h3, h4, h5, h6")
    .filter((block) => !block.closest("dl, nav") && !termRows.has(block.closest("tr") ?? block) && !block.querySelector(BLOCKS) && readable(block.textContent));
  const used = new Set<Element>();
  paragraphs.forEach((block, at) => {
    const heading = /^h\d$/.test(block.localName);
    const own = heading ? null : fromParagraph(block);
    if (own) {
      found.push(own);
      used.add(block);
      return;
    }
    // The term on a line of its own, above what it means.
    const next = paragraphs[at + 1];
    const text = readable(block.textContent);
    const setApart = heading || (block.children.length === 1 && readable(block.children[0].textContent) === text
      && EMPHASIS.has(block.children[0].localName));
    if (setApart && next && !/^h\d$/.test(next.localName) && !fromParagraph(next)) {
      const pair = entry(text, next.textContent ?? "");
      if (!pair) return;
      found.push(pair);
      used.add(block).add(next);
    }
  });
  return {
    entries: found.filter((item): item is GlossaryEntry => item !== null).slice(0, MAX_ENTRIES),
    loose: paragraphs.filter((block) => !/^h\d$/.test(block.localName) && !used.has(block)).length
  };
}

async function namedGlossary(book: EpubBook, toc: FlattenedTocItem[], at: number): Promise<Parsed & { spans: Map<number, Span> }> {
  const item = toc[at];
  const first = book.spine.get(item.href);
  const found = { entries: [] as GlossaryEntry[], loose: 0, spans: new Map<number, Span>() };
  if (!first) return found;
  // Letters of the alphabet listed under the glossary are still the glossary.
  const next = toc.slice(at + 1).find((later) => later.depth <= item.depth);
  const last = next ? book.spine.get(next.href) : null;
  for (let index = first.index; index < first.index + GLOSSARY_FILES; index += 1) {
    const section = book.spine.get(index);
    if (!section || (last && index > last.index)) break;
    const until = section === last && next ? anchorId(next.href) : null;
    if (section === last && index !== first.index && !until) break;
    const doc = await book.load(section.url);
    if (until && index !== first.index && !doc.getElementById(until)) break;
    const span = { from: index === first.index ? anchorId(item.href) : null, until };
    const parsed = parseGlossary(doc, span);
    found.spans.set(index, span);
    found.entries.push(...parsed.entries);
    found.loose += parsed.loose;
  }
  return found;
}

/** The book's own word for its language; a book that names none is judged by its definitions. */
async function isEnglish(book: EpubBook, entries: GlossaryEntry[]): Promise<boolean> {
  const metadata = await book.load(book.packaging.opfPath);
  const language = readable(metadata.getElementsByTagNameNS("http://purl.org/dc/elements/1.1/", "language")[0]?.textContent);
  if (language && !/^und\b/i.test(language)) return /^en/i.test(language);
  // No other language has the word, and few English definitions go far without it.
  return entries.filter(({ definition }) => /\bthe\b/i.test(definition)).length * 5 >= entries.length;
}

function isGlossary(doc: Document, html: string): boolean {
  if (MARKED.test(html)) return true;
  return TITLE.test(pageTitle(doc));
}

function pageTitle(doc: Document): string {
  return readable(doc.querySelector("h1, h2, h3")?.textContent ?? doc.title);
}

function titled(entries: GlossaryEntry[], title: string): GlossaryEntry[] {
  return PEOPLE.test(title) ? entries.map((item) => ({ ...item, person: true })) : entries;
}

/**
 * The glossary printed in a book, usually at the back: found by its name in
 * the contents, or else by looking through the last pages. Empty when there
 * is none, or when its layout cannot be told from ordinary prose. Rejects when
 * a page cannot be fetched.
 */
export async function readGlossary(book: EpubBook): Promise<Glossary> {
  const navigation = await book.loaded.navigation.catch(() => ({ toc: [] }));
  const toc = flattenToc(navigation.toc, book);
  const entries: GlossaryEntry[] = [];
  const spans = new Map<number, Span[]>();
  const print = (index: number, span: Span) => spans.set(index, [...(spans.get(index) ?? []), span]);
  for (const [at, item] of toc.entries()) {
    if (!item.href || !TITLE.test(readable(item.label))) continue;
    const found = await namedGlossary(book, toc, at);
    if (!isList(found)) continue;
    entries.push(...titled(found.entries, item.label));
    found.spans.forEach((span, index) => print(index, span));
  }
  if (entries.length === 0) {
    const sections: EpubSection[] = [];
    book.spine.each((section) => sections.push(section));
    // A short book's last pages are its story.
    for (const section of sections.slice(Math.max(1, sections.length - BACK_SECTIONS))) {
      if (section.mediaType.startsWith("image/")) continue;
      const html = await book.readSectionHtml(section);
      const doc = book.parseSectionHtml(section, html);
      if (!isGlossary(doc, html)) continue;
      const found = parseGlossary(doc);
      if (!isList(found)) continue;
      entries.push(...titled(found.entries, pageTitle(doc)));
      print(section.index, WHOLE_FILE);
    }
  }
  return { entries, spans, english: entries.length > 0 && await isEnglish(book, entries) };
}

/**
 * The words of the story in a file, up to the end of `until` when only that
 * much of it has been read. A list of characters in front would name everyone,
 * so the glossary's own part is left out, as are links to the chapters.
 */
export function storyWords(doc: Document, spans: readonly Span[], until?: Range): Set<string> {
  const insides = spans.map((span) => isInside(doc, span));
  // Links fill a contents page; in a chapter they are a rare footnote.
  const contents = doc.querySelectorAll("a[href]").length > 10 && doc.querySelectorAll("p").length < 200;
  const skipped = contents ? "nav, a[href]" : "nav";
  let text = "";
  let last: Element | null = null;
  for (const node of doc.body ? textNodesIn(doc.body) : []) {
    if (until && until.comparePoint(node, 0) > 0) break;
    if (node.parentElement?.closest(skipped) || insides.some((inside) => inside(node))) continue;
    const block = blockOf(node);
    if (block !== last) text += " ";
    last = block;
    text += node === until?.endContainer ? node.data.slice(0, until.endOffset) : node.data;
  }
  return wordSet(text);
}

async function fileWords(book: EpubBook, section: EpubSection, spans: readonly Span[] | undefined): Promise<Set<string>> {
  const html = await book.readSectionHtml(section);
  const doc = book.parseSectionHtml(section, html);
  // A list of characters the contents do not mention is no more the story than one they do.
  if (!spans && (isGlossary(doc, html) || isList(parseGlossary(doc)))) return new Set();
  return storyWords(doc, spans ?? []);
}

/** The words of the story in the files before one, or null when it stopped being wanted. */
export async function readWords(
  book: EpubBook, before: number, glossary: Glossary, files: Map<number, Promise<Set<string>>>, active: () => boolean
): Promise<Set<string> | null> {
  const read = new Set<string>();
  for (let index = 0; index < before; index += 1) {
    const section = book.spine.get(index);
    if (!section || section.mediaType.startsWith("image/")) continue;
    let file = files.get(index);
    if (!file) {
      file = fileWords(book, section, glossary.spans.get(index));
      files.set(index, file);
      file.catch(() => files.delete(index));
    }
    (await file).forEach((word) => read.add(word));
    if (!active()) return null;
  }
  return read;
}
