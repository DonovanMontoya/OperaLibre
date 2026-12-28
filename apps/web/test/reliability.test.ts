import assert from "node:assert/strict";
import test from "node:test";
import {
  adoptableServerProgress,
  deviceBookMatchesServer,
  endedShortOfTrack,
  freshestProgress,
  identifyProgressRecording,
  isSuspectProgressReset,
  progressAfterSave,
  pendingProgress,
  progressNeedsSync,
  rebasePendingProgress,
  resolveBookPosition,
  syncedProgress,
  progressFromBookSummary,
  progressTimestamp,
  readProgressCheckpoint,
  resolveActivePlaybackBookId,
  resolveBookId,
  resolveProgressLocation,
  saveWasOverruled,
  serverRevisionFromSummary,
  serverStorageKey,
  shouldFlagIntentionalRegression,
  shouldResumeSavedPosition,
  splitRoundedHours,
  summarizeBookProgress,
  tzOffsetMinutes,
  writeProgressCheckpoint
} from "../src/reliability.ts";
import type { Progress } from "../src/types.ts";
import { memoryStorage } from "./memoryStorage.ts";

function progress(overrides: Partial<Progress> = {}): Progress {
  return {
    bookId: "book-1",
    trackId: "track-1",
    positionSeconds: 12,
    bookPositionSeconds: 12,
    durationSeconds: 60,
    updatedAt: "2025-07-11T01:00:00.000Z",
    ...overrides
  };
}

/** Deterministic PRNG so a fuzz failure is always reproducible. */
function seededRandom(seed: number) {
  let state = seed;
  return () => {
    state = Math.imul(state ^ (state >>> 15), 1 | state);
    state ^= state + Math.imul(state ^ (state >>> 7), 61 | state);
    return ((state ^ (state >>> 14)) >>> 0) / 4_294_967_296;
  };
}

test("offline storage keys are isolated by server and type", () => {
  const first = serverStorageKey("operalibre", "http://books-a.local:4000");
  const second = serverStorageKey("operalibre", "http://books-b.local:4000");
  const jellyfin = serverStorageKey("jellyfin", "http://books-a.local:4000");
  assert.notEqual(first, second);
  assert.notEqual(first, jellyfin);
  assert.equal(first, "operalibre-915a8ea5", "existing offline downloads and checkpoints remain addressable");
  assert.equal(first, serverStorageKey("operalibre", "HTTP://BOOKS-A.LOCAL:4000"));
});

test("legacy epoch and ISO progress timestamps compare consistently", () => {
  assert.equal(progressTimestamp("1752195600"), 1_752_195_600_000);
  assert.equal(progressTimestamp("2025-07-11T01:00:00Z"), 1_752_195_600_000);
  assert.equal(progressTimestamp("invalid"), 0);
});

test("the shelf reopens on the newest listen, not the first book in the library", () => {
  // Shelf order is alphabetical; the newest listen is deliberately last.
  const shelf = [
    { id: "game-of-thrones", progress: { updatedAt: "1783894082" } },
    { id: "dune", progress: null },
    { id: "the-odyssey", progress: { updatedAt: "1783999999" } }
  ];
  assert.equal(resolveBookId(shelf, null), "the-odyssey");
  // Mixed epoch/ISO stores must still order correctly against each other.
  assert.equal(
    resolveBookId(
      [
        { id: "game-of-thrones", progress: { updatedAt: "1783894082" } },
        { id: "the-odyssey", progress: { updatedAt: "2026-07-20T12:00:00Z" } }
      ],
      null
    ),
    "the-odyssey"
  );
  // A resolvable stored id always wins over the recency fallback.
  assert.equal(resolveBookId(shelf, "dune"), "dune");
  // An id from a book that has since left the library falls back, not away.
  assert.equal(resolveBookId(shelf, "deleted-book"), "the-odyssey");
  assert.equal(resolveBookId([], "deleted-book"), null);
  // With nothing listened to yet, the shelf's first book is the right answer.
  assert.equal(resolveBookId([{ id: "dune", progress: null }], null), "dune");
});

test("only an unfinished playable book restores an active playback session", () => {
  const shelf = [
    { id: "finished", tracks: [{}], progress: { status: "finished" } },
    { id: "paused", tracks: [{}], progress: { status: "inProgress" } },
    { id: "empty", tracks: [], progress: { status: "inProgress" } }
  ];

  assert.equal(resolveActivePlaybackBookId(shelf, "paused"), "paused");
  assert.equal(resolveActivePlaybackBookId(shelf, "finished"), null);
  assert.equal(resolveActivePlaybackBookId(shelf, "empty"), null);
  assert.equal(resolveActivePlaybackBookId(shelf, "missing"), null);
  assert.equal(resolveActivePlaybackBookId(shelf, null), null);
});

test("a listing that calls the playing book finished does not end a running session", () => {
  const shelf = [
    { id: "finished", tracks: [{}], progress: { status: "finished" } },
    { id: "empty", tracks: [], progress: { status: "inProgress" } }
  ];

  // Audio is running: only the book's disappearance can end the session.
  assert.equal(resolveActivePlaybackBookId(shelf, "finished", true), "finished");
  assert.equal(resolveActivePlaybackBookId(shelf, "missing", true), null);
  assert.equal(resolveActivePlaybackBookId(shelf, "empty", true), null);
  // Paused: the finished status is honoured as before.
  assert.equal(resolveActivePlaybackBookId(shelf, "finished", false), null);
});

test("only a seek to the start or behind the server's position lifts the reset guard", () => {
  // A forward tap must not arm the guard for whatever clock is saved next.
  assert.equal(shouldFlagIntentionalRegression(1030, 1000), false);
  assert.equal(shouldFlagIntentionalRegression(1000, 1000), false);
  // A deliberate rewind behind the acknowledged server copy does.
  assert.equal(shouldFlagIntentionalRegression(400, 1000), true);
  // So does any jump to the very start, even with no server copy known.
  assert.equal(shouldFlagIntentionalRegression(0, null), true);
  assert.equal(shouldFlagIntentionalRegression(30, undefined), true);
  // A mid-book seek with no acknowledged position needs only intentionalSeek.
  assert.equal(shouldFlagIntentionalRegression(500, null), false);
  // No recorded seek target: nothing to lift.
  assert.equal(shouldFlagIntentionalRegression(undefined, 1000), false);
  assert.equal(shouldFlagIntentionalRegression(Number.NaN, 1000), false);
});

test("an ended event well short of the element's own duration is a truncated stream", () => {
  assert.equal(endedShortOfTrack(3540, 3600), false);
  assert.equal(endedShortOfTrack(3600, 3600), false);
  assert.equal(endedShortOfTrack(1200, 3600), true);
  // An element that never learned its length (or lost it) is taken at its
  // word — the catalogue's tag estimate is never consulted, so a VBR MP3
  // whose tags overstate the length by minutes still advances.
  assert.equal(endedShortOfTrack(3540, Number.NaN), false);
  assert.equal(endedShortOfTrack(3540, Number.POSITIVE_INFINITY), false);
  assert.equal(endedShortOfTrack(1200, null), false);
  assert.equal(endedShortOfTrack(1200, undefined), false);
  assert.equal(endedShortOfTrack(1200, 0), false);
  assert.equal(endedShortOfTrack(Number.NaN, 3600), false);
});

test("device books reconcile only with equivalent server books", () => {
  assert.equal(
    deviceBookMatchesServer(
      {
        title: "The Odyssey: An Audiobook",
        trackCount: 2,
        durationSeconds: 120,
        tracks: [
          { fileName: "01 - Invocation.mp3", durationSeconds: 60 },
          { fileName: "02 - Ithaca.mp3", durationSeconds: 60 }
        ]
      },
      {
        title: "the odyssey—an audiobook",
        trackCount: 2,
        durationSeconds: 120.4,
        tracks: [
          { fileName: "01 Invocation.MP3", durationSeconds: 60.2 },
          { fileName: "02 Ithaca.mp3", durationSeconds: 60.2 }
        ]
      }
    ),
    true
  );
  assert.equal(
    deviceBookMatchesServer(
      {
        title: "The Odyssey",
        trackCount: 1,
        durationSeconds: 3600,
        tracks: [{ fileName: "Odyssey.m4b", durationSeconds: 3600 }]
      },
      {
        title: "The Odyssey",
        trackCount: 1,
        durationSeconds: 4200,
        tracks: [{ fileName: "Odyssey.m4b", durationSeconds: 4200 }]
      }
    ),
    false
  );
});

test("same-title editions do not match when their track identity differs", () => {
  assert.equal(
    deviceBookMatchesServer(
      {
        title: "Collected Stories",
        trackCount: 1,
        durationSeconds: 3600,
        tracks: [{ fileName: "Edition A.m4b", durationSeconds: 3600 }]
      },
      {
        title: "Collected Stories",
        trackCount: 1,
        durationSeconds: 3600,
        tracks: [{ fileName: "Edition B.m4b", durationSeconds: 3600 }]
      }
    ),
    false
  );
});

test("the timezone offset sent to the server is east positive", () => {
  // JavaScript reports minutes to add to local time to reach UTC, which is the
  // opposite sign from every other convention. Sending it unflipped would file
  // listening a day off in the wrong direction.
  const losAngeles = { getTimezoneOffset: () => 420 } as Date;
  const berlin = { getTimezoneOffset: () => -120 } as Date;
  assert.equal(tzOffsetMinutes(losAngeles), -420);
  assert.equal(tzOffsetMinutes(berlin), 120);
  assert.equal(tzOffsetMinutes({ getTimezoneOffset: () => NaN } as Date), 0);
});

test("rounded hours carry sixty minutes into the hour", () => {
  assert.deepEqual(splitRoundedHours(1.999), { whole: "2", minutes: 0 });
  assert.deepEqual(splitRoundedHours(1.5), { whole: "1", minutes: 30 });
});

test("manual completion changes status without changing the resume position", () => {
  const book = {
    durationSeconds: 60,
    tracks: [
      { durationSeconds: 30 },
      { durationSeconds: 30 }
    ]
  };
  const markedFinished = summarizeBookProgress(
    book,
    progress({ bookPositionSeconds: 12, finishedOverride: true })
  );
  assert.equal(markedFinished?.status, "finished");
  assert.equal(markedFinished?.bookPositionSeconds, 12);

  const markedUnfinished = summarizeBookProgress(
    book,
    progress({ bookPositionSeconds: 60, finishedOverride: false })
  );
  assert.equal(markedUnfinished?.status, "inProgress");
  assert.equal(markedUnfinished?.bookPositionSeconds, 60);

  assert.equal(
    summarizeBookProgress(book, progress({ bookPositionSeconds: 60 }))?.status,
    "finished"
  );
});

test("playback checkpoints are durable and isolated by server, user, and book", () => {
  const storage = memoryStorage();
  const saved = progress();
  writeProgressCheckpoint(storage, "server-a", "reader-a", saved);

  assert.deepEqual(readProgressCheckpoint(storage, "server-a", "reader-a", "book-1"), saved);
  assert.equal(readProgressCheckpoint(storage, "server-b", "reader-a", "book-1"), null);
  assert.equal(readProgressCheckpoint(storage, "server-a", "reader-b", "book-1"), null);
  assert.equal(readProgressCheckpoint(storage, "server-a", "reader-a", "book-2"), null);
});

test("the freshest playback copy wins over stale server or device data", () => {
  const older = progress({ updatedAt: "2025-07-11T01:00:00.000Z", bookPositionSeconds: 12 });
  const newer = progress({ updatedAt: "2025-07-11T01:00:03.000Z", bookPositionSeconds: 15 });
  assert.equal(freshestProgress(older, null, newer)?.bookPositionSeconds, 15);
});

test("a native background checkpoint wins when the WebView was suspended", () => {
  const web = progress({ updatedAt: "2025-07-11T01:00:00.000Z", bookPositionSeconds: 12 });
  const native = progress({ updatedAt: "1752195605000", bookPositionSeconds: 95 });
  assert.equal(freshestProgress(web, native)?.bookPositionSeconds, 95);
});

test("an authoritative rejection replaces the attempted local checkpoint", () => {
  const attempted = progress({
    updatedAt: "2099-01-01T00:00:00.000Z",
    bookPositionSeconds: 120,
    positionSeconds: 120
  });
  const server = progress({
    updatedAt: "2026-08-04T12:00:00.000Z",
    bookPositionSeconds: 7200,
    positionSeconds: 7200
  });

  assert.equal(progressAfterSave(attempted, attempted, server), server);
});

test("a checkpoint made while a save is in flight still outranks its response", () => {
  const attempted = progress({ updatedAt: "2026-08-04T12:00:00.000Z", bookPositionSeconds: 120 });
  const newer = progress({ updatedAt: "2026-08-04T12:00:02.000Z", bookPositionSeconds: 124 });
  // The server responds later and therefore issues a later revision, but the
  // response still belongs to the older attempted position.
  const server = progress({ updatedAt: "2026-08-04T12:00:03.000Z", bookPositionSeconds: 120 });

  assert.equal(progressAfterSave(newer, attempted, server), newer);
});

test("fuzzed save responses never replace a genuinely newer in-flight checkpoint", () => {
  const random = seededRandom(0x6d2b79f5);

  for (let index = 0; index < 50_000; index += 1) {
    const base = Date.UTC(2026, 7, 4) + Math.floor(random() * 86_400_000);
    const attempted = progress({
      updatedAt: new Date(base).toISOString(),
      bookPositionSeconds: random() * 100_000
    });
    const newer = progress({
      updatedAt: new Date(base + 1 + Math.floor(random() * 60_000)).toISOString(),
      bookPositionSeconds: random() * 100_000
    });
    const response = progress({
      updatedAt: new Date(base).toISOString(),
      bookPositionSeconds: random() * 100_000
    });

    assert.equal(progressAfterSave(newer, attempted, response), newer);
    assert.equal(progressAfterSave(attempted, attempted, response), response);
  }
});

test("a known book duration skips the track scan when summarizing progress", () => {
  let reads = 0;
  const tracks = [{ get durationSeconds() { reads += 1; return 120; } }];
  const saved = progress({ bookPositionSeconds: 150 });
  const summary = summarizeBookProgress({ durationSeconds: 600, tracks }, saved);

  assert.equal(summary?.durationSeconds, 600);
  assert.equal(summary?.status, "inProgress");
  assert.equal(reads, 0);
  assert.equal(summarizeBookProgress({ durationSeconds: 0, tracks }, saved)?.durationSeconds, 120);
});

test("a book whose duration could not be measured keeps its stored position", () => {
  // Tag readers report a zero-length book when they cannot measure the media.
  // Treating that as a known duration clamps a real position to 0 and reports
  // the book as not started — and this summary is the resume point a
  // reinstalled client falls back to when /progress is unavailable.
  const book = {
    durationSeconds: 0,
    tracks: [{ durationSeconds: 0 }, { durationSeconds: 0 }]
  };
  const summary = summarizeBookProgress(book, progress({ bookPositionSeconds: 7200 }));

  assert.equal(summary?.bookPositionSeconds, 7200);
  assert.equal(summary?.durationSeconds, null);
  assert.equal(summary?.status, "inProgress");
});

test("fuzzed book summaries never zero out a real listening position", () => {
  const random = seededRandom(0x51ed2701);

  for (let index = 0; index < 50_000; index += 1) {
    const tracks = Array.from({ length: 1 + Math.floor(random() * 6) }, () => ({
      durationSeconds: random() < 0.3 ? (random() < 0.5 ? null : 0) : random() * 3600
    }));
    const total = tracks.reduce((sum, track) => sum + (track.durationSeconds ?? 0), 0);
    const book = { durationSeconds: random() < 0.5 ? total : null, tracks };
    const bookPositionSeconds = random() * (total || 3600) * 1.2;
    const summary = summarizeBookProgress(book, progress({ bookPositionSeconds }));

    assert.ok(summary);
    assert.ok(summary.bookPositionSeconds >= 0);
    // A position past the near-zero threshold is real listening; no
    // combination of unknown durations may report it as untouched.
    if (bookPositionSeconds > 60) {
      assert.notEqual(summary.status, "notStarted");
    }
  }
});

test("a timestamp tie does not undo a deliberate rewind", () => {
  const restarted = progress({ updatedAt: "1785801600", bookPositionSeconds: 26 });
  const stale = progress({ updatedAt: "1785801600", bookPositionSeconds: 6051 });

  assert.equal(freshestProgress(restarted, stale), restarted);
});

test("a partial track-duration sum cannot falsely finish a book", () => {
  const book = {
    durationSeconds: null,
    tracks: [{ durationSeconds: 3600 }, { durationSeconds: null }]
  };
  const summary = summarizeBookProgress(book, progress({ bookPositionSeconds: 4200 }));

  assert.equal(summary?.bookPositionSeconds, 4200);
  assert.equal(summary?.durationSeconds, null);
  assert.equal(summary?.status, "inProgress");
});

test("fuzzed track positions survive a save and restore round trip", () => {
  const random = seededRandom(0x12345678);

  for (let index = 0; index < 50_000; index += 1) {
    const tracks = Array.from({ length: 1 + Math.floor(random() * 12) }, (_, position) => ({
      id: `t${position}`,
      durationSeconds: random() < 0.2 ? null : Math.round(random() * 36_000) / 10
    }));
    const trackIndex = Math.floor(random() * tracks.length);
    const track = tracks[trackIndex];
    const positionSeconds = random() * (track.durationSeconds ?? 3600);
    const offset = tracks
      .slice(0, trackIndex)
      .reduce((sum, candidate) => sum + (candidate.durationSeconds ?? 0), 0);

    const restored = resolveProgressLocation(
      tracks,
      progress({
        trackId: track.id,
        positionSeconds,
        bookPositionSeconds: offset + positionSeconds,
        durationSeconds: track.durationSeconds
      })
    );

    assert.equal(restored?.trackId, track.id);
    assert.ok(Math.abs((restored?.positionSeconds ?? -1) - positionSeconds) < 0.01);
  }
});

test("fuzzed whole-book offsets survive a rescan that changes every track id", () => {
  const random = seededRandom(0x77c0ffee);

  for (let index = 0; index < 50_000; index += 1) {
    const tracks = Array.from({ length: 1 + Math.floor(random() * 12) }, (_, position) => ({
      id: `t${position}`,
      durationSeconds: Math.round(random() * 36_000) / 10
    }));
    const total = tracks.reduce((sum, track) => sum + (track.durationSeconds ?? 0), 0);
    const bookPositionSeconds = random() * total;

    const restored = resolveProgressLocation(
      tracks,
      progress({ trackId: "renamed-by-rescan", positionSeconds: 0, bookPositionSeconds })
    );
    assert.ok(restored);

    const restoredIndex = tracks.findIndex((track) => track.id === restored.trackId);
    const offset = tracks
      .slice(0, restoredIndex)
      .reduce((sum, track) => sum + (track.durationSeconds ?? 0), 0);
    // Only the whole-book offset survived; it must land back in the same place.
    assert.ok(Math.abs(offset + restored.positionSeconds - bookPositionSeconds) < 1);
  }
});

test("a near-zero local copy over substantial server progress is a suspect reset", () => {
  const hoursIn = progress({ bookPositionSeconds: 7200, updatedAt: "2026-07-23T01:00:00.000Z" });
  // A fresh timestamp cannot make a failed restore's ~0 outrank real listening.
  const failedRestore = progress({ bookPositionSeconds: 0, updatedAt: "2026-07-23T09:00:00.000Z" });
  assert.equal(isSuspectProgressReset(failedRestore, hoursIn), true);

  // A deliberate restart synced to the server leaves both copies near zero.
  const restartedServer = progress({ bookPositionSeconds: 3 });
  assert.equal(isSuspectProgressReset(failedRestore, restartedServer), false);

  // Ordinary rewinds are far from zero and never suspect.
  const rewound = progress({ bookPositionSeconds: 3600 });
  assert.equal(isSuspectProgressReset(rewound, hoursIn), false);

  // A book that has barely started cannot lose substantial progress.
  const barelyStarted = progress({ bookPositionSeconds: 90 });
  assert.equal(isSuspectProgressReset(progress({ bookPositionSeconds: 0 }), barelyStarted), false);

  assert.equal(isSuspectProgressReset(null, hoursIn), false);
  assert.equal(isSuspectProgressReset(failedRestore, null), false);
});

test("whole-book position recovers progress when a saved track id changes", () => {
  const location = resolveProgressLocation(
    [
      { id: "new-track-1", durationSeconds: 30 },
      { id: "new-track-2", durationSeconds: 30 }
    ],
    progress({ trackId: "old-track-2", positionSeconds: 12, bookPositionSeconds: 42 })
  );
  assert.deepEqual(location, { trackId: "new-track-2", positionSeconds: 12 });
});

test("the library listing's progress summary works as a resume point", () => {
  const summary = {
    status: "inProgress",
    bookPositionSeconds: 42,
    durationSeconds: 60,
    updatedAt: "2025-07-11T01:00:00.000Z"
  };
  const fallback = progressFromBookSummary("book-1", summary);
  assert.equal(fallback?.bookPositionSeconds, 42);
  assert.equal(fallback?.updatedAt, summary.updatedAt);

  // The summary has no track id; the whole-book offset must map to a track.
  const location = resolveProgressLocation(
    [
      { id: "track-1", durationSeconds: 30 },
      { id: "track-2", durationSeconds: 30 }
    ],
    fallback
  );
  assert.deepEqual(location, { trackId: "track-2", positionSeconds: 12 });

  assert.equal(progressFromBookSummary("book-1", null), null);
  assert.equal(
    progressFromBookSummary("book-1", { ...summary, status: "notStarted" }),
    null
  );
});

test("the shelf's play button resumes exactly when it says Resume", () => {
  // The same summary drives the label and the handler: a book the shelf shows
  // as 9% read must not reopen at the opening credits.
  const partway = summarizeBookProgress(
    { durationSeconds: 25_560, tracks: [{ durationSeconds: 25_560 }] },
    progress({ positionSeconds: 2_040, bookPositionSeconds: 2_040, durationSeconds: 25_560 })
  );
  assert.equal(partway?.status, "inProgress");
  assert.equal(shouldResumeSavedPosition(partway), true);

  // "Read it again" and "Begin this reading" are deliberate starts at zero.
  const finished = summarizeBookProgress(
    { durationSeconds: 25_560, tracks: [{ durationSeconds: 25_560 }] },
    progress({ positionSeconds: 25_560, bookPositionSeconds: 25_560, durationSeconds: 25_560 })
  );
  assert.equal(finished?.status, "finished");
  assert.equal(shouldResumeSavedPosition(finished), false);
  assert.equal(shouldResumeSavedPosition(null), false);
  assert.equal(
    shouldResumeSavedPosition({ status: "inProgress", bookPositionSeconds: 0 }),
    false
  );
});

test("a foregrounded idle session adopts only a strictly newer, materially different server copy", () => {
  const local = progress({ bookPositionSeconds: 1000, updatedAt: "2026-08-27T08:00:00.000Z" });
  const webFinal = progress({
    bookPositionSeconds: 5000,
    positionSeconds: 1400,
    trackId: "track-2",
    // Server rows carry server-issued millisecond revisions, not ISO strings.
    updatedAt: String(Date.parse("2026-08-27T12:00:00.000Z"))
  });

  // The reported cross-save sequence: web listened while this app was in the
  // background, so the server's copy is newer and far ahead. Adopt it.
  const adopted = adoptableServerProgress(local, webFinal);
  assert.equal(adopted, webFinal);
  assert.deepEqual(
    resolveProgressLocation([
      { id: "track-1", durationSeconds: 3600 },
      { id: "track-2", durationSeconds: 3600 },
      { id: "track-3", durationSeconds: 3600 }
    ], adopted),
    { trackId: "track-2", positionSeconds: 1400 }
  );

  // A deliberate rewind or restart made on another device is newer but
  // behind; the server's own regression guards already vetted it. Adopt it.
  const webRestart = progress({
    bookPositionSeconds: 3,
    updatedAt: String(Date.parse("2026-08-27T12:00:00.000Z"))
  });
  assert.equal(adoptableServerProgress(local, webRestart), webRestart);

  // No stored server row, or a server copy that is not strictly newer,
  // changes nothing — the local session stays authoritative.
  assert.equal(adoptableServerProgress(local, null), null);
  assert.equal(
    adoptableServerProgress(local, progress({
      bookPositionSeconds: 5000,
      updatedAt: "2026-08-27T07:00:00.000Z"
    })),
    null
  );
  assert.equal(
    adoptableServerProgress(local, progress({
      bookPositionSeconds: 5000,
      updatedAt: "2026-08-27T08:00:00.000Z"
    })),
    null
  );

  // A newer revision within the clock-slack of the same position is this
  // device's own last accepted write echoed back. Re-seeking would make a
  // paused player twitch for no benefit.
  assert.equal(
    adoptableServerProgress(local, progress({
      bookPositionSeconds: 1001.5,
      updatedAt: String(Date.parse("2026-08-27T08:00:05.000Z"))
    })),
    null
  );

  // A device with no local copy at all takes whatever the server has.
  const serverOnly = progress({ updatedAt: String(Date.parse("2026-08-27T12:00:00.000Z")) });
  assert.equal(adoptableServerProgress(null, serverOnly), serverOnly);
});

test("a pause save refused after resume still lets the player adopt the newer copy", () => {
  // Paused here at 25:00, the save suspended with the WebView. Another device
  // then listened to 36:40, and the late save came back with that copy.
  const pauseSave = progress({
    bookPositionSeconds: 1500,
    updatedAt: String(Date.parse("2026-09-14T22:00:00.000Z"))
  });
  const elsewhere = progress({
    bookPositionSeconds: 2200,
    updatedAt: String(Date.parse("2026-09-14T22:10:00.000Z"))
  });
  assert.equal(saveWasOverruled(pauseSave, elsewhere), true);

  // The checkpoint healed with the server's answer matches the server, so
  // measuring against it adopts nothing and the player stays on 25:00.
  const healed = progressAfterSave(pauseSave, pauseSave, elsewhere);
  assert.equal(adoptableServerProgress(healed, elsewhere), null);

  // Resuming re-stamps the unchanged position, so the refused save can be the
  // newer revision; the server refused it as a regression. Timestamps cannot
  // decide this one, but the distance from the server's answer still does.
  const restamped = progress({
    ...pauseSave,
    updatedAt: String(Date.parse("2026-09-14T22:15:00.000Z"))
  });
  assert.equal(adoptableServerProgress(restamped, elsewhere), null);
  assert.equal(saveWasOverruled(restamped, elsewhere), true);

  // An accepted save echoed back within the clock slack was not overruled.
  assert.equal(
    saveWasOverruled(pauseSave, progress({ ...pauseSave, bookPositionSeconds: 1501.5 })),
    false
  );
});


test("resuming an unmeasurable track preserves the saved track position", () => {
  for (const durationSeconds of [null, 0, -1]) {
    assert.deepEqual(
      resolveProgressLocation(
        [{ id: "t1", durationSeconds: 3600 }, { id: "t2", durationSeconds }],
        progress({ trackId: "t2", positionSeconds: 1800, bookPositionSeconds: 5400 })
      ),
      { trackId: "t2", positionSeconds: 1800 }
    );
  }
  assert.deepEqual(
    resolveProgressLocation(
      [{ id: "t2", durationSeconds: 1200 }],
      progress({ trackId: "t2", positionSeconds: 1800 })
    ),
    { trackId: "t2", positionSeconds: 1200 },
    "a measured duration still bounds the resume point"
  );
});

test("whole-book seeks keep the last track's start offset at the exact endpoint", () => {
  assert.deepEqual(resolveBookPosition([{ id: "one", durationSeconds: 3600 }], 3600),
    { trackId: "one", positionSeconds: 3600 });
  const tracks = [{ id: "one", durationSeconds: 1800 }, { id: "two", durationSeconds: 1800 }];
  assert.deepEqual(resolveBookPosition(tracks, 3600), { trackId: "two", positionSeconds: 1800 });
  assert.deepEqual(resolveBookPosition(tracks, 1800), { trackId: "two", positionSeconds: 0 });
  assert.deepEqual(resolveBookPosition(tracks, 4000), { trackId: "two", positionSeconds: 1800 });
  assert.deepEqual(resolveBookPosition(tracks, -1), { trackId: "one", positionSeconds: 0 });
});

test("dirty offline progress outranks server clocks until acknowledged", () => {
  const server = progress({ bookPositionSeconds: 1000, updatedAt: "2026-09-30T12:00:00Z" });
  const recorded = progress({ bookPositionSeconds: 1060, updatedAt: "2026-09-30T11:56:00Z" });
  const local = pendingProgress(recorded, syncedProgress(server, "2026-09-30T11:55:00Z"));
  const disk = memoryStorage();
  writeProgressCheckpoint(disk, "server", "reader", local);
  const reopened = readProgressCheckpoint(disk, "server", "reader", local.bookId)!;
  assert.equal(freshestProgress(server, reopened), reopened);
  assert.equal(progressNeedsSync(reopened, server), true);
  assert.equal(reopened.baseUpdatedAt, server.updatedAt);
  assert.equal(adoptableServerProgress(reopened, server), null);
  const saved = syncedProgress({ ...server, bookPositionSeconds: 1060, updatedAt: "2026-09-30T12:01:01Z" }, recorded.updatedAt);
  assert.equal(freshestProgress(reopened, saved), saved);
  assert.equal(progressNeedsSync(saved, server), false);
});

test("acknowledging an in-flight save only rebases newer pending edits", () => {
  const canonical = syncedProgress(progress(), "2025-07-11T00:50:00Z");
  const attempted = pendingProgress(progress({ bookPositionSeconds: 40, updatedAt: "2025-07-11T00:51:00Z" }), canonical);
  const newer = pendingProgress(progress({ bookPositionSeconds: 50, updatedAt: "2025-07-11T00:51:02Z" }), attempted);
  const saved = progress({ bookPositionSeconds: 40, updatedAt: "2025-07-11T01:01:01Z", accepted: true });
  const rebased = rebasePendingProgress(newer, attempted, saved);
  assert.equal(rebased.bookPositionSeconds, 50);
  assert.equal(rebased.updatedAt, newer.updatedAt);
  assert.equal(rebased.baseUpdatedAt, saved.updatedAt);
  assert.equal(rebased.syncStatus, "pending");
  assert.equal(progressNeedsSync(rebased, saved), true);
  // The server clamped the stored position (a clock past the track's end); the
  // save was still accepted, so queued edits must build on its revision.
  const normalized = rebasePendingProgress(newer, attempted, { ...saved, bookPositionSeconds: 39.25 });
  assert.equal(normalized.baseUpdatedAt, saved.updatedAt);
  assert.equal(normalized.bookPositionSeconds, 50);
  assert.equal(rebasePendingProgress(newer, attempted, { ...saved, trackId: "track-2" }), newer);
  const refused = { ...saved, bookPositionSeconds: 1800, accepted: false };
  assert.equal(rebasePendingProgress(newer, attempted, refused), newer);
  assert.equal(rebasePendingProgress(newer, attempted, { ...saved, accepted: false }), newer);
  assert.equal(rebasePendingProgress(newer, attempted, { ...saved, accepted: undefined }), newer);
});

test("recording provenance survives own acknowledgments but never follows another client's position", () => {
  const initial = pendingProgress(progress(), syncedProgress(progress()));
  const offline = pendingProgress(progress({ bookPositionSeconds: 100 }), initial);
  assert.equal(offline.recording!.id, initial.recording!.id);
  assert.equal(offline.recording!.sequence, initial.recording!.sequence + 1);
  const saved = { ...initial, updatedAt: "1790769600001", accepted: true };
  const own = syncedProgress(saved, initial.localUpdatedAt, initial);
  const next = pendingProgress(progress({ bookPositionSeconds: 120 }), own);
  assert.equal(next.recording!.id, initial.recording!.id);
  assert.equal(next.recording!.sequence, initial.recording!.sequence + 1);
  const fetched = syncedProgress(saved);
  const otherClient = pendingProgress(progress({ bookPositionSeconds: 120 }), fetched);
  assert.notEqual(otherClient.recording!.id, initial.recording!.id);
  const seek = pendingProgress(progress({ bookPositionSeconds: 10 }), next, saved.updatedAt, true);
  assert.equal(seek.recording!.id, next.recording!.id);
  assert.equal(seek.recording!.sequence, next.recording!.sequence + 1);
});

test("two windows reading the same journal create distinct edits and preserve their retry identities", async () => {
  const otherWindow = await import(new URL("../src/reliability.ts?other-window", import.meta.url).href);
  const previous = pendingProgress(progress(), null);
  const first = pendingProgress(progress({ positionSeconds: 4 }), previous);
  const second = otherWindow.pendingProgress(progress({ positionSeconds: 6 }), previous);
  assert.equal(first.recording!.id, second.recording!.id);
  assert.equal(first.recording!.sequence, second.recording!.sequence);
  assert.notEqual(first.recording!.editId, second.recording!.editId);
  assert.deepEqual(identifyProgressRecording(second).recording, second.recording);
  const receipt = { ...first, accepted: true, updatedAt: "1790769600001" };
  assert.equal(rebasePendingProgress(second, first, receipt), second);
  assert.equal(syncedProgress(receipt, receipt.updatedAt, second).localRecordingId, undefined);

  const originalBranch = first.recording!.branchId!;
  assert.equal(previous.recording!.branchId, originalBranch);
  assert.notEqual(second.recording!.branchId, originalBranch);
  let queued = second;
  for (let position = 7; position <= 12; position++) {
    queued = otherWindow.pendingProgress(progress({ positionSeconds: position }), queued);
  }
  assert.equal(queued.recording!.branchId, second.recording!.branchId);
  assert.deepEqual(queued.recording!.priorBranches, { [originalBranch]: previous.recording!.sequence });
  assert.equal(rebasePendingProgress(queued, first, receipt), queued);
  // A missing parent and a missing edit ID do not establish a link.
  const unlinked = { ...queued, recording: { ...queued.recording!, parentEditId: undefined } };
  const legacy = { ...receipt, recording: { ...first.recording!, editId: undefined } };
  assert.equal(rebasePendingProgress(unlinked, first, legacy), unlinked);

  const restarted = await import(new URL("../src/reliability.ts?restarted-window", import.meta.url).href);
  const resumed = restarted.pendingProgress(progress({ positionSeconds: 13 }), queued);
  assert.notEqual(resumed.recording.branchId, queued.recording!.branchId);
  assert.deepEqual(resumed.recording.priorBranches, {
    [originalBranch]: previous.recording!.sequence,
    [queued.recording!.branchId!]: queued.recording!.sequence
  });
  const descendant = restarted.pendingProgress(progress({ positionSeconds: 14 }), resumed);
  assert.deepEqual(descendant.recording.priorBranches, resumed.recording.priorBranches);
  const ownReceipt = { ...second, accepted: true, updatedAt: "1790769600002" };
  assert.equal(rebasePendingProgress(descendant, second, ownReceipt).baseUpdatedAt, ownReceipt.updatedAt);
  assert.equal(rebasePendingProgress(descendant, first, receipt), descendant);
});

test("local mutations in the same millisecond stay distinct from their acknowledgement", () => {
  const recordedAt = "2026-09-30T12:00:00.000Z";
  const acknowledged = syncedProgress(progress({ updatedAt: "1790769600000" }), recordedAt);
  const edit = pendingProgress(progress({ updatedAt: recordedAt, bookPositionSeconds: 40 }), acknowledged);
  assert.equal(freshestProgress(acknowledged, edit), edit);
  const saved = syncedProgress({ ...edit, updatedAt: "1790769600001" }, edit.localUpdatedAt);
  assert.equal(freshestProgress(edit, saved), saved);
});

test("only a fresh seek adopts the newest known server revision regardless of which copy knows it", () => {
  const older = "1790769600000";
  const newer = "1790769720000";
  for (const [acknowledged, listed] of [[older, newer], [newer, older]]) {
    const previous = syncedProgress(progress({ updatedAt: acknowledged }));
    previous.baseUpdatedAt = "1790769540000";
    const automatic = pendingProgress(progress(), previous, listed);
    const intentional = pendingProgress(progress(), previous, listed, true);
    assert.equal(automatic.baseUpdatedAt, previous.baseUpdatedAt);
    assert.equal(intentional.baseUpdatedAt, newer);
    assert.equal(intentional.acknowledgedUpdatedAt, newer);
  }
});

test("locally synthesized summaries expose only a known server revision", () => {
  const book = { durationSeconds: 7200, tracks: [{ durationSeconds: 7200 }] };
  const unknown = summarizeBookProgress(book, progress({ updatedAt: "2026-09-30T15:00:00Z" }));
  assert.equal(serverRevisionFromSummary(unknown), undefined);
  const acknowledged = syncedProgress(progress({ updatedAt: "1790769600000" }));
  const local = pendingProgress(progress({ updatedAt: "2026-09-30T15:00:00Z" }), acknowledged);
  const summary = summarizeBookProgress(book, local);
  assert.equal(summary?.updatedAt, local.updatedAt);
  assert.equal(serverRevisionFromSummary(summary), acknowledged.updatedAt);
  assert.equal(serverRevisionFromSummary({ updatedAt: "1790769720000" }), "1790769720000");
});
