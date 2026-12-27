import assert from "node:assert/strict";
import { test } from "node:test";
import { mockSourceImports } from "./sourceMocks.mjs";
import { library } from "./performance/fixtures.ts";
import { SHELF_COVER_MAX_BYTES, SHELF_COVER_MAX_FILES, shelfCoverEvictions } from "../src/shelfCoverBudget.ts";
import type { Book } from "../src/types.ts";

type Entry = { type: "directory" | "file"; size: number; mtime: number };
type Fault = "error" | "late error" | "empty" | "bare names" | null;

/** App storage as the native plugin shows it. */
class Disk {
  entries = new Map<string, Entry>();
  calls: string[] = [];
  /** Decides, per call, whether it goes wrong. */
  fault: (call: string, path: string) => Fault = () => null;

  put(path: string, size = 5, mtime = 0) {
    const parts = path.split("/");
    for (let i = 1; i < parts.length; i++) {
      const parent = parts.slice(0, i).join("/");
      if (!this.entries.has(parent)) this.entries.set(parent, { type: "directory", size: 0, mtime: 0 });
    }
    this.entries.set(path, { type: "file", size, mtime });
  }
  missing(): never { throw Object.assign(new Error("does not exist"), { code: "OS-PLUG-FILE-0008" }); }
  start(call: string, path: string) {
    this.calls.push(`${call} ${path}`);
    const fault = this.fault(call, path);
    if (fault === "error") throw new Error("I/O error");
    return fault;
  }
  stat(path: string) {
    this.start("stat", path);
    return { ...this.entries.get(path) ?? this.missing(), uri: `file://${path}` };
  }
  readdir(path: string) {
    const fault = this.start("readdir", path);
    if (this.entries.get(path)?.type !== "directory") this.missing();
    if (fault === "empty") return { files: [] };
    const prefix = `${path}/`;
    const files = [...this.entries].filter(([key]) => key.startsWith(prefix) && !key.slice(prefix.length).includes("/"))
      .map(([key, entry]) => ({ name: key.slice(prefix.length), uri: `file://${key}`, ...entry }));
    return { files: fault === "bare names" ? files.map(({ name }) => ({ name })) : files };
  }
  writeFile(path: string, data: string) {
    const fault = this.start("writeFile", path);
    this.put(path, Buffer.from(data, "base64").length, Date.now());
    if (fault) throw new Error("reported as failed after it was done");
    return { uri: `file://${path}` };
  }
  mkdir(path: string) { this.start("mkdir", path); this.put(`${path}/.`); this.entries.delete(`${path}/.`); }
  deleteFile(path: string) {
    const fault = this.start("deleteFile", path);
    if (!this.entries.delete(path)) this.missing();
    if (fault) throw new Error("reported as failed after it was done");
  }
  rename(from: string) { this.start("rename", from); this.missing(); }
  under(folder: string) { return [...this.entries.keys()].filter((path) => path.startsWith(`${folder}/`)).sort(); }
  coverBytes() {
    let bytes = 0;
    for (const [path, { size }] of this.entries) if (path.startsWith("cover-cache/")) bytes += size;
    return bytes;
  }
}

const state = { disk: new Disk(), scope: "server-a" };
Reflect.set(globalThis, "__shelfCoverStore", state);
const fixture = "globalThis.__shelfCoverStore";
const calls = ["stat", "readdir", "mkdir", "deleteFile"].map((call) => `${call}: async ({path}) => ${fixture}.disk.${call}(path)`);
mockSourceImports("offline.ts", {
  "@capacitor/core": "export const Capacitor = { isNativePlatform: () => true, convertFileSrc: value => value };",
  "@capacitor/filesystem": `export const Directory = { Data: "DATA" }; export const Filesystem = { ${calls.join(", ")},
    getUri: async ({path}) => ({uri: "file://" + path}), writeFile: async ({path, data}) => ${fixture}.disk.writeFile(path, data),
    rename: async ({from}) => ${fixture}.disk.rename(from) };`,
  "./api": `export const getServerStorageKey = () => ${fixture}.scope; export const getServerUrl = () => "";`,
  "./backgroundDownloads": "export const cancelBackgroundBookDownload = null, getActiveBackgroundDownloadJobIds = async () => [], getBackgroundBookDownloadStatus = null, runBackgroundBookDownload = null;"
});
type Offline = typeof import("../src/offline.ts");
let launches = 0;
/** A new app launch: nothing remembered, the same disk. */
const launch = async (): Promise<Offline> => import(`../src/offline.ts?cover-launch-${launches++}` as string);

const revise = (book: Book, revision: string): Book => ({ ...book, coverArtUrl: `/api/books/${book.id}/cover?v=${revision}`, coverArtContentType: "image/jpeg" });
function newDisk() {
  const disk = state.disk = new Disk();
  state.scope = "server-a";
  disk.put("offline-media/server-a/library-reader.json");
  return disk;
}
function serve(t: { after: (run: () => void) => void }, size: () => number) {
  const real = globalThis.fetch;
  globalThis.fetch = async () => new Response(new Uint8Array(size()), { headers: { "content-type": "image/jpeg" } });
  t.after(() => { globalThis.fetch = real; });
}
/** What a drawn shelf cover does: look, look for an older copy, then keep the server's. */
async function draw(app: Offline, book: Book) {
  const saved = await app.getOfflineCoverUrl(book, false, "thumb");
  if (saved) return true;
  await app.getOfflineCoverUrl(book, true, "thumb");
  await app.cacheShelfCover(book, "https://server/cover", "thumb");
  return false;
}

test("a shelf of more than 512 covers is kept, and saving one does not list the others", async (t) => {
  const disk = newDisk();
  serve(t, () => 10);
  const books = library(600).map((book) => revise(book, "one"));
  let app = await launch();
  for (const book of books) assert.equal(await draw(app, book), false);
  assert.ok(disk.calls.length < 5 * books.length, `${disk.calls.length} calls`);
  assert.ok(disk.calls.filter((call) => call.startsWith("readdir")).length < 20);
  for (const next of [app, await launch()]) {
    app = next;
    disk.calls = [];
    for (const book of books) assert.equal(await draw(app, book), true);
    assert.equal(disk.calls.length, books.length, "a saved cover takes one call");
  }
});

test("covers in use are not pushed out, and replaced covers go first", () => {
  const now = 10_000_000_000;
  const half = SHELF_COVER_MAX_BYTES / 2;
  const recent = [{ path: "a", size: half, mtime: now - 1_000 }, { path: "b", size: half, mtime: now }];
  assert.throws(() => shelfCoverEvictions(recent, 1, now), /in use/);
  assert.deepEqual(shelfCoverEvictions([recent[0], { ...recent[1], mtime: 0 }], 1, now), ["b"]);
  assert.deepEqual(shelfCoverEvictions([recent[0], { ...recent[1], mtime: now + 1_000 }], 1, now), ["b"], "a clock set back");
  assert.ok(SHELF_COVER_MAX_FILES > 2_000);
});

test("a full store keeps what the launch has shown and never passes its budget", async (t) => {
  const disk = newDisk();
  const mebibyte = 1024 * 1024;
  serve(t, () => mebibyte);
  const books = library(140).map((book) => revise(book, "one"));
  for (const book of books.slice(0, 127)) disk.put(`cover-cache/server-a/${book.id}-one-thumb.jpg`, mebibyte, 1);
  const app = await launch();
  for (const book of books.slice(0, 127)) assert.equal(await draw(app, book), true);
  for (const book of books.slice(127)) await draw(app, book);
  assert.equal(disk.coverBytes(), 128 * mebibyte);
  for (const book of books.slice(0, 127)) assert.equal(await draw(app, book), true);
  // A changed cover still gets in, in place of its earlier revision.
  assert.equal(await draw(app, revise(books[3], "two")), false);
  assert.equal(await draw(app, revise(books[3], "two")), true);
  assert.ok(!disk.entries.has(`cover-cache/server-a/${books[3].id}-one-thumb.jpg`));
  assert.equal(disk.coverBytes(), 128 * mebibyte);
});

test("a cover saved while the disk is asked about it is not remembered as missing", async (t) => {
  const disk = newDisk();
  serve(t, () => 10);
  const app = await launch();
  const book = revise(library(1)[0], "one");
  const path = `cover-cache/server-a/${book.id}-one-thumb.jpg`;
  let asked!: () => void;
  let answer!: () => void;
  const waiting = new Promise<void>((done) => { asked = done; });
  const held = new Promise<void>((done) => { answer = done; });
  const stat = disk.stat.bind(disk);
  Reflect.set(disk, "stat", async (target: string) => {
    if (target !== path || disk.entries.has(path)) return stat(target);
    asked();
    await held;
    return disk.missing();
  });
  const lookup = app.getOfflineCoverUrl(book, false, "thumb");
  await waiting;
  Reflect.set(disk, "stat", stat);
  await app.cacheShelfCover(book, "https://server/cover", "thumb");
  answer();
  await lookup;
  assert.equal(await app.getOfflineCoverUrl(book, false, "thumb"), `file://${path}`);
});

test("a downloaded cover that arrives later is found within seconds", async (t) => {
  const disk = newDisk();
  let clock = 1_000;
  t.mock.method(performance, "now", () => clock);
  const app = await launch();
  const [book, other] = library(2).map((item) => revise(item, "one"));
  assert.equal(await app.getOfflineCoverUrl(book, true, "thumb"), null);
  disk.calls = [];
  assert.equal(await app.getOfflineCoverUrl(other, true, "thumb"), null);
  assert.ok(disk.calls.every((call) => call.startsWith("stat cover-cache/")), "the folders were just listed");
  // The phone's own transfer adds the folder without telling the page.
  disk.put(`offline-media/server-a/${book.id}/cover-one.jpg`);
  clock += 5_001;
  assert.equal(await app.getOfflineCoverUrl(book, false, "thumb"), `file://offline-media/server-a/${book.id}/cover-one.jpg`);
  // Another server's folders are not this one's.
  state.scope = "server-b";
  disk.put("offline-media/server-b/library-reader.json");
  disk.put(`offline-media/server-b/${other.id}/cover-one.jpg`);
  assert.equal(await app.getOfflineCoverUrl(other, false, "thumb"), `file://offline-media/server-b/${other.id}/cover-one.jpg`);
});

test("the store lists its folders again after a listing, write or delete it cannot rely on", async (t) => {
  const disk = newDisk();
  serve(t, () => 10);
  const books = library(12).map((book) => revise(book, "one"));
  disk.put("cover-cache/server-a/other-one.jpg");
  disk.put("cover-cache/server-b/other-one.jpg");
  const app = await launch();
  const listings = async (book: Book, fault: Disk["fault"] = () => null) => {
    disk.calls = [];
    disk.fault = fault;
    await app.cacheShelfCover(book, "https://server/cover", "thumb");
    disk.fault = () => null;
    return disk.calls.filter((call) => call === "readdir cover-cache").length;
  };
  let next = 0;
  for (const fault of ["empty", "bare names", "error"] as const) {
    for (const folder of ["cover-cache", "cover-cache/server-b"]) {
      await listings(books[next++], (call, path) => call === "readdir" && path === folder ? fault : null);
    }
  }
  assert.equal(await listings(books[next++]), 1, "nothing doubtful was kept");
  assert.equal(await listings(books[next]), 0, "a good listing is");
  // The first write lands although it is reported as failed.
  await listings(books[next + 1], (call) => call === "writeFile" ? "late error" : null);
  assert.equal(await listings(revise(books[next + 1], "two")), 1);
  assert.ok(!disk.entries.has(`cover-cache/server-a/${books[next + 1].id}-one-thumb.jpg`));
  assert.equal(await listings(revise(books[next + 1], "three"), (call) => call === "deleteFile" ? "error" : null), 0);
  assert.equal(await listings(revise(books[next + 1], "four")), 1);
  assert.deepEqual(disk.under("cover-cache/server-a").filter((path) => path.includes(`/${books[next + 1].id}-`)),
    [`cover-cache/server-a/${books[next + 1].id}-four-thumb.jpg`]);
});

test("random shelves: every saved cover is found, and downloads are left alone", async (t) => {
  let seed = 20261227;
  const random = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
  const pick = <T>(values: readonly T[]) => values[Math.floor(random() * values.length)];
  serve(t, () => 1 + Math.floor(random() * 50));
  let found = 0;
  let healed = 0;
  for (let round = 0; round < 20; round++) {
    const disk = newDisk();
    const ids = ["book", "book-1", "book-1-2", "jelly:a/ä", "BOOK 3", ...library(8).map(({ id }) => `x${id}`)];
    const books = ids.map((id, i): Book => ({ ...library(1)[0], id,
      ...(i === 6 ? { localCoverPath: "device/cover.jpg" } : {}) }));
    disk.put("device/cover.jpg");
    const safe = (id: string) => id.replace(/[^A-Za-z0-9._-]/g, "_");
    // Covers that belong to downloads, some in folders from older versions.
    for (const { id } of books) {
      if (random() < 0.3) disk.put(`offline-media/${pick(["server-a", "server-b"])}/${safe(id)}/${pick(["cover.jpg", "cover-one.jpg", "cover-old.png", "track-1.mp3"])}`);
    }
    if (random() < 0.3) disk.put("offline-media/server-a/Bücher/cover.jpg");
    for (let i = 0; i < 6; i++) disk.put(`cover-cache/${pick(["server-a", "server-b"])}/${safe(pick(ids))}-${pick(["one", "two"])}${pick(["-thumb.jpg", ".jpg", ".png"])}`, pick([0, 5]), i);
    const downloads = disk.under("offline-media");
    // What a book's download offers when the shelf has saved nothing.
    const downloadsOnly = new Disk();
    downloadsOnly.entries = new Map([...disk.entries].filter(([path]) => !path.startsWith("cover-cache")));
    const downloaded = await launch();
    let app = await launch();
    const flaky = random() < 0.5;
    for (let step = 0; step < 40; step++) {
      const book = revise(pick(books), pick(["one", "two", "three"]));
      const variant = pick(["thumb", "display"] as const);
      const legacy = random() < 0.5;
      if (random() < 0.05) state.scope = pick(["server-a", "server-b"]);
      if (random() < 0.05) app = await launch();
      // A listing, write or delete may fail; asking about one file does not.
      disk.fault = !flaky ? () => null : (call) => random() > 0.15 || call === "stat" ? null
        : call === "readdir" ? pick(["error", "empty", "bare names"] as const)
          : call === "mkdir" ? "error" : pick(["error", "late error"] as const);
      const action = random();
      if (action < 0.45) await app.cacheShelfCover(book, "https://server/cover", variant);
      else if (action < 0.6) {
        await Promise.all(books.map((other) => app.cacheShelfCover(revise(other, "one"), "https://server/cover", "thumb")));
      } else if (action < 0.7) {
        // The listener switches servers while covers are being fetched.
        const saves = books.slice(0, 4).map((other) => app.cacheShelfCover(revise(other, "two"), "https://server/cover", "thumb"));
        const lookup = app.getOfflineCoverUrl(book, legacy, variant).catch(() => null);
        state.scope = pick(["server-a", "server-b"]);
        await Promise.all([...saves, lookup]);
      }
      disk.fault = () => null;
      // Nothing remembered may change the answer the disk itself would give.
      const answer = await app.getOfflineCoverUrl(book, legacy, variant);
      const stem = `cover-cache/${state.scope}/${safe(book.id)}-${book.coverArtUrl!.split("v=")[1]}`;
      const onDisk = (path: string) => disk.entries.has(path) ? `file://${path}` : null;
      const thumb = onDisk(`${stem}-thumb.jpg`);
      state.disk = downloadsOnly;
      const expected = (variant === "thumb" ? thumb : null) ?? onDisk(`${stem}.jpg`)
        ?? await downloaded.getOfflineCoverUrl(book, legacy, variant) ?? (legacy ? thumb : null);
      state.disk = disk;
      assert.equal(answer, expected, `round ${round}, step ${step}`);
      if (answer) found++;
      assert.deepEqual(disk.under("offline-media"), downloads, "downloads are not touched");
    }
    // Once the disk behaves, one save is enough to clear an earlier revision.
    state.scope = "server-a";
    const last = revise(books[7], "final");
    await app.cacheShelfCover(last, "https://server/cover", "thumb");
    assert.deepEqual(disk.under("cover-cache/server-a").filter((path) => path.includes(`/${safe(last.id)}-`)),
      [`cover-cache/server-a/${safe(last.id)}-final-thumb.jpg`]);
    healed++;
  }
  assert.ok(found > 100 && healed === 20, `${found} covers found`);
});
