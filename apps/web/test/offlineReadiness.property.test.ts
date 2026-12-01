import assert from "node:assert/strict";
import test from "node:test";
import { fc, SEED } from "./propertyCheck.ts";
import {
  inspectOfflineReadiness, offlineMissingFileLabels, offlineReadinessNeedsAttention
} from "../src/offlineReadiness.ts";
import type { Book, CompanionFile, SyncMap } from "../src/types.ts";

const COVER = "cover:v2";
const fragment = { startSeconds: 0, endSeconds: 2, href: "chapter.xhtml", text: "One sentence." };

type Given = {
  book: Book;
  audio: boolean;
  stored: Set<string>;
  map: SyncMap | null;
};

// A downloaded book and what is actually on the device for it.
const given: fc.Arbitrary<Given> = fc.record({
  files: fc.array(fc.record({
    kind: fc.constantFrom("book", "supplement", "image") as fc.Arbitrary<CompanionFile["kind"]>,
    extension: fc.constantFrom("epub", "EPUB", "pdf", "jpg"),
    unreadable: fc.boolean(),
    stored: fc.boolean()
  }), { maxLength: 4 }),
  reading: fc.option(fc.nat(3), { nil: null }),
  // Older servers name the reading file without listing companions.
  listed: fc.boolean(),
  hasSync: fc.boolean(),
  hasCover: fc.boolean(),
  coverStored: fc.boolean(),
  audio: fc.boolean(),
  map: fc.constantFrom("sentences", "empty", "coarse", "none")
}).map((input) => {
  const companions: CompanionFile[] = input.files.map((file, index) => ({
    id: `file-${index}`, fileName: `file-${index}.${file.extension}`, extension: file.extension,
    contentType: "application/octet-stream", url: `/media/file-${index}`, kind: file.kind, sizeBytes: 1,
    ...(file.unreadable ? { unreadable: true } : {})
  }));
  const reading = input.reading === null || !companions.length ? null : companions[input.reading % companions.length];
  const stored = new Set(input.files.flatMap((file, index) => file.stored ? [`companion:file-${index}`] : []));
  if (input.coverStored) stored.add(COVER);
  const map: SyncMap | null = input.map === "none" ? null
    : input.map === "sentences" ? { version: 2, precision: "sentence", fragments: [fragment] }
    : input.map === "empty" ? { version: 2, fragments: [] }
    : { version: 2, precision: "chapter", fragments: [fragment] } as SyncMap;
  const book = {
    id: "book", title: "Book",
    coverArtUrl: input.hasCover ? "/covers/book" : null,
    readingFile: reading ? { id: reading.id, fileName: reading.fileName, extension: reading.extension, contentType: reading.contentType, url: reading.url } : null,
    ...(input.listed || !reading ? { companions } : {}),
    syncFile: input.hasSync ? { fileName: "map.json", source: "generated", url: "/media/map.json" } : null
  } as unknown as Book;
  return { book, audio: input.audio, stored, map };
});

const inspect = ({ book, audio, stored, map }: Given) =>
  inspectOfflineReadiness(book, audio, async (kind) => stored.has(kind), async () => map, COVER);

const check = (run: (input: Given) => Promise<void>) =>
  fc.assert(fc.asyncProperty(given, run), { seed: SEED, numRuns: 400 });

// 924de45e
test("the files reported missing are exactly the book's files the device does not hold", async () => {
  await check(async (input) => {
    const readiness = await inspect(input);
    const listed = input.book.companions ?? [];
    const files = input.book.readingFile && !listed.some((file) => file.id === input.book.readingFile!.id)
      ? [...listed.map((file) => file.id), input.book.readingFile.id] : listed.map((file) => file.id);
    const expected = files.map((id) => `companion:${id}`).filter((kind) => !input.stored.has(kind));
    assert.deepEqual(readiness.missingFiles.filter((kind) => kind.startsWith("companion:")), expected);
    assert.equal(readiness.missingFiles.includes(COVER), !!input.book.coverArtUrl && !input.stored.has(COVER));
    assert.equal(readiness.audio, input.audio);
    assert.equal(new Set(readiness.missingFiles).size, readiness.missingFiles.length);
    const labels = offlineMissingFileLabels(input.book, readiness);
    assert.equal(labels.length, readiness.missingFiles.length);
    assert.ok(labels.every((label) => label.length > 0 && label !== "companion file"));
  });
});

// 924de45e, a9c779b7
test("sentence sync is ready only when a readable EPUB and its sentence timings are both on the device", async () => {
  await check(async (input) => {
    const readiness = await inspect(input);
    const sentences = !!input.map && (input.map.precision ?? "sentence") === "sentence" && input.map.fragments.length > 0;
    const ready = readiness.ebook === "available" && !!input.book.syncFile && sentences;
    assert.equal(readiness.sentenceSync === "available", ready);
    if (readiness.sentenceSync === "needs-ebook") assert.equal(readiness.ebook, "missing");
  });
});

// a9c779b7, b6089c41
test("follow-along timing is asked for again only when the book can use it and the device has none", async () => {
  await check(async (input) => {
    const readiness = await inspect(input);
    const usableEbook = readiness.ebook === "available" || readiness.ebook === "missing";
    const coarse = !!input.map && (input.map.precision ?? "sentence") !== "sentence";
    const held = !!input.map && input.map.fragments.length > 0;
    assert.equal(readiness.missingFiles.includes("sync"), !!input.book.syncFile && usableEbook && !coarse && !held);
    // A map this reader cannot follow is not something a retry would fix.
    if (input.book.syncFile && usableEbook && coarse) assert.equal(readiness.sentenceSync, "unsupported");
  });
});

// a6a5d97b
test("a download asks for attention exactly when something it could hold offline is absent", async () => {
  await check(async (input) => {
    const readiness = await inspect(input);
    const short = !input.audio || readiness.missingFiles.length > 0;
    assert.equal(offlineReadinessNeedsAttention(readiness), short);
  });
});
