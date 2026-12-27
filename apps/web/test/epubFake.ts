import type { EpubBook } from "../src/epub/index.ts";

// The parts of an EPUB that findIllustrationGaps reads. A section's document
// is a small stand-in for the DOM body it walks, so it is only an object here.
export type FakeSection = {
  href: string;
  index: number;
  document?: { body: object };
  cfiFromElement?(element: unknown): string;
};

export type FakeTocEntry = { href: string; label: string; subitems?: FakeTocEntry[] };

export type FakeBook = {
  spine: { get(key: string | number): FakeSection | null | undefined };
  load(url: string): Promise<unknown>;
  readSectionHtml?(section: FakeSection): Promise<string>;
  parseSectionHtml?(section: FakeSection, html: string): { body: object };
  loaded?: { navigation: Promise<{ toc: FakeTocEntry[] }> };
};

/**
 * EpubBook is a class with a parsed archive behind it, which a node test has
 * no way to build. The fixture is checked against FakeBook, and this is the
 * one place it stands in for the class.
 */
export function epubBook(book: FakeBook): EpubBook {
  return book as unknown as EpubBook;
}
