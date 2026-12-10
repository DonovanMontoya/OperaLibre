import assert from "node:assert/strict";
import { test } from "node:test";
import { coverFileError, coverMediaKind, coverRevision, displayCoverPath, MAX_COVER_BYTES, mergeBookEdit, orderCoverSources, thumbCoverPath } from "../src/bookCover.ts";
import { library } from "./performance/fixtures.ts";

test("display and thumbnail artwork preserve revisions and leave other image providers alone", () => {
  assert.equal(displayCoverPath("/api/books/one/cover?v=abc"), "/api/books/one/cover?v=abc&size=display");
  assert.equal(displayCoverPath("/api/books/one/cover?v=abc&size=display"), "/api/books/one/cover?v=abc&size=display");
  assert.equal(thumbCoverPath("/api/books/one/cover?v=abc"), "/api/books/one/cover?v=abc&size=thumb&size=display");
  assert.equal(thumbCoverPath("/api/books/one/cover?v=abc&size=display"), "/api/books/one/cover?v=abc&size=thumb&size=display");
  assert.equal(thumbCoverPath("/api/libation/covers/pic123"), "/api/libation/covers/pic123?size=thumb&size=display");
  assert.equal(thumbCoverPath("/api/libation/covers/pic123?size=thumb"), "/api/libation/covers/pic123?size=thumb&size=display");
  // A thumbnail asked of the display path again (or the reverse) stays one size.
  assert.equal(thumbCoverPath(thumbCoverPath("/api/books/one/cover?v=abc")), "/api/books/one/cover?v=abc&size=thumb&size=display");
  assert.equal(displayCoverPath(thumbCoverPath("/api/books/one/cover?v=abc")), "/api/books/one/cover?v=abc&size=display");
  for (const path of ["https://example.com/cover.jpg", "/Items/one/Images/Primary", "blob:cover", "/demo/alice/cover.svg"]) {
    assert.equal(displayCoverPath(path), path);
    assert.equal(thumbCoverPath(path), path);
  }
});

test("cover selection accepts supported images and rejects empty, large, or unsupported files", () => {
  for (const [name, type] of [["cover.jpg", "image/jpeg"], ["cover.png", "image/png"], ["cover.webp", "image/webp"], ["COVER.JPEG", ""]]) {
    assert.equal(coverFileError({ name, type, size: MAX_COVER_BYTES }), null);
  }
  for (const file of [
    { name: "cover.svg", type: "image/svg+xml", size: 20 },
    { name: "cover.gif", type: "image/gif", size: 20 },
    { name: "cover.exe", type: "", size: 20 },
    { name: "cover.png", type: "image/png", size: 0 },
    { name: "cover.png", type: "image/png", size: MAX_COVER_BYTES + 1 }
  ]) assert.ok(coverFileError(file), file.name);
});

test("cover revisions isolate changed artwork without invalidating older unversioned downloads", () => {
  assert.equal(coverMediaKind({ coverArtUrl: "/api/books/one/cover" }), "cover");
  assert.equal(coverMediaKind({ coverArtUrl: "/api/books/one/cover?v=abc_123&token=private" }), "cover:abc_123");
  assert.equal(coverMediaKind({ coverArtUrl: "/api/books/one/cover?v=next" }), "cover:next");
  for (const value of ["../other", "a/b", "x".repeat(129)]) {
    assert.equal(coverRevision({ coverArtUrl: `/cover?v=${encodeURIComponent(value)}` }), null);
  }
});

test("cover and metadata saves preserve newer playback, device copies, and unrelated edits", () => {
  const current = library(1)[0];
  current.progress = { status: "inProgress", bookPositionSeconds: 170, durationSeconds: 240,
    remainingSeconds: 70, percentComplete: 71, updatedAt: "2026-10-01T12:00:00Z" };
  current.deviceBookId = "device-copy";
  current.localCoverPath = "device-cover.jpg";
  current.tracks[0].localFilePath = "device-audio.m4a";
  current.volumeGain = 1.5;
  const response = { ...library(1)[0], title: "New title", coverArtUrl: "/cover?v=new",
    coverArtContentType: "image/png", hasCoverOverride: true };
  const metadata = mergeBookEdit(current, response, "metadata");
  assert.equal(metadata.title, "New title");
  assert.equal(metadata.coverArtUrl, current.coverArtUrl);
  const cover = mergeBookEdit(metadata, { ...response, title: "Stale title" }, "cover");
  assert.equal(cover.title, "New title");
  assert.equal(cover.coverArtUrl, "/cover?v=new");
  assert.equal(cover.hasCoverOverride, true);
  assert.equal(cover.progress, current.progress);
  assert.equal(cover.tracks, current.tracks);
  assert.equal(cover.deviceBookId, "device-copy");
  assert.equal(cover.localCoverPath, "device-cover.jpg");
  assert.equal(cover.volumeGain, 1.5);
  assert.equal(mergeBookEdit(cover, { ...response, hasCoverOverride: false, coverArtUrl: "/cover?v=original" }, "cover").hasCoverOverride, false);
});

test("a share card or puzzle skips the saved shelf thumbnail while the server can be asked", () => {
  const original = "https://server/api/books/one/cover?v=abc";
  const thumb = "capacitor://localhost/_capacitor_file_/covers/one-abc-thumb.jpg";
  const display = "capacitor://localhost/_capacitor_file_/covers/one-abc.png";
  assert.deepEqual(orderCoverSources(thumb, original, false, true), [original, thumb]);
  // Offline the thumbnail is all there is, and a full saved copy always comes first.
  assert.deepEqual(orderCoverSources(thumb, original, false, false), [thumb, original]);
  assert.deepEqual(orderCoverSources(display, original, false, true), [display, original]);
  assert.deepEqual(orderCoverSources(display, original, true, true), [original, display]);
  assert.deepEqual(orderCoverSources(thumb, null, false, true), [thumb]);
});
