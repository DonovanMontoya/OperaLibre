import assert from "node:assert/strict";
import test from "node:test";
import { displayCoverPath } from "../src/bookCover.ts";
import type { Book } from "../src/types.ts";
import { stubGlobal } from "./globalStub.ts";
import { loadHook } from "./hookHarness.ts";
import { library } from "./performance/fixtures.ts";

type Artwork = { src: string; sizes: string; type: string };

/** Renders the hook for one book and returns the artwork the system was handed, in order. */
async function artworkFor(changes: Partial<Book>, { native = false, nativeAudio = false, saved = null }: {
  native?: boolean; nativeAudio?: boolean; saved?: string | null;
} = {}) {
  const book: Book = { ...library(1)[0], ...changes };
  const slots: { dependencies: unknown[]; cleanup: unknown }[] = [];
  let artworkUrl: string | null = null;
  let index = 0;
  const shown: (Artwork | null)[] = [];
  const hook = loadHook("useNowPlaying", {
    react: {
      useState: () => [artworkUrl, (next: string | null) => { artworkUrl = next; }],
      useEffect(effect: () => unknown, dependencies: unknown[]) {
        const slot = index++;
        const previous = slots[slot];
        if (previous && dependencies.every((value, at) => value === previous.dependencies[at])) return;
        if (typeof previous?.cleanup === "function") previous.cleanup();
        slots[slot] = { dependencies, cleanup: effect() };
      }
    },
    "./api": { mediaUrl: (path: string) => `https://books.example${path}${path.includes("?") ? "&" : "?"}token=t` },
    "./bookCover": { displayCoverPath },
    "./offline": { getOfflineCoverUrl: async () => saved },
    "./formatting": { errorMessage: String, trackOffsetSeconds: () => 0 },
    "./nativeAudio": {
      updateNativeAudioNowPlaying: async (info: { artworkUrl?: string }) => {
        shown.push(info.artworkUrl ? { src: info.artworkUrl, sizes: "", type: "" } : null);
      }
    }
  });
  const mediaSession = {
    set metadata(value: { artwork?: Artwork[] }) { shown.push(value.artwork?.[0] ?? null); }
  };
  const restore = [
    stubGlobal("navigator", { mediaSession }),
    stubGlobal("MediaMetadata", class { constructor(init: object) { Object.assign(this, init); } })
  ];
  try {
    for (let pass = 0; pass < 3; pass++) {
      index = 0;
      Reflect.apply(hook, undefined, [{
        activeChapter: null, activeTrackIndex: 0, chapterSegments: [], currentTrack: book.tracks[0],
        currentTrackChapterKey: "", currentTrackKey: book.tracks[0].id, native, nativeAudio,
        playbackBook: book, playbackBookKey: book.id, setPlaybackError: assert.fail
      }]);
      await new Promise(resolve => setImmediate(resolve));
    }
  } finally {
    restore.forEach(undo => undo());
  }
  return shown.filter(artwork => artwork !== null);
}

const server = { coverArtUrl: "/api/books/one/cover?v=abc", coverArtContentType: "image/png" };
const displayUrl = "https://books.example/api/books/one/cover?v=abc&size=display&token=t";

test("the browser's lock screen asks for the display cover, never the original", async () => {
  assert.deepEqual(await artworkFor(server), [{ src: displayUrl, sizes: "512x512", type: "image/jpeg" }]);
});

test("the apps ask for the display cover until a saved copy is found", async () => {
  for (const nativeAudio of [true, false]) {
    const online = await artworkFor(server, { native: true, nativeAudio });
    assert.deepEqual(online.map(artwork => artwork.src), [displayUrl]);
    const offline = await artworkFor(server, { native: true, nativeAudio, saved: "file:///cover-abc.png" });
    assert.equal(offline.at(-1)?.src, "file:///cover-abc.png");
    assert.ok(offline.every(artwork => artwork.src === displayUrl || artwork.src === "file:///cover-abc.png"));
    // A downloaded original keeps the type the server gave it.
    if (!nativeAudio) assert.equal(offline.at(-1)?.type, "image/png");
  }
});

test("a book that only lives on the device keeps its own cover", async () => {
  const shown = await artworkFor({ coverArtUrl: null, localCoverPath: "device/cover.jpg", source: "device" },
    { native: true, nativeAudio: true, saved: "file:///device/cover.jpg" });
  assert.deepEqual(shown.map(artwork => artwork.src), ["file:///device/cover.jpg"]);
});

test("covers from other servers and the demo keep their address and type", async () => {
  for (const [path, type] of [["/Items/one/Images/Primary?fillHeight=600", "image/jpeg"], ["/demo/alice/cover.svg", "image/svg+xml"]]) {
    const [artwork] = await artworkFor({ coverArtUrl: path, coverArtContentType: type });
    assert.ok(artwork.src.startsWith(`https://books.example${path}`));
    assert.ok(!artwork.src.includes("size="));
    assert.equal(artwork.type, type);
  }
});
