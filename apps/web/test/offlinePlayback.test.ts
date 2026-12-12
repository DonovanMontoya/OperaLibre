import assert from "node:assert/strict";
import test from "node:test";
import { library } from "./performance/fixtures.ts";
import {
  buildNativeQueue,
  canPublishNativeQueue,
  nativeQueueEntryUrl,
  nativeQueueIdentity,
  nativeQueueIdentityAfterRestore,
  nativeQueueIsReady,
  nativeQueueRefreshShouldResume,
  playbackRestoreBookAfterAction,
  resolveLocalFirstSources
} from "../src/offlinePlayback.ts";

test("every downloaded queue track resolves locally before playback", async () => {
  const tracks = ["chapter-1", "chapter-2", "chapter-3"];
  const sources = await resolveLocalFirstSources(
    tracks,
    async (track) => `file:///offline/${track}.m4a`,
    (track) => `https://server.invalid/${track}`
  );

  assert.deepEqual(sources, [
    { url: "file:///offline/chapter-1.m4a", local: true },
    { url: "file:///offline/chapter-2.m4a", local: true },
    { url: "file:///offline/chapter-3.m4a", local: true }
  ]);
});

test("one missing or failed local track falls back without changing the others", async () => {
  const tracks = ["local", "missing", "failed"];
  const sources = await resolveLocalFirstSources(
    tracks,
    async (track) => {
      if (track === "missing") return null;
      if (track === "failed") throw new Error("filesystem unavailable");
      return `file:///offline/${track}.m4a`;
    },
    (track) => `https://server.example/${track}`
  );

  assert.deepEqual(sources, [
    { url: "file:///offline/local.m4a", local: true },
    { url: "https://server.example/missing", local: false },
    { url: "https://server.example/failed", local: false }
  ]);
});

test("native attachment waits for the complete queue for its exact storage state", () => {
  const remote = nativeQueueIdentity("book", "chapter-1", false, true);
  const downloaded = nativeQueueIdentity("book", "chapter-1", true, true);

  assert.equal(nativeQueueIsReady(true, remote, null), false);
  assert.equal(nativeQueueIsReady(true, remote, remote), true);
  assert.equal(nativeQueueIsReady(true, downloaded, remote), false);
  assert.equal(nativeQueueIsReady(false, remote, null), true);
});

test("offline native cold start cannot queue the first track before progress restoration", () => {
  assert.equal(
    nativeQueueIdentityAfterRestore(true, "book", "opening-credits", null, true, false),
    null
  );
  assert.equal(
    nativeQueueIdentityAfterRestore(true, "book", "chapter-63", "book", true, false),
    nativeQueueIdentity("book", "chapter-63", true, false)
  );
  assert.equal(
    nativeQueueIdentityAfterRestore(false, "book", "opening-credits", null, true, false),
    nativeQueueIdentity("book", "opening-credits", true, false)
  );
});

test("a deliberate playback action releases a superseded restoration gate", () => {
  assert.equal(playbackRestoreBookAfterAction(null, "book", true), "book");
  assert.equal(playbackRestoreBookAfterAction(null, "book", false), null);
  assert.equal(playbackRestoreBookAfterAction("first", null, true), "first");
});

test("receiving the media credential invalidates tokenless remote queue URLs", () => {
  const withoutCredential = nativeQueueIdentity("book", "chapter-1", false, false);
  const withCredential = nativeQueueIdentity("book", "chapter-1", false, true);

  assert.notEqual(withCredential, withoutCredential);
  assert.equal(nativeQueueIsReady(true, withCredential, withoutCredential), false);
});

test("replacing an active native queue preserves its play intent", () => {
  const remote = nativeQueueIdentity("book", "chapter-1", false, true);
  const downloaded = nativeQueueIdentity("book", "chapter-1", true, true);

  assert.equal(nativeQueueRefreshShouldResume(true, true, downloaded, remote), true);
  assert.equal(nativeQueueRefreshShouldResume(true, false, downloaded, remote), false);
  assert.equal(nativeQueueRefreshShouldResume(false, true, downloaded, remote), false);
  assert.equal(nativeQueueRefreshShouldResume(true, true, downloaded, downloaded), false);
  assert.equal(nativeQueueRefreshShouldResume(true, true, downloaded, null), false);
  assert.equal(nativeQueueRefreshShouldResume(true, true, null, remote), false);
});

test("the rebuilt queue owns the current source instead of a stale remote fallback", () => {
  assert.equal(
    nativeQueueEntryUrl([{ url: "file:///downloaded/chapter-1.m4a" }], "https://server/chapter-1"),
    "file:///downloaded/chapter-1.m4a"
  );
  assert.equal(nativeQueueEntryUrl([], "https://server/chapter-1"), "https://server/chapter-1");
});

test("only a wholly local queue publishes before the media credential arrives", async () => {
  const tracks = ["local", "remote"];
  const mixed = await resolveLocalFirstSources(
    tracks,
    async (track) => track === "local" ? "file:///local.m4a" : null,
    (track) => `https://server.example/${track}`
  );
  const local = await resolveLocalFirstSources(
    tracks,
    async (track) => `file:///${track}.m4a`,
    (track) => `https://server.example/${track}`
  );

  assert.equal(canPublishNativeQueue(mixed, false), false);
  assert.equal(canPublishNativeQueue(mixed, true), true);
  assert.equal(canPublishNativeQueue(local, false), true);
});

test("a resumed native queue preserves book offsets and track-relative chapters", () => {
  const book = library(1)[0];
  const track = book.tracks[1];
  const last = { ...track, id: "last", title: "Last track" };
  track.durationSeconds = null;
  book.tracks.push(last);
  const chapter = (trackId: string, title: string, startSeconds: number) => ({
    trackId, title, startSeconds, id: title, trackIndex: 1, chapterNumber: 1,
    source: "embedded", endSeconds: startSeconds + 8, durationSeconds: 8
  });
  const result = buildNativeQueue(book, 1, [
    chapter(book.tracks[0].id, "Earlier", 0), chapter(track.id, "Start", 120),
    chapter(last.id, "End", 126), chapter(track.id, "Next", 128)
  ], [{ url: "file:///local", local: true }, { url: "https://server.invalid/last", local: false }]);
  assert.deepEqual(result.map(({ trackId, bookOffsetSeconds, url, chapters }) => ({
    trackId, bookOffsetSeconds, url, chapters
  })), [
    { trackId: track.id, bookOffsetSeconds: 120, url: "file:///local",
      chapters: [{ title: "Start", startSeconds: 0, durationSeconds: 8 }, { title: "Next", startSeconds: 8, durationSeconds: 8 }] },
    { trackId: last.id, bookOffsetSeconds: 120, url: "https://server.invalid/last",
      chapters: [{ title: "End", startSeconds: 6, durationSeconds: 8 }] }
  ]);
});
