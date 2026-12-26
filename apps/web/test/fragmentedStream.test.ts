import assert from "node:assert/strict";
import test from "node:test";
import {
  browserPlaysFragmentedStreams,
  FRAGMENTED_STREAM_MIN_SECONDS,
  fragmentedStreamPath,
  trackSuitsFragmentedStream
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
