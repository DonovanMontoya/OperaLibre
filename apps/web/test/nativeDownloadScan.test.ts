import assert from "node:assert/strict";
import { test } from "node:test";
import { mockSourceImports } from "./sourceMocks.mjs";
import { stubGlobal } from "./globalStub.ts";
import { library } from "./performance/fixtures.ts";
import type { Book } from "../src/types.ts";

type Entry = "directory" | number;
type Listing = (path: string) => { name: string }[] | null;

/** App storage as the native plugin shows it, on a disk that may ignore case. */
class Disk {
  entries = new Map<string, { path: string; entry: Entry }>();
  calls: string[] = [];
  jobs: string[] = [];
  jobsFail = false;
  /** Replaces a listing, or throws; null lists the folder as it is. */
  onList: Listing = () => null;
  ignoreCase: boolean;

  constructor(ignoreCase = false) { this.ignoreCase = ignoreCase; }

  key(path: string) { return this.ignoreCase ? path.toLowerCase() : path; }
  get(path: string) { return this.entries.get(this.key(path))?.entry; }
  put(path: string, entry: Entry) {
    const parts = path.split("/");
    for (let i = 1; i < parts.length; i++) {
      const parent = parts.slice(0, i).join("/");
      if (this.get(parent) === undefined) this.entries.set(this.key(parent), { path: parent, entry: "directory" });
    }
    this.entries.set(this.key(path), { path, entry });
  }
  missing(): never { throw Object.assign(new Error("does not exist"), { code: "OS-PLUG-FILE-0008" }); }
  stat(path: string) {
    this.calls.push(`stat ${path}`);
    const entry = this.get(path);
    if (entry === undefined) return this.missing();
    return entry === "directory" ? { type: "directory", size: 0 } : { type: "file", size: entry };
  }
  children(path: string) {
    const prefix = this.key(path) + "/";
    return [...this.entries].filter(([key]) => key.startsWith(prefix) && !key.slice(prefix.length).includes("/"))
      .map(([, { path: child, entry }]) => ({ name: child.slice(prefix.length), type: entry === "directory" ? "directory" : "file" }));
  }
  readdir(path: string) {
    this.calls.push(`readdir ${path}`);
    const replaced = this.onList(path);
    if (replaced) return { files: replaced };
    if (this.get(path) !== "directory") return this.missing();
    return { files: this.children(path) };
  }
  mkdir(path: string) { this.calls.push(`mkdir ${path}`); this.put(path, "directory"); }
  rename(from: string, to: string) {
    this.calls.push(`rename ${from}`);
    if (this.get(from) === undefined) this.missing();
    if (this.get(to) !== undefined) throw new Error("already exists");
    for (const [key, { path, entry }] of [...this.entries]) {
      if (key !== this.key(from) && !key.startsWith(this.key(from) + "/")) continue;
      this.entries.delete(key);
      this.put(to + path.slice(from.length), entry);
    }
  }
  /** Anything that removes or overwrites a file has no place in this scan. */
  refuse(): never { throw new Error("the scan must not delete or write files"); }
  copy() {
    const copy = new Disk(this.ignoreCase);
    copy.entries = new Map(this.entries);
    copy.jobs = this.jobs;
    copy.jobsFail = this.jobsFail;
    copy.onList = this.onList;
    return copy;
  }
  files() { return [...this.entries.values()].map(({ path, entry }) => `${path} ${entry}`).sort(); }
}

const state = { disk: new Disk(), scope: "server-a", refused: 0 };
Reflect.set(globalThis, "__nativeDownloadScan", state);
const fixture = "globalThis.__nativeDownloadScan";
mockSourceImports("offline.ts", {
  "@capacitor/core": "export const Capacitor = { isNativePlatform: () => true, getPlatform: () => 'ios', convertFileSrc: value => value };",
  "@capacitor/filesystem": `const refuse = async () => { ${fixture}.refused++; ${fixture}.disk.refuse(); };
    export const Directory = { Data: "DATA" }; export const Filesystem = {
      stat: async ({path}) => ${fixture}.disk.stat(path), readdir: async ({path}) => ${fixture}.disk.readdir(path),
      getUri: async ({path}) => ({uri: "file:///" + path}),
      mkdir: async ({path}) => ${fixture}.disk.mkdir(path), rename: async ({from, to}) => ${fixture}.disk.rename(from, to),
      deleteFile: refuse, rmdir: refuse, writeFile: refuse
    };`,
  "./api": `export const getServerStorageKey = () => ${fixture}.scope; export const getServerUrl = () => "";`,
  "./backgroundDownloads": `export const cancelBackgroundBookDownload = null, getBackgroundBookDownloadStatus = null, runBackgroundBookDownload = null;
    export const getActiveBackgroundDownloadJobIds = async () => { if (${fixture}.disk.jobsFail) throw Error("no plugin"); return ${fixture}.disk.jobs; };`
});
type Offline = typeof import("../src/offline.ts");
// Migrations are remembered per app launch, so each side of a comparison needs its own copy.
const launch = async (name: string): Promise<Offline> => import(`../src/offline.ts?${name}` as string);
const everyBook = await launch("every-book");
const listed = await launch("listed");

async function downloaded(offline: Offline, books: Book[]) {
  const ids: string[] = [];
  for (const book of books) if (await offline.isBookDownloaded(book).catch(() => false)) ids.push(book.id);
  return ids;
}

const scoped = "offline-media/server-a";
let shelf = 0;
/** Books whose ids no earlier test has migrated. */
function books(count: number) {
  const tag = `shelf${shelf++}`;
  return library(count).map((book, i) => ({ ...book, id: `${tag}-${i}` }));
}
const safe = (id: string) => id.replace(/[^A-Za-z0-9._-]/g, "_");
function save(disk: Disk, folder: string, book: Book, tracks = book.tracks, extension = "wav") {
  for (const track of tracks) disk.put(`${folder}/${safe(book.id)}/track-${safe(track.id)}.${extension}`, 5);
}
function savedShelf(ignoreCase = false) {
  const disk = new Disk(ignoreCase);
  disk.put(`${scoped}/library-reader.json`, 100);
  return state.disk = disk;
}

test("a phone with no downloads checks its folders once instead of every book", async () => {
  const disk = savedShelf();
  const all = books(500);
  assert.equal((await listed.downloadCandidates(all, "server-a")).length, 0);
  assert.deepEqual(disk.calls, ["readdir offline-media", `readdir ${scoped}`]);
  save(disk, scoped, all[7]);
  save(disk, "offline-media", all[8]);
  save(disk, "offline-media/server-b", all[9]);
  assert.deepEqual(await listed.downloadCandidates(all, "server-a"), [all[7], all[8]]);
});

test("one listing confirms a complete multi-track download, but a gap still checks older copies", async () => {
  const disk = savedShelf();
  const [book] = books(1);
  book.tracks = library(10).flatMap(item => item.tracks);
  save(disk, scoped, book);
  const directory = `${scoped}/${book.id}`;
  assert.equal(await listed.isBookDownloaded(book), true);
  assert.deepEqual(disk.calls, [`stat ${directory}`, `readdir ${directory}`]);
  disk.onList = () => { throw new Error("busy"); };
  assert.equal(await listed.isBookDownloaded(book), true, "failed listing falls back to the files");
  disk.onList = () => null;
  const first = book.tracks[0];
  disk.entries.delete(`${directory}/track-${first.id}.wav`);
  assert.equal(await listed.isBookDownloaded(book), false, "removals are visible on the next check");
  save(disk, "offline-media", book, [first]);
  assert.equal(await listed.isBookDownloaded(book), true);
});

test("a device import must match the folder as well as the track name", async () => {
  const disk = savedShelf();
  const [book] = books(1);
  book.tracks = ["a.wav", "b.wav", "c.wav"].map((name, i) =>
    ({ ...book.tracks[0], id: String(i), localFilePath: `device-library/one/${name}` }));
  for (const track of book.tracks) disk.put(track.localFilePath!, 8);
  assert.equal(await listed.isBookDownloaded(book), true);
  assert.deepEqual(disk.calls, ["readdir device-library/one"]);
  book.tracks[2].localFilePath = "device-library/two/c.wav";
  assert.equal(await listed.isBookDownloaded(book), false);
  disk.put(book.tracks[2].localFilePath, 8);
  assert.equal(await listed.isBookDownloaded(book), true);
});

test("CarPlay finds saved covers across the whole shelf without probing absent books", async () => {
  const disk = savedShelf(true);
  const all = books(500);
  for (const book of all) book.coverArtUrl = "/cover?v=current";
  const cache = "cover-cache/server-a";
  const thumb = `${cache}/${all[0].id}-current-thumb.jpg`;
  const display = `${cache}/${all[1].id}-current.png`;
  all[1].coverArtContentType = "image/png";
  disk.put(thumb.toUpperCase(), 8);
  disk.put(display, 8);
  disk.put(`${cache}/${all[2].id}-old-thumb.jpg`, 8);
  disk.put(`cover-cache/server-b/${all[3].id}-current-thumb.jpg`, 8);
  const lookup = listed.offlineThumbnailLookup(all);
  const urls = await Promise.all(all.map(lookup));
  assert.deepEqual(urls.filter(Boolean), [`file:///${thumb}`, `file:///${display}`]);
  assert.equal(disk.calls.filter(call => call.startsWith("readdir ")).length, 3);
  assert.equal(disk.calls.filter(call => call.startsWith("stat ")).length, 3);

  // The next minute's update sees both removals and new files.
  disk.entries.delete(disk.key(thumb));
  const added = `${cache}/${all.at(-1)!.id}-current-thumb.jpg`;
  disk.put(added, 8);
  const next = listed.offlineThumbnailLookup(all);
  assert.equal(await next(all[0]), null);
  assert.equal(await next(all.at(-1)!), `file:///${added}`);
});

test("CarPlay keeps the per-book migration and offline fallbacks for possible local copies", async t => {
  const disk = savedShelf();
  const all = books(5);
  for (const book of all) book.coverArtUrl = "/cover?v=current";
  const downloaded = `${scoped}/${all[0].id}/cover-current.jpg`;
  const older = `${scoped}/${all[1].id}/cover.jpg`;
  disk.put(downloaded, 8);
  disk.put(`offline-media/${all[1].id}/cover.jpg`, 8);
  all[2].localCoverPath = "device-library/book/art.jpg";
  all[2].coverArtUrl = null;
  disk.put(all[2].localCoverPath, 8);
  const online = listed.offlineThumbnailLookup(all);
  assert.equal(await online(all[0]), `file:///${downloaded}`);
  assert.equal(await online(all[1]), null, "old revisions stay hidden online");
  assert.equal(await online(all[2]), "file:///device-library/book/art.jpg");
  t.after(stubGlobal("navigator", { onLine: false }));
  const offline = listed.offlineThumbnailLookup(all);
  assert.equal(await offline(all[1]), `file:///${older}`);

  const saved = `cover-cache/server-a/${all[3].id}-current-thumb.jpg`;
  disk.put(saved, 8);
  disk.onList = path => {
    if (path.startsWith("cover-cache/")) throw new Error("I/O error");
    return null;
  };
  assert.equal(await listed.offlineThumbnailLookup(all)(all[3]), `file:///${saved}`, "failed listing");
  const pending = listed.offlineThumbnailLookup(all);
  state.scope = "server-b";
  try {
    assert.equal(await pending(all[3]), null, "a server switch invalidates the old lookup");
  } finally {
    state.scope = "server-a";
  }
});

test("doubtful listings fall back to checking every book", async () => {
  const all = books(40);
  const doubts: [string, (disk: Disk) => void][] = [
    ["no media folder", (disk) => disk.entries.clear()],
    ["no folder for this server", (disk) => { disk.entries.clear(); disk.put("offline-media/server-b", "directory"); }],
    ["an unreadable name", (disk) => disk.put(`${scoped}/Bücher`, "directory")],
    ["no answer about transfers", (disk) => { disk.jobsFail = true; }]
  ];
  for (const target of ["offline-media", scoped]) {
    doubts.push(
      [`${target} fails`, (disk) => { disk.onList = (path) => { if (path === target) throw new Error("I/O error"); return null; }; }],
      [`${target} claims to be missing`, (disk) => { disk.onList = (path) => path === target ? disk.missing() : null; }],
      [`${target} claims to be empty`, (disk) => { disk.onList = (path) => path === target ? [] : null; }]
    );
  }
  doubts.push(["the root leaves out this server",
    (disk) => { disk.onList = (path) => path === "offline-media" ? [{ name: "server-b" }] : null; }]);
  for (const [name, doubt] of doubts) {
    const disk = savedShelf();
    save(disk, scoped, all[3]);
    doubt(disk);
    assert.equal(await listed.downloadCandidates(all, "server-a").catch(() => all), all, name);
  }
  const disk = savedShelf();
  disk.onList = () => { state.scope = "server-b"; return null; };
  assert.equal(await listed.downloadCandidates(all, "server-a"), all, "the server changed during the listing");
  state.scope = "server-a";
});

test("a book that moves or arrives while the folders are listed is still checked", async () => {
  const all = books(3);
  const disk = savedShelf();
  save(disk, "offline-media", all[1]);
  let listings = 0;
  disk.onList = () => {
    if (++listings === 2) disk.rename(`offline-media/${all[1].id}`, `${scoped}/${all[1].id}`);
    return null;
  };
  assert.deepEqual(await listed.downloadCandidates(all, "server-a"), [all[1]]);
  disk.onList = () => null;
  disk.jobs = [`server-a-${all[2].id}`];
  assert.deepEqual(await listed.downloadCandidates(all, "server-a"), [all[1], all[2]]);
});

test("the listed scan finds exactly the books a check of every book finds", async () => {
  let seed = 20261226;
  const random = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
  const chance = (odds: number) => random() < odds;
  let found = 0;
  let skipped = 0;
  for (let round = 0; round < 150; round++) {
    const ignoreCase = chance(0.3);
    const disk = savedShelf(ignoreCase);
    const all = books(1 + Math.floor(random() * 40)).map((source, i) => {
      const parts = chance(0.3) ? 4 : 1;
      const book: Book = { ...source, tracks: source.tracks.slice(0, 1) };
      if (chance(0.2)) book.id = [`jelly:${book.id}/ä`, `${book.id.toUpperCase()}`, `..${book.id}`, `${book.id} (1)`][i % 4];
      const name = chance(0.3) ? "Part.m4b" : chance(0.2) ? "Part.MP3" : "Part.wav";
      book.tracks = Array.from({ length: parts }, (_, k) => ({ ...source.tracks[0], id: `${book.id}:${k}`, fileName: name }));
      const extension = name.split(".")[1].toLowerCase();
      const stored = extension === "m4b" && chance(0.6) ? "m4a" : extension;
      const some = book.tracks.slice(0, Math.floor(random() * parts));
      const folder = safe(book.id);
      const place = [
        () => {}, () => {}, () => {},
        () => save(disk, scoped, book, book.tracks, stored),
        () => save(disk, "offline-media", book, book.tracks, stored),
        // Half finished, and half finished beside an older whole copy.
        () => save(disk, scoped, book, some, stored),
        () => { save(disk, scoped, book, some, stored); save(disk, "offline-media", book, book.tracks, stored); },
        // A migration that copied and stopped part way.
        () => { save(disk, "offline-media", book, book.tracks.slice(some.length), stored); save(disk, scoped, book, some, stored); },
        () => save(disk, "offline-media/server-b", book, book.tracks, stored),
        () => disk.put(`${scoped}/${folder}`, "directory"),
        () => disk.put(`${scoped}/${folder}`, 5),
        () => disk.put(`${scoped}/${folder}/cover.jpg`, 5),
        () => { save(disk, scoped, book, book.tracks, stored); disk.put(`offline-media/${folder}/cover.jpg`, 5); },
        // Only a disk that ignores case plays this one.
        () => { for (const track of book.tracks) disk.put(`${scoped}/${folder.toUpperCase()}/track-${safe(track.id)}.${stored}`, 5); },
        // Imports, gifts and Libro.fm purchases name their own files; some have gone missing.
        () => {
          const home = ["local-library", "offline-media/libro-1234", "gifts"][i % 3];
          const whole = chance(0.7);
          book.tracks = book.tracks.map((track, k) => ({ ...track, localFilePath: `${home}/${folder}-${k}.m4a` }));
          for (const track of whole ? book.tracks : some) disk.put(`${home}/${folder}-${book.tracks.findIndex(({ id }) => id === track.id)}.m4a`, 5);
        },
        // A matched copy that covers only part of the book.
        () => {
          save(disk, scoped, book, book.tracks, stored);
          book.tracks = book.tracks.map((track, k) => k ? track : { ...track, localFilePath: "local-library/gone.m4a" });
        },
        () => { book.tracks = []; disk.put(`${scoped}/${folder}`, "directory"); }
      ];
      place[Math.floor(random() * place.length)]();
      return book;
    });
    // Ids that collide with the app's own names.
    if (chance(0.1)) all.push({ ...all[0], id: "server-a" }, { ...all[0], id: "library-reader.json" });
    if (chance(0.1)) disk.put("offline-media/.DS_Store", 5);
    if (chance(0.1)) disk.put(`${chance(0.5) ? scoped : "offline-media"}/Bücher`, "directory");
    if (chance(0.1)) disk.jobsFail = true;
    if (chance(0.3)) {
      const target = chance(0.5) ? scoped : "offline-media";
      const fault = [() => [], () => disk.missing(), () => { throw new Error("I/O error"); }][Math.floor(random() * 3)];
      disk.onList = (path) => path === target ? fault() : null;
    }

    const before = state.disk = disk.copy();
    const expected = await downloaded(everyBook, all);
    const after = state.disk = disk.copy();
    const candidates = await listed.downloadCandidates(all, "server-a").catch(() => all);
    assert.deepEqual(await downloaded(listed, candidates), expected, `round ${round}`);
    assert.deepEqual(after.files(), before.files(), `round ${round}: both scans leave the same files`);
    found += expected.length;
    skipped += all.length - candidates.length;
  }
  assert.ok(found > 200 && skipped > 200, `${found} found, ${skipped} skipped`);
  assert.equal(state.refused, 0, "neither scan deletes or writes a file");
});
