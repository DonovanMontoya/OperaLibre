import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import {
  adoptableServerProgress,
  endedShortOfTrack,
  freshestProgress,
  isSuspectProgressReset,
  journalProgressAttempt,
  pendingProgress,
  progressAfterSave,
  progressNeedsSync,
  progressTimestamp,
  readProgressCheckpoint,
  rebasePendingProgress,
  resolveActivePlaybackBookId,
  resolveBookId,
  resolveBookPosition,
  resolveProgressLocation,
  shouldFlagIntentionalRegression,
  summarizeBookProgress,
  syncedProgress,
  writeProgressCheckpoint
} from "../src/reliability.ts";
import type { Progress } from "../src/types.ts";

// Evenly spread over the range at millisecond resolution. fc.double spreads
// over bit patterns instead, so nearly every value it draws is next to zero.
const real = (min: number, max: number) =>
  fc.integer({ min: Math.ceil(min * 1000), max: Math.floor(max * 1000) }).map((value) => value / 1000);

// Instants on whole seconds, so the ISO and epoch-second spellings of one
// instant name exactly the same time.
const instant = fc.integer({ min: 1_600_000_000, max: 1_900_000_000 }).map((seconds) => seconds * 1000);
const iso = (ms: number) => new Date(ms).toISOString();
const stamp = fc.tuple(instant, fc.boolean()).map(([ms, epoch]) => (epoch ? String(ms / 1000) : iso(ms)));
const seconds = real(0, 400_000);
const recordingId = fc.stringMatching(/^[a-f0-9]{32}$/);
const sequence = fc.integer({ min: 1, max: 1_000_000 });

function progress(overrides: Partial<Progress> = {}): Progress {
  return {
    bookId: "book",
    trackId: "track",
    positionSeconds: 0,
    bookPositionSeconds: 0,
    durationSeconds: null,
    updatedAt: iso(1_700_000_000_000),
    ...overrides
  };
}

const position = fc.record({ positionSeconds: seconds, bookPositionSeconds: seconds });
const serverCopy = fc.record({ at: stamp, place: position })
  .map(({ at, place }) => progress({ ...place, updatedAt: at }));
const journal = fc.record({
  at: instant,
  localAt: instant,
  place: position,
  syncStatus: fc.constantFrom("pending" as const, "synced" as const, undefined),
  id: recordingId,
  sequence,
  owned: fc.boolean(),
  base: fc.option(stamp, { nil: undefined }),
  acknowledged: fc.option(stamp, { nil: undefined })
}).map((value) => progress({
  ...value.place,
  updatedAt: iso(value.at),
  localUpdatedAt: iso(value.localAt),
  syncStatus: value.syncStatus,
  recording: { id: value.id, sequence: value.sequence },
  localRecordingId: value.owned ? value.id : undefined,
  baseUpdatedAt: value.base,
  acknowledgedUpdatedAt: value.acknowledged
}));

function memoryStorage() {
  const items = new Map<string, string>();
  return {
    items,
    getItem: (key: string) => items.get(key) ?? null,
    setItem: (key: string, value: string) => { items.set(key, value); }
  };
}

const trackDuration = fc.oneof(
  { weight: 4, arbitrary: real(1, 40_000) },
  { weight: 1, arbitrary: fc.constantFrom(null, 0) }
);
const tracks = fc.array(trackDuration, { minLength: 1, maxLength: 8 })
  .map((durations) => durations.map((durationSeconds, index) => ({ id: `t${index}`, durationSeconds })));

// 5f7a1bb6: the same instant must order the same way however it was spelled.
test("epoch-second and ISO spellings of one instant are the same timestamp", () => {
  check(fc.property(instant, (ms) => {
    assert.equal(progressTimestamp(String(ms / 1000)), ms);
    assert.equal(progressTimestamp(iso(ms)), ms);
    assert.equal(progressTimestamp(String(ms)), ms);
  }));
});

// 5f7a1bb6: a NaN comparator left the shelf on whichever book sorted first.
test("the shelf reopens on the most recently heard book whatever the timestamp spelling", () => {
  check(fc.property(
    fc.uniqueArray(instant, { minLength: 1, maxLength: 8 }),
    fc.array(fc.boolean(), { minLength: 8, maxLength: 8 }),
    fc.integer({ min: 0, max: 3 }),
    (times, epoch, unheard) => {
      const heard = times.map((ms, index) => ({
        id: `heard${index}`,
        progress: { updatedAt: epoch[index] ? String(ms / 1000) : iso(ms) }
      }));
      const books = [
        ...Array.from({ length: unheard }, (_, index) => ({ id: `new${index}`, progress: null })),
        ...heard
      ];
      const newest = heard[times.indexOf(Math.max(...times))].id;
      assert.equal(resolveBookId(books, null), newest);
      assert.equal(resolveBookId(books, "gone", "also-gone"), newest);
    }
  ));
});

// c2f98bcc: a listing that calls a playing book finished must not end its session.
test("a playing book keeps its session while it is still in the library", () => {
  check(fc.property(
    fc.array(fc.record({
      tracks: fc.array(fc.constant(0), { maxLength: 2 }),
      status: fc.constantFrom("notStarted", "inProgress", "finished")
    }), { minLength: 1, maxLength: 6 }),
    fc.nat({ max: 7 }),
    fc.boolean(),
    (entries, pick, isPlaying) => {
      const books = entries.map((entry, index) => ({
        id: `b${index}`, tracks: entry.tracks, progress: { status: entry.status }
      }));
      const preferred = `b${pick}`;
      const book = books.find((candidate) => candidate.id === preferred);
      const active = resolveActivePlaybackBookId(books, preferred, isPlaying);
      if (!book || book.tracks.length === 0) return assert.equal(active, null);
      if (isPlaying) return assert.equal(active, preferred);
      assert.equal(active, book.progress.status === "finished" ? null : preferred);
    }
  ));
});

// e87ac9d8, 09478cef: a partial sum of track lengths is not a book length.
test("a book with an unmeasured track is never finished by position alone", () => {
  check(fc.property(tracks, fc.constantFrom(null, 0), seconds, (bookTracks, bookDuration, bookPosition) => {
    fc.pre(bookTracks.some((track) => !track.durationSeconds));
    const summary = summarizeBookProgress(
      { durationSeconds: bookDuration, tracks: bookTracks },
      progress({ bookPositionSeconds: bookPosition })
    )!;
    assert.equal(summary.durationSeconds, null);
    assert.equal(summary.remainingSeconds, null);
    assert.equal(summary.percentComplete, null);
    assert.equal(summary.bookPositionSeconds, bookPosition);
    assert.notEqual(summary.status, "finished");
  }));
});

// e87ac9d8: the summary's numbers describe one consistent place in the book.
test("a progress summary stays inside the book and agrees with itself", () => {
  check(fc.property(
    tracks,
    fc.option(real(1, 400_000), { nil: null }),
    real(-1000, 500_000),
    fc.constantFrom(undefined, null, true, false),
    (bookTracks, bookDuration, bookPosition, finishedOverride) => {
      const summary = summarizeBookProgress(
        { durationSeconds: bookDuration, tracks: bookTracks },
        progress({ bookPositionSeconds: bookPosition, finishedOverride })
      )!;
      assert.ok(summary.bookPositionSeconds >= 0);
      if (summary.durationSeconds !== null) {
        assert.ok(summary.bookPositionSeconds <= summary.durationSeconds);
        assert.ok(Math.abs(summary.bookPositionSeconds + summary.remainingSeconds! - summary.durationSeconds) < 1e-6);
        assert.ok(summary.percentComplete! >= 0 && summary.percentComplete! <= 100);
      }
      // The listener's explicit choice outranks anything inferred from position.
      if (finishedOverride === true) assert.equal(summary.status, "finished");
      if (finishedOverride === false) assert.notEqual(summary.status, "finished");
      if (summary.status === "notStarted") assert.equal(summary.bookPositionSeconds, 0);
      if (summary.status === "inProgress") assert.ok(summary.bookPositionSeconds > 0);
    }
  ));
});

// 5ee4ffea: seeking and restoring share one mapping from a book offset to a track.
test("a whole-book offset inside a fully measured book maps to the track that contains it", () => {
  check(fc.property(
    fc.array(real(1, 40_000), { minLength: 1, maxLength: 8 }),
    real(0, 0.999),
    (durations, fraction) => {
      const bookTracks = durations.map((durationSeconds, index) => ({ id: `t${index}`, durationSeconds }));
      const total = durations.reduce((sum, value) => sum + value, 0);
      const bookPosition = total * fraction;
      const located = resolveBookPosition(bookTracks, bookPosition)!;
      const index = bookTracks.findIndex((track) => track.id === located.trackId);
      const start = durations.slice(0, index).reduce((sum, value) => sum + value, 0);
      assert.ok(located.positionSeconds >= 0 && located.positionSeconds <= durations[index]);
      assert.ok(Math.abs(start + located.positionSeconds - bookPosition) < 1e-6);
      assert.deepEqual(
        resolveProgressLocation(bookTracks, progress({ trackId: "renamed", bookPositionSeconds: bookPosition })),
        located
      );
    }
  ));
});

// 5ee4ffea: a boundary belongs to the track that starts there; the end of the book to its last track.
test("track boundaries and the end of the book resolve the same way for seeks and restores", () => {
  check(fc.property(
    // Whole seconds keep the expected offsets exact.
    fc.array(fc.integer({ min: 1, max: 40_000 }), { minLength: 2, maxLength: 8 }),
    fc.nat({ max: 7 }),
    fc.integer({ min: 0, max: 5000 }),
    (durations, pick, overshoot) => {
      const bookTracks = durations.map((durationSeconds, index) => ({ id: `t${index}`, durationSeconds }));
      const starts = durations.map((_, index) => durations.slice(0, index).reduce((sum, value) => sum + value, 0));
      const index = 1 + (pick % (durations.length - 1));
      const last = durations.length - 1;
      const cases: Array<[number, { trackId: string; positionSeconds: number }]> = [
        [starts[index], { trackId: `t${index}`, positionSeconds: 0 }],
        [starts[last] + durations[last] + overshoot, { trackId: `t${last}`, positionSeconds: durations[last] }]
      ];
      for (const [bookPosition, expected] of cases) {
        assert.deepEqual(resolveBookPosition(bookTracks, bookPosition), expected);
        assert.deepEqual(
          resolveProgressLocation(bookTracks, progress({ trackId: "renamed", bookPositionSeconds: bookPosition })),
          expected
        );
      }
    }
  ));
});

// 4cbcd341: an unmeasured track still starts where the measured tracks before it end.
test("an offset at the start of an unmeasured track opens that track", () => {
  check(fc.property(
    fc.array(real(1, 40_000), { maxLength: 5 }),
    fc.constantFrom(null, 0),
    fc.array(trackDuration, { minLength: 1, maxLength: 3 }),
    (before, unmeasured, after) => {
      const durations = [...before, unmeasured, ...after];
      const bookTracks = durations.map((durationSeconds, index) => ({ id: `t${index}`, durationSeconds }));
      const start = before.reduce((sum, value) => sum + value, 0);
      assert.deepEqual(resolveBookPosition(bookTracks, start), { trackId: `t${before.length}`, positionSeconds: 0 });
    }
  ));
});

// d00d4360: a zero or missing track length says nothing about where the listener was.
test("a saved position on a known track is kept, bounded only by a measured length", () => {
  check(fc.property(tracks, fc.nat({ max: 7 }), seconds, (bookTracks, pick, saved) => {
    const track = bookTracks[pick % bookTracks.length];
    const located = resolveProgressLocation(bookTracks, progress({ trackId: track.id, positionSeconds: saved }))!;
    assert.equal(located.trackId, track.id);
    assert.equal(located.positionSeconds, track.durationSeconds ? Math.min(saved, track.durationSeconds) : saved);
  }));
});

// 5ee4ffea: a pending copy older than its own acknowledgement must not outrank it.
test("the freshest copy is never a pending edit the device has already had acknowledged", () => {
  check(fc.property(fc.array(journal, { minLength: 1, maxLength: 5 }), (copies) => {
    const chosen = freshestProgress(...copies)!;
    assert.ok(copies.includes(chosen));
    const acknowledgedAt = Math.max(0, ...copies
      .filter((copy) => copy.syncStatus === "synced")
      .map((copy) => progressTimestamp(copy.localUpdatedAt!)));
    if (chosen.syncStatus === "pending") {
      assert.ok(progressTimestamp(chosen.localUpdatedAt!) > acknowledgedAt);
    }
    // An unacknowledged edit beats every server-stamped copy, whatever the server's clock says.
    const live = copies.filter((copy) => copy.syncStatus === "pending"
      && progressTimestamp(copy.localUpdatedAt!) > acknowledgedAt);
    if (live.length) {
      assert.equal(chosen.syncStatus, "pending");
      assert.equal(
        progressTimestamp(chosen.localUpdatedAt!),
        Math.max(...live.map((copy) => progressTimestamp(copy.localUpdatedAt!)))
      );
    }
  }));
});

// 5ee4ffea: acknowledged copies never replay; unacknowledged edits always do.
test("only an unacknowledged copy is replayed, whatever the two clocks say", () => {
  check(fc.property(journal, fc.option(serverCopy, { nil: null }), (local, server) => {
    if (local.syncStatus === "synced") assert.equal(progressNeedsSync(local, server), false);
    if (local.syncStatus === "pending") assert.equal(progressNeedsSync(local, server), true);
  }));
});

// 4cbcd341, 5ee4ffea: the causal base is a server revision and only moves forward.
test("a new local edit never forgets a server revision and never uses a device clock as one", () => {
  check(fc.property(
    serverCopy, fc.option(journal, { nil: null }), fc.option(stamp, { nil: undefined }), fc.boolean(),
    (edit, previous, serverUpdatedAt, intentionalSeek) => {
      const pending = pendingProgress(edit, previous, serverUpdatedAt, intentionalSeek);
      const previousAcknowledged = previous?.acknowledgedUpdatedAt
        ?? (previous?.syncStatus === "synced" ? previous.updatedAt : undefined);
      const known = [previousAcknowledged, serverUpdatedAt].filter((value) => value !== undefined);
      assert.equal(pending.syncStatus, "pending");
      if (known.length === 0) {
        assert.equal(pending.acknowledgedUpdatedAt, undefined);
      } else {
        assert.ok(known.includes(pending.acknowledgedUpdatedAt));
        assert.equal(
          progressTimestamp(pending.acknowledgedUpdatedAt!),
          Math.max(...known.map((value) => progressTimestamp(value!)))
        );
      }
      // A deliberate seek builds on the newest revision; anything else keeps the base it had.
      if (intentionalSeek && known.length) assert.equal(pending.baseUpdatedAt, pending.acknowledgedUpdatedAt);
      if (!intentionalSeek && previous?.syncStatus === "pending") {
        assert.equal(pending.baseUpdatedAt, previous.baseUpdatedAt);
      }
      if (previous) {
        assert.ok(progressTimestamp(pending.localUpdatedAt!) > progressTimestamp(previous.localUpdatedAt!));
      }
      assert.ok(progressTimestamp(pending.localUpdatedAt!) >= progressTimestamp(edit.updatedAt));
    }
  ));
});

// 0af3ac8c: successive edits form one ordered recording the server can deduplicate.
test("successive local edits keep one recording identity with a rising sequence", () => {
  check(fc.property(fc.array(serverCopy, { minLength: 2, maxLength: 6 }), fc.option(serverCopy, { nil: null }), (edits, fetched) => {
    // A recording identifier that arrived from the server is never inherited.
    const foreign = fetched && { ...fetched, recording: { id: "a".repeat(32), sequence: 7 } };
    let previous: Progress | null = foreign;
    const chain = edits.map((edit) => (previous = pendingProgress(edit, previous)));
    assert.match(chain[0].recording!.id, /^[a-f0-9]{32}$/);
    assert.notEqual(chain[0].recording!.id, foreign?.recording.id);
    for (const [index, entry] of chain.entries()) {
      assert.equal(entry.recording!.id, chain[0].recording!.id);
      assert.equal(entry.localRecordingId, entry.recording!.id);
      assert.equal(entry.recording!.sequence, chain[0].recording!.sequence + index);
    }
  }));
});

// 0af3ac8c: an acknowledgement owns a recording only when the server accepted this device's write.
test("an acknowledged copy claims a recording only for this device's accepted write", () => {
  check(fc.property(journal, serverCopy, fc.boolean(), fc.boolean(), fc.boolean(), (attempted, reply, accepted, sameId, sameSequence) => {
    const mine = { ...attempted, localRecordingId: attempted.recording!.id };
    const saved = {
      ...reply,
      accepted,
      recording: {
        id: sameId ? mine.recording!.id : "f".repeat(32),
        sequence: mine.recording!.sequence + (sameSequence ? 0 : 1)
      }
    };
    const synced = syncedProgress(saved, iso(1_800_000_000_000), mine);
    assert.equal(synced.syncStatus, "synced");
    assert.equal(synced.baseUpdatedAt, saved.updatedAt);
    assert.equal(synced.acknowledgedUpdatedAt, saved.updatedAt);
    assert.equal(synced.localRecordingId, accepted && sameId && sameSequence ? mine.recording!.id : undefined);
  }));
});

// e83b9fa7, 0af3ac8c: an accepted save moves queued edits onto its revision, wherever the server put the position.
test("an accepted save rebases the edit queued behind it without moving that edit", () => {
  check(fc.property(journal, journal, serverCopy, fc.boolean(), sequence, (queued, sent, reply, sameRecording, savedSequence) => {
    const attempted = { ...sent, trackId: "track" };
    const local = {
      ...queued, syncStatus: "pending" as const, baseUpdatedAt: attempted.baseUpdatedAt,
      localRecordingId: queued.recording!.id
    };
    const saved = {
      ...reply, accepted: true,
      recording: { id: sameRecording ? local.recording!.id : "e".repeat(32), sequence: savedSequence }
    };
    const rebased = rebasePendingProgress(local, attempted, saved);
    assert.equal(rebased.baseUpdatedAt, saved.updatedAt);
    assert.equal(rebased.acknowledgedUpdatedAt, saved.updatedAt);
    assert.equal(rebased.bookPositionSeconds, local.bookPositionSeconds);
    assert.equal(rebased.positionSeconds, local.positionSeconds);
    assert.equal(rebased.localUpdatedAt, local.localUpdatedAt);
    assert.equal(rebased.recording!.id, local.recording!.id);
    // The queued edit happened after the saved one, so it must sort after it.
    if (sameRecording) assert.ok(rebased.recording!.sequence > saved.recording.sequence);
    assert.ok(rebased.recording!.sequence >= local.recording!.sequence);

    assert.equal(rebasePendingProgress(local, attempted, { ...saved, accepted: false }), local);
    assert.equal(rebasePendingProgress(local, attempted, { ...saved, accepted: undefined }), local);
  }));
});

// 853fe86f, 5ee4ffea, 0af3ac8c: a reply to an older request never replaces a later local checkpoint.
test("a save reply replaces the checkpoint only when the checkpoint is still the one that was sent", () => {
  const laterEdit = fc.constantFrom<(value: Progress) => Progress>(
    (value) => ({ ...value, localUpdatedAt: iso(progressTimestamp(value.localUpdatedAt!) + 1) }),
    (value) => ({ ...value, updatedAt: iso(progressTimestamp(value.updatedAt) + 1000) }),
    (value) => ({ ...value, recording: { ...value.recording!, sequence: value.recording!.sequence + 1 } }),
    (value) => ({ ...value, recording: { ...value.recording!, id: "d".repeat(32) } }),
    (value) => ({ ...value, positionSeconds: value.positionSeconds + 1 }),
    (value) => ({ ...value, bookPositionSeconds: value.bookPositionSeconds + 1 }),
    (value) => ({ ...value, trackId: "next-track" })
  );
  check(fc.property(journal, serverCopy, laterEdit, (attempted, saved, edit) => {
    const later = edit(attempted);
    assert.equal(progressAfterSave(later, attempted, saved), later);
    assert.equal(progressAfterSave(later, null, saved), later);
    assert.equal(progressAfterSave({ ...attempted }, attempted, saved), saved);
    assert.equal(progressAfterSave(null, attempted, saved), saved);
  }));
});

// 0af3ac8c: journalling a send must not overwrite an edit made since the send was prepared.
test("journalling an attempt leaves an intervening checkpoint untouched", () => {
  check(fc.property(journal, journal, fc.boolean(), (observed, attemptedBase, intervened) => {
    const storage = memoryStorage();
    const attempted = { ...attemptedBase, localUpdatedAt: iso(progressTimestamp(observed.localUpdatedAt!) + 5) };
    const current = intervened
      ? { ...observed, bookPositionSeconds: observed.bookPositionSeconds + 30, localUpdatedAt: iso(progressTimestamp(observed.localUpdatedAt!) + 1) }
      : observed;
    assert.ok(writeProgressCheckpoint(storage, "server", "user", current));
    const before = [...storage.items];
    const journalled = journalProgressAttempt(storage, "server", "user", attempted, observed);
    assert.equal(journalled, !intervened);
    if (intervened) assert.deepEqual([...storage.items], before);
    assert.deepEqual(
      readProgressCheckpoint(storage, "server", "user", "book"),
      JSON.parse(JSON.stringify(intervened ? current : attempted))
    );
  }));
});

// b9e85d3c, 5ee4ffea: returning to the foreground adopts only a newer, materially different server copy.
test("foreground adoption never discards a pending edit and never moves to an older revision", () => {
  check(fc.property(journal, serverCopy, (local, server) => {
    const adopted = adoptableServerProgress(local, server);
    assert.ok(adopted === null || adopted === server);
    const newer = progressTimestamp(server.updatedAt) > progressTimestamp(local.updatedAt);
    const moved = Math.abs(server.bookPositionSeconds - local.bookPositionSeconds) > 2;
    assert.equal(adopted === server, local.syncStatus !== "pending" && newer && moved);
  }));
  check(fc.property(fc.option(serverCopy, { nil: null }), (server) => {
    assert.equal(adoptableServerProgress(null, server), server);
  }));
});

// c2f98bcc: a forward tap must never lift the server's reset guard.
test("only a seek to the start or behind the server's position lifts the reset guard", () => {
  check(fc.property(
    real(60, 400_000),
    fc.option(real(0, 400_000), { nil: undefined }),
    (target, acknowledged) => {
      fc.pre(acknowledged === undefined || target >= acknowledged);
      assert.equal(shouldFlagIntentionalRegression(target, acknowledged), false);
    }
  ));
  check(fc.property(seconds, seconds, (target, acknowledged) => {
    fc.pre(target < acknowledged || target < 60);
    assert.equal(shouldFlagIntentionalRegression(target, acknowledged), true);
  }));
});

// c2f98bcc: only the element's own declared length can show that a stream was cut short.
test("a track is never called cut short without a finite length from the player", () => {
  check(fc.property(
    fc.double({ noNaN: false }),
    fc.constantFrom(null, undefined, Number.NaN, Number.POSITIVE_INFINITY, 0, -1),
    (currentTime, duration) => {
      assert.equal(endedShortOfTrack(currentTime, duration), false);
    }
  ));
  check(fc.property(real(1, 100_000), real(0, 1), (duration, fraction) => {
    const currentTime = duration * fraction;
    assert.equal(endedShortOfTrack(currentTime, duration), duration - currentTime > 60);
  }));
});

// e87ac9d8: only a copy at the very start that gives up real listening is treated as a failed restore.
test("a copy is suspected of being a lost restore only near the start and well behind the reference", () => {
  // Small positions and gaps, so both thresholds are crossed from each side.
  const near = real(0, 120);
  const gap = real(-100, 700);
  check(fc.property(near, gap, real(0, 5000), (local, ahead, further) => {
    const reference = local + ahead;
    const suspect = isSuspectProgressReset(progress({ bookPositionSeconds: local }), progress({ bookPositionSeconds: reference }));
    if (local >= 60 || reference - local <= 300) assert.equal(suspect, false);
    if (local < 60 && reference - local > 301) assert.equal(suspect, true);
    // More listening at stake never makes the same copy less suspect.
    if (suspect) {
      assert.ok(isSuspectProgressReset(
        progress({ bookPositionSeconds: local }), progress({ bookPositionSeconds: reference + further })
      ));
    }
  }));
});
