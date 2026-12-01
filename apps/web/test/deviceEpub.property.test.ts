import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { mergeDeviceReadingFiles } from "../src/deviceEpub.ts";
import type { Book, CompanionFile, ReadingFile } from "../src/types.ts";

const kind = fc.constantFrom("book", "supplement", "image") as fc.Arbitrary<CompanionFile["kind"]>;
const extension = fc.constantFrom("epub", "pdf", "txt", "jpg");
const file = (id: string, ext: string): ReadingFile =>
  ({ id, fileName: `${id}.${ext}`, extension: ext, contentType: "application/octet-stream", url: `/media/${id}.${ext}` });

// A server book: any companions, one of which may be its reading file.
const serverBook: fc.Arbitrary<Pick<Book, "readingFile" | "companions" | "syncFile">> = fc
  .tuple(fc.array(fc.tuple(kind, extension), { maxLength: 5 }), fc.option(fc.nat(4), { nil: null }), fc.boolean(), fc.boolean())
  .map(([entries, reading, listed, synced]) => {
    const companions = entries.map(([entryKind, ext], index) => ({ ...file(`server-${index}`, ext), kind: entryKind, sizeBytes: 10 }));
    const readingFile = reading === null || !companions.length ? null : file(`server-${reading % companions.length}`, companions[reading % companions.length].extension);
    return {
      readingFile,
      // Older servers send the reading file without a companion list.
      ...(listed ? { companions } : {}),
      syncFile: synced ? { fileName: "map.json", source: "generated", url: "/media/map.json" } : null
    };
  });

const deviceBook = fc.constantFrom("epub", "pdf").chain((ext) => fc.boolean().map((local) => {
  const readingFile = file("device-reading", ext);
  return { readingFile, companions: [{ ...readingFile, kind: "book" as const, sizeBytes: 42, ...(local ? { localFilePath: "device-library/book/reading" } : {}) }] };
}));

// c66e7db0
test("an EPUB paired on the device stays the reading file unless the server has an EPUB, and no server file is lost", () => {
  check(fc.property(serverBook, deviceBook, (server, device) => {
    const merged = mergeDeviceReadingFiles(server, device);
    const paired = device.readingFile.extension === "epub" && !!device.companions[0].localFilePath;
    if (!paired || server.readingFile?.extension === "epub") {
      assert.deepEqual(merged, { readingFile: server.readingFile, companions: server.companions, syncFile: server.syncFile });
      return;
    }
    assert.equal(merged.readingFile?.id, device.readingFile.id);
    // The server's own text stays available, but no longer as the book's text.
    const displaced = merged.companions?.find((entry) => entry.id === server.readingFile?.id);
    if (displaced) assert.equal(displaced.kind, "supplement");
    const serverIds = (server.companions ?? (server.readingFile ? [server.readingFile] : [])).map((entry) => entry.id);
    assert.deepEqual(merged.companions?.map((entry) => entry.id), [device.readingFile.id, ...serverIds]);
    // The server's timings describe its own text, not the device's EPUB.
    assert.equal(merged.syncFile, null);
  }));
});
