import assert from "node:assert/strict";
import { test } from "node:test";
import { downloadWebBook } from "../src/offlineDownload.ts";
import type { Book, CompanionFile, Track } from "../src/types";

const book = {
  tracks: [{ id: "t1", title: "Track one", streamUrl: "/audio" } as Track],
  coverArtUrl: "/cover",
  companions: [{ id: "epub", url: "/book.epub" } as CompanionFile],
  syncFile: null
} satisfies Pick<Book, "tracks" | "coverArtUrl" | "companions" | "syncFile">;

test("cover failures keep downloaded audio and continue to companions", async (t) => {
  for (const failure of ["network", "body", "storage", "http"]) {
    const stored = new Map<string, Blob>();
    t.mock.method(globalThis, "fetch", async (url: string) => {
      if (url === "/cover") {
        if (failure === "network") throw new TypeError("disconnected");
        if (failure === "http") return new Response(null, { status: 404 });
        if (failure === "body") return new Response(new ReadableStream({
          start(controller) { controller.error(new TypeError("truncated cover")); }
        }));
      }
      return new Response(url);
    });
    await downloadWebBook(book, (url) => url, async (key, blob) => {
      if (key === "cover" && failure === "storage") throw new Error("quota exceeded");
      stored.set(key, blob);
    }, async (key) => { stored.delete(key); }, () => {});
    assert.equal(await stored.get("track:t1")?.text(), "/audio", failure);
    assert.equal(await stored.get("companion:epub")?.text(), "/book.epub", failure);
    assert.ok(!stored.has("cover"));
    t.mock.restoreAll();
  }
});

test("cancelling while the final track is being stored rolls it back", async (t) => {
  const controller = new AbortController();
  const stored = new Map<string, Blob>();
  t.mock.method(globalThis, "fetch", async () => new Response("audio"));
  await assert.rejects(downloadWebBook(
    { ...book, coverArtUrl: null, companions: [] }, (url) => url,
    async (key, blob) => { stored.set(key, blob); controller.abort(); },
    async (key) => { stored.delete(key); }, () => {}, controller.signal
  ), { name: "AbortError" });
  assert.equal(stored.size, 0);
});

test("cancelling during an optional cover still removes this attempt's audio", async (t) => {
  const controller = new AbortController();
  const stored = new Map<string, Blob>();
  t.mock.method(globalThis, "fetch", async (url: string) => {
    if (url === "/cover") { controller.abort(); controller.signal.throwIfAborted(); }
    return new Response(url);
  });
  await assert.rejects(downloadWebBook(book, (url) => url,
    async (key, blob) => { stored.set(key, blob); },
    async (key) => { stored.delete(key); }, () => {}, controller.signal
  ), { name: "AbortError" });
  assert.equal(stored.size, 0);
});

const twoTracks = {
  ...book, coverArtUrl: null, companions: [],
  tracks: [...book.tracks, { ...book.tracks[0], id: "t2", streamUrl: "/second" }]
};
const storeIn = (stored: Map<string, Blob>) => [
  async (key: string, blob: Blob) => { stored.set(key, blob); },
  async (key: string) => { stored.delete(key); }
] as const;

test("a dropped connection keeps the stored tracks and the next attempt resumes after them", async (t) => {
  const stored = new Map<string, Blob>();
  const [save, remove] = storeIn(stored);
  const requested: string[] = [];
  let reachable = false;
  t.mock.method(globalThis, "fetch", async (url: string) => {
    requested.push(url);
    if (url === "/second" && !reachable) throw new TypeError("Load failed");
    return new Response(url);
  });
  const exists = async (key: string) => stored.has(key);
  await assert.rejects(downloadWebBook(twoTracks, (url) => url, save, remove, () => {}, undefined, exists), /Load failed/);
  assert.deepEqual([...stored.keys()], ["track:t1"], "the finished track stays; the failed one was never stored");

  reachable = true;
  requested.length = 0;
  const progress: number[] = [];
  await downloadWebBook(twoTracks, (url) => url, save, remove, (done) => progress.push(done), undefined, exists);
  assert.deepEqual(requested, ["/second"], "only the missing track is fetched again");
  assert.deepEqual(progress, [1, 2]);
  assert.equal(await stored.get("track:t2")?.text(), "/second");
});

test("an HTTP failure on a required track keeps the tracks before it", async (t) => {
  const stored = new Map<string, Blob>();
  const [save, remove] = storeIn(stored);
  t.mock.method(globalThis, "fetch", async (url: string) =>
    url === "/audio" ? new Response("audio") : new Response(null, { status: 503 }));
  await assert.rejects(downloadWebBook(twoTracks, (url) => url, save, remove, () => {}), /503/);
  assert.deepEqual([...stored.keys()], ["track:t1"]);
});

test("cancelling a resumed download also removes the tracks earlier attempts left", async (t) => {
  const controller = new AbortController();
  const stored = new Map<string, Blob>([["track:t1", new Blob(["kept from a dropped attempt"])]]);
  const [save, remove] = storeIn(stored);
  t.mock.method(globalThis, "fetch", async () => { controller.abort(); return controller.signal.throwIfAborted() as never; });
  await assert.rejects(downloadWebBook(twoTracks, (url) => url, save, remove, () => {}, controller.signal,
    async (key) => stored.has(key)), { name: "AbortError" });
  assert.equal(stored.size, 0);
});

test("storage refusing a track removes the unfinished book's audio", async (t) => {
  const stored = new Map<string, Blob>([["track:t1", new Blob(["kept from a dropped attempt"])]]);
  t.mock.method(globalThis, "fetch", async (url: string) => new Response(url));
  await assert.rejects(downloadWebBook(twoTracks, (url) => url,
    async () => { throw new Error("quota exceeded"); },
    async (key) => { stored.delete(key); }, () => {}, undefined, async (key) => stored.has(key)), /quota/);
  assert.equal(stored.size, 0);
});

test("cancelling a download of extras never removes a book's complete audio", async (t) => {
  const controller = new AbortController();
  const stored = new Map<string, Blob>([["track:t1", new Blob(["a"])], ["track:t2", new Blob(["b"])]]);
  const [save, remove] = storeIn(stored);
  t.mock.method(globalThis, "fetch", async () => { controller.abort(); return controller.signal.throwIfAborted() as never; });
  await assert.rejects(downloadWebBook({ ...twoTracks, coverArtUrl: "/cover" }, (url) => url, save, remove, () => {},
    controller.signal, async (key) => stored.has(key)), { name: "AbortError" });
  assert.deepEqual([...stored.keys()], ["track:t1", "track:t2"]);
});

test("replacement covers use revision-specific storage while downloaded audio keeps its key", async (t) => {
  const stored = new Map<string, Blob>([["cover", new Blob(["old cover"])]]);
  t.mock.method(globalThis, "fetch", async (url: string) => new Response(url));
  await downloadWebBook({ ...book, coverArtUrl: "/cover?v=replacement" }, (url) => url,
    async (key, blob) => { stored.set(key, blob); },
    async (key) => { stored.delete(key); }, () => {});
  assert.equal(await stored.get("track:t1")?.text(), "/audio");
  assert.equal(await stored.get("cover:replacement")?.text(), "/cover?v=replacement");
  assert.equal(await stored.get("cover")?.text(), "/cover?v=replacement");
});


test("a failed cover update keeps the last successful cover for offline use", async (t) => {
  const stored = new Map<string, Blob>([["cover", new Blob(["last downloaded cover"])]]);
  t.mock.method(globalThis, "fetch", async (url: string) => url.startsWith("/cover")
    ? new Response(null, { status: 503 }) : new Response(url));
  await downloadWebBook({ ...book, coverArtUrl: "/cover?v=unavailable" }, (url) => url,
    async (key, blob) => { stored.set(key, blob); },
    async (key) => { stored.delete(key); }, () => {});
  assert.equal(await stored.get("cover")?.text(), "last downloaded cover");
  assert.equal(await stored.get("track:t1")?.text(), "/audio");
});

/** `fetch` marks an answer from the page's own origin "basic" and one from another "cors". */
const answer = (body: string, type: ResponseType, headers: Record<string, string>) =>
  Object.defineProperty(new Response(body, { headers }), "type", { value: type });

test("a file that arrives short is not stored, and the next attempt fetches it again", async (t) => {
  const stored = new Map<string, Blob>();
  const [save, remove] = storeIn(stored);
  let cut = true;
  // WebKit on Linux resolves with what had arrived when the connection closed.
  t.mock.method(globalThis, "fetch", async (url: string) => answer(
    url !== "/audio" && cut ? url.slice(0, 3) : url, "basic", { "Content-Length": String(url.length) }
  ));
  const exists = async (key: string) => stored.has(key);
  const download = (from: Parameters<typeof downloadWebBook>[0]) =>
    downloadWebBook(from, (url) => url, save, remove, () => {}, undefined, exists);
  await assert.rejects(download(twoTracks), TypeError);
  assert.deepEqual([...stored.keys()], ["track:t1"]);
  await download(book);
  assert.deepEqual([...stored.keys()], ["track:t1"], "a short cover or ebook stays missing");

  cut = false;
  await download(twoTracks);
  assert.equal(await stored.get("track:t2")?.text(), "/second");
});

test("a length that cannot be compared does not fail a download", async (t) => {
  const answers: [ResponseType, Record<string, string>][] = [
    // Compressed on the way to a size above the file's own, as a tiny picture is.
    ["basic", { "Content-Length": "900", "Content-Encoding": "gzip" }],
    // The same from another origin, where the browser hides the encoding.
    ["cors", { "Content-Length": "900" }],
    ["basic", {}],
    ...["1", "", "-5", "1e3", "0x10", "900, 900"].map((length): [ResponseType, Record<string, string>] =>
      ["basic", { "Content-Length": length }])
  ];
  for (const [type, headers] of answers) {
    const stored = new Map<string, Blob>();
    t.mock.method(globalThis, "fetch", async (url: string) => answer(url, type, headers));
    await downloadWebBook(twoTracks, (url) => url, ...storeIn(stored), () => {});
    assert.equal(stored.size, 2, `${type} ${JSON.stringify(headers)}`);
    t.mock.restoreAll();
  }
});
