// Made-up books with real sound, and a server that keeps their places, for the scripts that compare the player.
import { USER, server, book } from "./shelf_books.mjs";
const RATE = 4000, made = new Map();
// A quiet tone of this many seconds, as a WAV file. `cut` ends the file early although it says that it goes on.
export function wav(seconds, cut = seconds) { const key = `${seconds}/${cut}`; if (made.has(key)) return made.get(key); const n = Math.round(seconds * RATE), h = Buffer.alloc(44), d = Buffer.alloc(Math.round(cut * RATE)); h.write("RIFF", 0); h.writeUInt32LE(36 + n, 4); h.write("WAVEfmt ", 8); h.writeUInt32LE(16, 16); h.writeUInt16LE(1, 20); h.writeUInt16LE(1, 22); h.writeUInt32LE(RATE, 24); h.writeUInt32LE(RATE, 28); h.writeUInt16LE(1, 32); h.writeUInt16LE(8, 34); h.write("data", 36); h.writeUInt32LE(n, 40); for (let i = 0; i < d.length; i++) d[i] = 128 + Math.round(3 * Math.sin(i / 6)); const all = Buffer.concat([h, d]); made.set(key, all); return all; }
// `tracks` are their lengths, `marks` where the chapters begin.
export function heardBook(id, tracks, marks = [], more = {}) {
  const all = tracks.reduce((a, b) => a + b, 0), start = k => tracks.slice(0, k).reduce((a, b) => a + b, 0), at = s => { let k = 0; while (k + 1 < tracks.length && start(k + 1) <= s) k++; return k; };
  return book(1, { id, title: `Book ${id}`, author: "Ann Author", narrator: "Nora Bell", durationSeconds: all, trackCount: tracks.length, coverArtUrl: null, tags: [], readingFile: null, syncFile: null, publishedDate: "2001-02-03", chapters: marks.map((s, k) => ({ id: `${id}-c${k}`, title: `Part ${k + 1} of ${id}`, trackId: `${id}-t${at(s)}`, trackIndex: at(s), startSeconds: s, endSeconds: null, source: "embedded" })), tracks: tracks.map((s, k) => ({ id: `${id}-t${k}`, title: `File ${k + 1}`, fileName: `${k}.wav`, index: k, durationSeconds: s, streamUrl: `/api/tracks/${id}-t${k}/stream` })), progress: null, ...more });
}
export const under = (seconds, all, updatedAt = "2025-01-02T03:04:05.000Z") => ({ status: "inProgress", bookPositionSeconds: seconds, durationSeconds: all, remainingSeconds: all - seconds, percentComplete: seconds / all * 100, updatedAt });
export const place = (id, track, seconds, clock, updatedAt = "2025-01-02T03:04:05.000Z", more = {}) => ({ bookId: id, trackId: `${id}-t${track}`, positionSeconds: seconds, bookPositionSeconds: clock, durationSeconds: null, updatedAt, ...more });
// What such a server answers. It keeps what it is told unless that builds on an older place, as the real one does in the main.
export function player(books, places = {}, more = {}) {
  const kept = { ...places }, api = { ...server(books), "POST /api/me/listening-events": [204, ""] }; let tick = 0;
  for (const b of books) {
    api[`GET /api/books/${b.id}/progress`] = () => [200, kept[b.id] ?? null];
    api[`PUT /api/books/${b.id}/progress`] = ({ body }) => {
      const now = kept[b.id], fresh = !now || body.baseUpdatedAt === undefined || body.baseUpdatedAt === now.updatedAt || body.intentionalSeek;
      if (!fresh) return [200, { ...now, accepted: false }];
      const { trackId, positionSeconds, bookPositionSeconds, durationSeconds, recording } = body; kept[b.id] = { bookId: b.id, trackId, positionSeconds, bookPositionSeconds, durationSeconds, updatedAt: new Date(Date.now() + ++tick).toISOString(), ...(recording && { recording }) };
      return [200, { ...kept[b.id], accepted: true }];
    };
    api[`PUT /api/books/${b.id}/completion`] = ({ body }) => { const at = body.bookPositionSeconds ?? kept[b.id]?.bookPositionSeconds ?? 0; return [200, { ...under(at, b.durationSeconds, new Date().toISOString()), status: body.finished ? "finished" : at > 0 ? "inProgress" : "notStarted", finishedOverride: body.finished }]; };
    b.tracks.forEach(t => { api[`GET /api/tracks/${t.id}/stream`] = () => [200, wav(t.durationSeconds), { "content-type": "audio/wav" }]; });
    // Another device moves the place.
    api[`GET /api/elsewhere/${b.id}`] = ({ url }) => { const q = new URL(url, "http://x").searchParams; kept[b.id] = place(b.id, +q.get("track"), +q.get("at"), +q.get("clock"), new Date(Date.now() + 1000).toISOString()); return [200, kept[b.id]]; };
  }
  return { ...api, ...(typeof more === "function" ? more(kept, api) : more) };
}
export { USER };
