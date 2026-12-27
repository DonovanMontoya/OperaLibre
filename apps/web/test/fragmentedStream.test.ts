import assert from "node:assert/strict";
import test from "node:test";
import {
  browserPlaysFragmentedStreams,
  FRAGMENTED_STREAM_MIN_SECONDS,
  fragmentedStreamPath,
  lostListeningPlace,
  placeAskedFor,
  placeReached,
  playStartsOver,
  trackSuitsFragmentedStream,
  trustedMediaClock
} from "../src/fragmentedStream.ts";

const WEBKIT = "AppleWebKit/537.36 (KHTML, like Gecko)";

test("only desktop Chromium asks for fragmented streams", () => {
  for (const [agent, expected] of [
    [`Mozilla/5.0 (X11; Linux x86_64) ${WEBKIT} Chrome/150.0.0.0 Safari/537.36`, true],
    [`Mozilla/5.0 (Windows NT 10.0; Win64; x64) ${WEBKIT} Chrome/150.0.0.0 Safari/537.36 Edg/150.0.0.0`, true],
    [`Mozilla/5.0 (Linux; Android 10; K) ${WEBKIT} Chrome/150.0.0.0 Mobile Safari/537.36`, false],
    [`Mozilla/5.0 (Linux; Android 10; K) ${WEBKIT} Chrome/150.0.0.0 Safari/537.36`, false],
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.0 Safari/605.1.15", false],
    ["Mozilla/5.0 (iPhone; CPU iPhone OS 27_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/150.0.0.0 Mobile/15E148 Safari/604.1", false],
    ["Mozilla/5.0 (X11; Linux x86_64; rv:150.0) Gecko/20100101 Firefox/150.0", false],
    ["", false]
  ] as const) assert.equal(browserPlaysFragmentedStreams({ userAgent: agent }), expected, agent);
  const linux = `Mozilla/5.0 (X11; Linux x86_64) ${WEBKIT} Chrome/150.0.0.0 Safari/537.36`;
  assert.equal(browserPlaysFragmentedStreams({ userAgent: linux, maxTouchPoints: 5 }), false, "an Android tablet");
});

test("long MPEG-4 tracks are worth a fragmented stream", () => {
  const long = FRAGMENTED_STREAM_MIN_SECONDS;
  for (const [fileName, durationSeconds, expected] of [
    ["Book.m4b", long, true], ["Book.M4A", long, true], ["Book.mp4", long, true],
    ["Book.m4b", long - 1, false], ["Book.m4b", null, false],
    ["Book.mp3", long, false], ["Book.m4b.flac", long, false]
  ] as const) assert.equal(trackSuitsFragmentedStream({ fileName, durationSeconds }), expected, fileName);
});

test("the request keeps any query the path already has", () => {
  assert.equal(fragmentedStreamPath("/a/stream"), "/a/stream?fragmented=1");
  assert.equal(fragmentedStreamPath("/a/stream?x=1"), "/a/stream?x=1&fragmented=1");
});

function element(currentTime: number, overrides = {}) {
  return { currentTime, duration: 2400, ended: false, paused: true, playbackRate: 1, readyState: 4, seeking: false, src: "http://host/stream?token=t&fragmented=1", ...overrides };
}

test("a clock that returns to 0 by itself keeps the listener's place", () => {
  const audio = element(2000);
  placeAskedFor(audio, 2000);
  Object.assign(audio, { currentTime: 0, paused: false, seeking: true });
  assert.deepEqual(lostListeningPlace(audio), { position: 2000, playing: false });
  assert.equal(trustedMediaClock(audio), 2000);
  // Read late, after the restarted track has already run a little.
  Object.assign(audio, { currentTime: 3, seeking: false });
  assert.equal(trustedMediaClock(audio), 2000);
  // Before the element knows its length, too.
  Object.assign(audio, { currentTime: 0, duration: NaN });
  assert.equal(trustedMediaClock(audio), 2000);
});

test("a start the listener asked for is believed", () => {
  const asked = element(0);
  placeAskedFor(asked, 0);
  assert.equal(lostListeningPlace(asked), null, "a seek to 0");
  assert.equal(lostListeningPlace(element(0)), null, "a track never opened");
  const finished = element(2400);
  placeAskedFor(finished, 2400);
  finished.currentTime = 0;
  assert.equal(lostListeningPlace(finished), null, "a finished track played again");
  const rewound = element(1500);
  placeAskedFor(rewound, 2000);
  assert.equal(lostListeningPlace(rewound), null, "a rewind made outside the app");
});

test("the end is believed only when the clock was already near it", () => {
  for (const [place, lost] of [[600, true], [2370, true], [2399.6, false], [2400, false]] as const) {
    const audio = element(2400);
    placeAskedFor(audio, place);
    assert.equal(lostListeningPlace(audio) !== null, lost, String(place));
    assert.equal(lostListeningPlace({ ...audio }), null, "another element has no place yet");
  }
  const paused = element(2000, { ended: true });
  placeAskedFor(paused, 2000);
  assert.deepEqual(lostListeningPlace(paused), { position: 2000, playing: false }, "an end reported at the sought place");
  const seeking = element(2400, { seeking: true });
  placeAskedFor(seeking, 600);
  assert.equal(lostListeningPlace(seeking), null, "a seek to the end still in flight");
});

/** An element playing at `place`, last heard from at 1000 ms. */
function heardPlayingAt(place: number, overrides = {}) {
  const audio = element(place - 0.25, { paused: false, ...overrides });
  placeReached(audio, 750);
  audio.currentTime = place;
  placeReached(audio, 1000);
  return audio;
}
const reachEnd = (audio: ReturnType<typeof element>) => Object.assign(audio, { currentTime: audio.duration, ended: true, paused: true });

test("an end heard of late is believed when playback had time to get there", () => {
  for (const [place, playbackRate, seconds] of [[2380, 1, 20], [2340, 3, 20], [2385, 0.75, 20], [600, 2, 900]] as const) {
    const audio = reachEnd(heardPlayingAt(place, { playbackRate }));
    const now = 1000 + seconds * 1000;
    assert.equal(lostListeningPlace(audio, now), null, `${place} at ${playbackRate}x`);
    placeReached(audio, now);
    assert.equal(lostListeningPlace(audio, now + 60_000), null, "the events that follow");
  }
});

test("an end that came too soon for the time and speed played is not believed", () => {
  for (const [place, playbackRate, seconds] of [[600, 1, 0.25], [600, 3, 20], [2380, 1, 10], [2340, 2, 20], [2380, 0.5, 20]] as const) {
    const audio = reachEnd(heardPlayingAt(place, { playbackRate }));
    assert.deepEqual(lostListeningPlace(audio, 1000 + seconds * 1000), { position: place, playing: true }, `${place} at ${playbackRate}x`);
  }
});

test("a new speed counts only from when it was set", () => {
  const audio = heardPlayingAt(2300);
  Object.assign(audio, { currentTime: 2310, playbackRate: 3 });
  placeReached(audio, 11_000);
  reachEnd(audio);
  assert.notEqual(lostListeningPlace(audio, 21_000), null);
  assert.equal(lostListeningPlace(audio, 41_000), null);
});

test("time in which nothing played does not make a false end believable", () => {
  const hour = 3_600_000;
  const paused = heardPlayingAt(2300);
  paused.paused = true;
  placeReached(paused, 1000);
  Object.assign(paused, { currentTime: 2400 });
  assert.deepEqual(lostListeningPlace(paused, hour), { position: 2300, playing: false }, "while paused");
  Object.assign(paused, { currentTime: 2300, paused: false });
  placeReached(paused, hour);
  paused.currentTime = 2300.25;
  placeReached(paused, hour + 250);
  assert.deepEqual(lostListeningPlace(reachEnd(paused), hour + 1000), { position: 2300.25, playing: true }, "after resuming");

  const waiting = heardPlayingAt(2300);
  Object.assign(waiting, { currentTime: 2300.2, readyState: 2 });
  placeReached(waiting, 1200);
  assert.notEqual(lostListeningPlace(reachEnd(waiting), hour), null, "waiting for data");

  const sought = heardPlayingAt(600);
  Object.assign(sought, { currentTime: 2380, seeking: true });
  placeAskedFor(sought, 2380);
  placeReached(sought, 1100);
  sought.seeking = false;
  placeReached(sought, 1200);
  assert.notEqual(lostListeningPlace(reachEnd(sought), hour), null, "a seek that never played on");
});

test("the stored file's clock is never questioned", () => {
  const audio = element(0, { src: "http://host/stream?token=t" });
  placeAskedFor(audio, 2000);
  assert.equal(trustedMediaClock(audio), 0);
});

test("Play starts over only from a paused fragmented track at its very end", () => {
  assert.equal(playStartsOver(element(2400)), true);
  assert.equal(playStartsOver(element(2399.9)), false);
  assert.equal(playStartsOver(element(2400, { paused: false })), false);
  assert.equal(playStartsOver(element(2400, { seeking: true })), true, "a move to the end still on its way");
  assert.equal(playStartsOver(element(2400, { src: "http://host/stream" })), false);
  const thrown = element(2400);
  placeAskedFor(thrown, 2000);
  assert.equal(playStartsOver(thrown), false, "damage threw the clock to the end");
  placeAskedFor(thrown, 2400);
  assert.equal(playStartsOver(thrown), true, "the listener went to the end");
});
