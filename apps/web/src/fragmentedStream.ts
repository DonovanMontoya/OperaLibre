import type { Track } from "./types";

/**
 * An ordinary M4B lists every packet in the file up front, and the browser
 * downloads that whole list before the first sound. The list grows with the
 * length of the file, so shorter tracks have too little of it to be worth a
 * second way of playing them.
 */
export const FRAGMENTED_STREAM_MIN_SECONDS = 30 * 60;

/**
 * Only desktop Chromium has been checked to keep every position and sample
 * exact. Safari and WebKit are known to read the whole file first instead, and
 * Android Chromium decodes through the phone's own codecs. Android tablets call
 * themselves desktop Linux, so Linux with a touch screen is left out as well.
 */
export function browserPlaysFragmentedStreams(
  { userAgent = "", maxTouchPoints = 0 }: Partial<Pick<Navigator, "userAgent" | "maxTouchPoints">> = globalThis.navigator ?? {}
): boolean {
  return /(?:Chrome|Chromium)\//.test(userAgent) && !/Android|Mobile/.test(userAgent)
    && !(userAgent.includes("Linux") && maxTouchPoints > 0);
}

export function trackSuitsFragmentedStream(track: Pick<Track, "fileName" | "durationSeconds">): boolean {
  return /\.(?:m4b|m4a|mp4)$/i.test(track.fileName) && (track.durationSeconds ?? 0) >= FRAGMENTED_STREAM_MIN_SECONDS;
}

/** The server sends the stored file for anything it cannot fragment, and so does an older server. */
export function fragmentedStreamPath(streamPath: string): string {
  return `${streamPath}${streamPath.includes("?") ? "&" : "?"}fragmented=1`;
}
