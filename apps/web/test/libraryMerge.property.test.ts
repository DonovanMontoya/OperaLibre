import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { libraryAfterUpload, mergeLibraryBooks } from "../src/libraryMerge.ts";
import { deviceBookMatchesServer, progressTimestamp } from "../src/reliability.ts";
import { testBook, testTrack } from "./bookFixture.ts";
import type { Book, BookProgress } from "../src/types.ts";

// Evenly spread over the range at millisecond resolution. fc.double spreads
// over bit patterns instead, so nearly every value it draws is next to zero.
const real = (min: number, max: number) =>
  fc.integer({ min: Math.ceil(min * 1000), max: Math.floor(max * 1000) }).map((value) => value / 1000);

const instant = fc.integer({ min: 1_600_000_000, max: 1_900_000_000 }).map((seconds) => seconds * 1000);
const stamp = fc.tuple(instant, fc.boolean())
  .map(([ms, epoch]) => (epoch ? String(ms / 1000) : new Date(ms).toISOString()));
const summary = fc.record({
  status: fc.constant("inProgress" as const),
  bookPositionSeconds: real(1, 30_000),
  updatedAt: stamp,
  // undefined: a server summary. null: a device copy that never reached the server.
  serverUpdatedAt: fc.option(fc.option(stamp, { nil: null }), { nil: undefined })
}).map((value) => ({
  ...value, durationSeconds: null, remainingSeconds: null, percentComplete: null
}));

// A few shared editions, so that some device copies match one server book,
// some match several, and some match none.
const edition = fc.record({
  title: fc.constantFrom("Dune", " DUNE!", "Emma", "Ulysses"),
  asin: fc.constantFrom(null, "", " A ", "a", "B"),
  trackCount: fc.integer({ min: 1, max: 2 }),
  progress: fc.option(summary, { nil: null })
});

function book(id: string, source: "server" | "device", value: { title: string; asin: string | null; trackCount: number; progress: BookProgress | null }): Book {
  return testBook({
    id, title: value.title, trackCount: value.trackCount, durationSeconds: value.trackCount * 600,
    asin: value.asin, source, progress: value.progress,
    tracks: Array.from({ length: value.trackCount }, (_, index) => testTrack({
      id: `${id}-t${index}`, index, fileName: `part${index}.mp3`, durationSeconds: 600,
      ...(source === "device" ? { localFilePath: `/device/${id}/${index}` } : {})
    }))
  });
}

const library = fc.record({
  server: fc.array(edition, { maxLength: 5 }),
  device: fc.array(edition, { maxLength: 5 })
}).map(({ server, device }) => ({
  server: server.map((value, index) => book(`s${index}`, "server", value)),
  device: device.map((value, index) => book(`d${index}`, "device", value))
}));

function assertEveryBookKept(merged: Book[], server: Book[], device: Book[]) {
  assert.deepEqual(merged.slice(0, server.length).map((entry) => entry.id), server.map((entry) => entry.id));
  for (const deviceBook of device) {
    const standalone = merged.filter((entry) => entry.id === deviceBook.id).length;
    const attached = merged.filter((entry) => entry.deviceBookId === deviceBook.id);
    assert.equal(standalone + attached.length, 1, `${deviceBook.id} appears exactly once`);
    const equivalents = server.filter((entry) => deviceBookMatchesServer(deviceBook, entry));
    if (equivalents.length === 1) {
      const copies = device.filter((copy) => deviceBookMatchesServer(copy, equivalents[0]));
      assert.equal(attached.length, copies.length === 1 ? 1 : 0);
    }
    // An edition that could belong to several server books is never guessed at.
    if (equivalents.length !== 1) assert.equal(standalone, 1);
    for (const host of attached) assert.equal(host.id, equivalents[0].id);
  }
  assert.equal(merged.length, server.length + merged.filter((entry) => entry.source === "device").length);
}

// 119913b3: refreshing after an upload must not drop books that live only on the device.
test("no server or device book is lost or duplicated by a merge or an upload refresh", () => {
  check(fc.property(library, library, ({ server, device }, earlier) => {
    assertEveryBookKept(mergeLibraryBooks(server, device), server, device);
    assertEveryBookKept(libraryAfterUpload(mergeLibraryBooks(earlier.server, device), server, device), server, device);
  }));
});

// 119913b3: an upload adds files; it never rolls back playback that advanced during the request.
test("an upload refresh never shows older progress than the shelf already had", () => {
  check(fc.property(library, library, ({ server, device }, earlier) => {
    const current = mergeLibraryBooks(earlier.server, device);
    const refreshed = libraryAfterUpload(current, server, device);
    for (const before of current) {
      const after = refreshed.find((entry) => entry.id === before.id);
      if (!after || !before.progress) continue;
      assert.ok(after.progress);
      assert.ok(progressTimestamp(after.progress.updatedAt) >= progressTimestamp(before.progress.updatedAt));
    }
  }));
});

// 4cbcd341: showing the device position must not forget the server revision or invent one from a device clock.
test("a merged book's server revision is a real server revision, never older than the listing's", () => {
  check(fc.property(library, ({ server, device }) => {
    for (const merged of mergeLibraryBooks(server, device)) {
      if (!merged.deviceBookId) continue;
      const serverBook = server.find((entry) => entry.id === merged.id)!;
      const deviceBook = device.find((entry) => entry.id === merged.deviceBookId)!;
      const newest = Math.max(
        progressTimestamp(serverBook.progress?.updatedAt ?? "0"),
        progressTimestamp(deviceBook.progress?.updatedAt ?? "0")
      );
      assert.equal(progressTimestamp(merged.progress?.updatedAt ?? "0"), newest);
      if (merged.progress === serverBook.progress) continue;
      const listed = serverBook.progress
        ? serverBook.progress.serverUpdatedAt === undefined
          ? serverBook.progress.updatedAt : serverBook.progress.serverUpdatedAt
        : null;
      const known = [listed, deviceBook.progress!.serverUpdatedAt ?? null].filter((value) => value !== null);
      const revision = merged.progress!.serverUpdatedAt;
      if (known.length === 0) {
        assert.equal(revision, null);
      } else {
        assert.ok(known.includes(revision!));
        assert.equal(progressTimestamp(revision!), Math.max(...known.map((value) => progressTimestamp(value!))));
      }
    }
  }));
});
