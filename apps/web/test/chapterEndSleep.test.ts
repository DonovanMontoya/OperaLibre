import assert from "node:assert/strict";
import test from "node:test";
import { loadHook } from "./hookHarness.ts";
import * as chapters from "../src/chapters.ts";
import type { Chapter } from "../src/types.ts";

/**
 * A book playing with the "End of chapter" timer set. `report` is a clock
 * update the player has drawn, and `end` the pause and end a file closes with,
 * whose own last clock reading comes along with that pause.
 */
function listening(starts: number[], bookSeconds: number, from: number, fileEnd: number | null = null) {
  // Every save replaces the book, and its chapters with it.
  const segments = () => chapters.buildChapterSegments(starts.map((startSeconds, index): Chapter => ({
    id: `chapter ${index + 1}`, title: "", trackId: "", trackIndex: 0, startSeconds, endSeconds: null, source: "test"
  })), bookSeconds);
  const slots: Array<{ current: unknown }> = [];
  const lastDeps: unknown[][] = [];
  let slot = 0;
  let effect = 0;
  const seeks = new Map<string, number>();
  const player = { timer: true, playing: true, position: from, stops: 0, file: "file 1" };
  const useChapterEndSleep = loadHook("useSleepTimer", {
    react: {
      useRef: (value: unknown) => (slots[slot++] ??= { current: value }),
      useEffect: (run: () => void, deps: unknown[]) => {
        const last = lastDeps[effect];
        lastDeps[effect++] = deps;
        if (!last || deps.some((dep, index) => dep !== last[index])) run();
      }
    },
    "./chapters": chapters, "./appStorage": {}, "./sleepTimer": {}, "./nativeAudio": {}, "./native": {}, "./formatting": {},
    "./listeningEvents": { listeningEvents: { explainStop: () => {} } }
  }, "useChapterEndSleep");
  const audioRef = { current: fileEnd === null ? null : { duration: fileEnd, currentTime: from } };
  let clock: number | null = null;
  const intentionalSeekGenerationRef = { current: seeks };
  const pausePlaybackRef = { current: () => { player.stops += 1; player.playing = false; } };
  const setSleepAtChapterEnd = () => { player.timer = false; };
  const draw = () => {
    if (audioRef.current) audioRef.current.currentTime = clock ?? player.position;
    slot = 0;
    effect = 0;
    return useChapterEndSleep({
      timerSet: player.timer, trackId: player.file, audioRef, bookId: "book", bookPosition: player.position,
      chapterSegments: segments(), intentionalSeekGenerationRef, isPlaying: player.playing, pausePlaybackRef, setSleepAtChapterEnd
    });
  };
  let drawn = draw();
  return {
    player,
    /** Draws the player with these changes, and runs the effects of that. */
    change(changes: Partial<typeof player>) { Object.assign(player, changes); drawn = draw(); },
    /** The end as it is reported before anything newer has been drawn. */
    endUndrawn: (nextFileStart: number) => drawn.stopsAtFileEnd(nextFileStart),
    report(position: number) { player.position = position; draw(); },
    seek(position: number) { seeks.set("book", (seeks.get("book") ?? 0) + 1); player.position = position; draw(); },
    play() { player.playing = true; draw(); },
    /** A move made after `drawn` was drawn and before its effects ran. */
    seekBeforeEffects(position: number, drawnAt: number) {
      seeks.set("book", (seeks.get("book") ?? 0) + 1);
      clock = position;
      player.position = drawnAt;
      draw();
      clock = null;
      player.position = position;
      drawn = draw();
    },
    /** Whether the player stops at the end of the file. */
    end(position: number, nextFileStart: number) {
      player.position = position;
      player.playing = false;
      return draw().stopsAtFileEnd(nextFileStart);
    }
  };
}

for (const [name, starts, from, end, stops] of [
  ["a chapter that ends exactly with its file stops", [0, 180], 179.8, 180, true],
  ["and does when the file is a little longer than catalogued", [0, 180], 179.9, 180.2, true],
  ["and when it is shorter", [0, 180], 178.9, 179.1, true],
  ["a chapter that goes on in the next file plays on", [0, 300], 179.8, 180, false],
  ["a chapter that opens just before the file ends plays on when it was skipped into", [0, 179.8], 179.85, 180, false],
  ["a chapter that ends just before the file does stops, though no report fell in between", [0, 179.8], 179.75, 180, true],
  ["a chapter that ends just after the file's end is left to the clock", [0, 180.1], 179.9, 180, false],
  ["a chapter shorter than one report is not mistaken for the one heard", [0, 179.7, 180], 179.65, 180, true],
  ["the unmarked opening of a book ends where the first marker is", [180, 300], 179.8, 180, true]
] as const) {
  test(`at the end of a file ${name}`, () => {
    const f = listening([...starts], 540, 170);
    f.seek(from - 0.03);
    f.report(from);
    assert.equal(f.player.stops, 0);
    assert.equal(f.end(end, 180), stops);
  });
}

test("a chapter that ends just after the file does stops once the next file reaches it", () => {
  const f = listening([0, 180.1], 540, 179.9);
  assert.equal(f.end(180, 180), false);
  f.play();
  f.report(180.05);
  f.report(180.3);
  assert.equal(f.player.stops, 1);
});

test("a chapter that ends in the middle of a file stops there", () => {
  const f = listening([0, 180], 540, 179.8);
  f.report(180.05);
  assert.deepEqual([f.player.stops, f.player.timer], [1, false]);
});

test("a file whose end is reported after the timer stopped it does not play on", () => {
  const f = listening([0, 180], 540, 179.8);
  // The last clock update is drawn, and stops the player, before the end is reported.
  f.report(180);
  assert.deepEqual([f.player.stops, f.player.timer], [1, false]);
  assert.equal(f.end(180, 180), true);
});

test("Play after such a stop is not held back at the end of that file", () => {
  const f = listening([0, 179.8], 540, 179.75);
  f.report(179.85);
  assert.equal(f.player.stops, 1);
  f.report(179.85);
  f.play();
  assert.equal(f.end(180, 180), false);
});

test("the last clock of a timer already used up says nothing about a later file", () => {
  const f = listening([0, 180], 540, 100);
  f.player.timer = false;
  f.report(179.9);
  assert.equal(f.end(180, 180), false);
});

test("a chapter waited for by an earlier timer does not decide a later one", () => {
  const f = listening([0, 170], 540, 100);
  f.change({ timer: false });
  f.change({ playing: false });
  f.change({ position: 175 });
  f.change({ timer: true });
  // Play and the end of the file, both before the player is drawn playing.
  assert.equal(f.endUndrawn(180), false);
});

test("a seek made while paused is the chapter waited for", () => {
  const f = listening([0, 170], 540, 100);
  f.change({ playing: false });
  f.seek(175);
  assert.equal(f.endUndrawn(180), false);
});

test("a stop in one file does not hold back the end of another", () => {
  const f = listening([0, 180], 540, 179.8);
  f.report(180);
  assert.equal(f.endUndrawn(180), true);
  f.change({ file: "file 2", position: 359.9 });
  assert.equal(f.endUndrawn(360), false);
});

/** Stopped by the timer just before the end of the first file, whose end is still to be reported. */
function stoppedAtFileEnd() {
  const f = listening([0, 170], 540, 169.9);
  f.report(170.1);
  f.change({ playing: false });
  assert.deepEqual([f.player.stops, f.player.timer], [1, false]);
  return f;
}

test("a stop does not outlast a seek and a new timer", () => {
  const f = stoppedAtFileEnd();
  assert.equal(f.endUndrawn(180), true);
  f.seek(175);
  f.change({ timer: true });
  // Play and the end of the file, both before the player is drawn playing.
  assert.equal(f.endUndrawn(180), false);
});

test("a stop does not outlast a new timer, nor a seek by itself", () => {
  const again = stoppedAtFileEnd();
  again.change({ timer: true });
  assert.equal(again.endUndrawn(180), false);
  const moved = stoppedAtFileEnd();
  moved.seek(175);
  assert.equal(moved.endUndrawn(180), false);
});

for (const [name, starts, last] of [
  ["right at the end", [0, 180], 180],
  ["a hair before the end", [0, 179.9], 179.95]
] as const) {
  test(`a chapter found over ${name} of its file is left for that end to stop`, () => {
    const f = listening([...starts], 540, 179.7, 180);
    f.report(last);
    // Pausing here could keep the end from ever being reported.
    assert.deepEqual([f.player.stops, f.player.timer], [0, true]);
    assert.equal(f.end(180, 180), true);
  });
}

test("a chapter that ends well before its file is still stopped where it ends", () => {
  const f = listening([0, 170], 540, 169.9, 180);
  f.report(170.1);
  assert.deepEqual([f.player.stops, f.player.timer], [1, false]);
});

test("a chapter skipped into just before the end of a file is the one waited for", () => {
  const f = listening([0, 179.8], 540, 2, 180);
  f.seekBeforeEffects(179.8, 2.5);
  assert.equal(f.end(180, 180), false);
});
