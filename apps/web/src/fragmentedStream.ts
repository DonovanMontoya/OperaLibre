import type { Track } from "./types";

/**
 * An ordinary M4B lists every packet in the file up front, and the browser
 * downloads that whole list before the first sound. The list grows with the
 * length of the file: over a slow connection two hours cost about seven
 * seconds. Shorter waits are not worth a second way of playing a track.
 */
export const FRAGMENTED_STREAM_MIN_SECONDS = 2 * 60 * 60;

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

export function isFragmentedStream(source: string): boolean {
  return /[?&]fragmented=1\b/.test(source);
}

type MediaClock = Pick<HTMLAudioElement, "currentTime" | "duration" | "ended" | "paused" | "seeking" | "src">;
type ListeningPlace = { position: number; playing: boolean };

/** Play on an element that had ended goes back to 0; it may run on a little before anyone looks. */
const RESTART_WINDOW_SECONDS = 5;
/** Media clocks report several times a second, so an honest end is never this far from the last report. */
const END_REPORT_GAP_SECONDS = 5;

/** Each element's place: where the app last sent it, or the last clock worth believing. */
const listeningPlaces = new WeakMap<MediaClock, ListeningPlace>();

/** Record a move the listener or the app asked for. Every such seek must pass through here. */
export function placeAskedFor(audio: MediaClock, position: number) {
  listeningPlaces.set(audio, { position, playing: !audio.paused });
}

/**
 * Chromium takes a fragment it cannot read for the end of the track, often
 * without any error or `ended` event. The clock then stands at the full length,
 * or the next play() starts the track over from 0. Neither is a place the
 * listener chose or reached. Returns the place they were at, or null when the
 * clock can be believed. Only fragmented streams are judged.
 */
export function lostListeningPlace(audio: MediaClock): ListeningPlace | null {
  const place = listeningPlaces.get(audio);
  if (!place || !isFragmentedStream(audio.src)) return null;
  const clock = audio.currentTime;
  // Playing again after the real end does start over.
  const restarted = clock < RESTART_WINDOW_SECONDS && place.position - clock > 1 && !(place.position >= audio.duration);
  const cutShort = !audio.seeking && (audio.ended || clock >= audio.duration)
    && audio.duration - place.position > END_REPORT_GAP_SECONDS;
  return restarted || cutShort ? place : null;
}

/**
 * Play on a track that stands at its very end starts it over. An element does
 * that by itself, except that Chromium does not count a paused fragmented track
 * moved there as ended, and would finish it instead. Over a slow connection the
 * move can still be on its way when Play is pressed; it counts all the same.
 */
export function playStartsOver(audio: MediaClock): boolean {
  // A clock that damage threw to the end is no place to start over from.
  return isFragmentedStream(audio.src) && audio.paused && audio.currentTime >= audio.duration && !lostListeningPlace(audio);
}

/** The position to show and save: the clock, unless it has lost the listener's place. */
export function trustedMediaClock(audio: MediaClock): number {
  return lostListeningPlace(audio)?.position ?? audio.currentTime;
}
