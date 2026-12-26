// verify_page.mjs PHONETRIAL  puts the bridge script of phone/page before the app without an iPhone and calls it the way the
// web page does: every plugin that needs no screen, with real files. Words and shapes are those of the Swift plugins.
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, readFileSync, writeFileSync, existsSync, mkdirSync, readdirSync } from "node:fs";
import { createHash } from "node:crypto";
import vm from "node:vm";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url)), dir = mkdtempSync("/tmp/opl-page-");
const source = readFileSync(join(here, "../page/script.blood"), "utf8").match(/BRIDGE: str = (".*")/)[1], BRIDGE = JSON.parse(source);
let good = 0, bad = 0; const ok = (yes, what, saw) => { if (yes) good++; else { bad++; console.log("NOT", what, saw === undefined ? "" : JSON.stringify(saw)); } };
const same = (a, b, what) => ok(JSON.stringify(a) === JSON.stringify(b), what, a);
let app, waiting = [], notes = [], text = "", w;
const start = () => { app = spawn(process.argv[2], [dir], { stdio: ["pipe", "pipe", "inherit"] }); text = ""; app.stdout.on("data", d => { text += d; let i; while ((i = text.indexOf("\n")) >= 0) { const l = text.slice(0, i); text = text.slice(i + 1); if (l === ".") waiting.shift()?.(); else if (l.startsWith("js ")) vm.runInContext(l.slice(3), w, { displayErrors: false }); else notes.push(l); } }); };
const send = l => new Promise(r => { waiting.push(r); app.stdin.write(l + "\n"); });
const page = () => { const g = { console: { error() {} }, Math, Error, Map, Object, String, Promise, JSON, Event: class { constructor(t) { this.type = t; } } }; g.window = g; g.top = g; g.document = { dispatchEvent() {} }; g.webkit = { messageHandlers: { bridge: { postMessage: m => { ok(typeof m === "string", "a message is text"); send(m); } } } }; w = vm.createContext(g); vm.runInContext("window=globalThis;top=globalThis;" + BRIDGE, w); return w.Capacitor; };
const plain = x => x === undefined ? undefined : JSON.parse(JSON.stringify(x)), no = async p => { try { return { did: plain(await p) }; } catch (e) { return e.code === undefined ? e.message : `${e.code} ${e.message}`; } };
process.on("uncaughtException", e => { console.log("STOPPED", good, "ok so far:", e.message); process.exit(1); }); start(); let c = page(), P = c.Plugins; await send("!new"); const heard = [], hear = async (p, e) => P[p].addListener(e, d => heard.push([e, plain(d)])), got = e => heard.filter(x => x[0] === e).map(x => x[1]);
const wav = (name, s) => `file://${dir}/documents/${name}~${s}.m4b`;

// The bridge itself.
ok(c.getPlatform() === "ios" && c.isNativePlatform() && c.isPluginAvailable("NativeTabs") && !c.isPluginAvailable("Browser"), "platform");
same(c.convertFileSrc("file:///a/b c"), "capacitor://localhost/_capacitor_file_/a/b c", "file addresses");
ok((await no(c.nativePromise("Nonsense", "x"))).includes("not implemented"), "an unknown plugin");
{ const f = {}; f.window = f; f.top = {}; f.webkit = { messageHandlers: { bridge: { postMessage() {} } } }; vm.runInContext("window=globalThis;top={};" + BRIDGE, vm.createContext(f)); ok(!f.Capacitor, "frames have no bridge"); }

// Files.
const F = P.Filesystem, D = { directory: "DATA" }; mkdirSync(join(dir, "documents"), { recursive: true });
same(await F.writeFile({ ...D, path: "device-library/lib.json", data: "{\"ö\":\"\u2028\"}", encoding: "utf8", recursive: true }), { uri: `file://${dir}/documents/device-library/lib.json` }, "write");
same((await F.readFile({ ...D, path: "device-library/lib.json", encoding: "utf8" })).data, "{\"ö\":\"\u2028\"}", "read as text, also a line separator");
await F.writeFile({ ...D, path: "x.bin", data: "AAEC" }); await F.appendFile({ ...D, path: "x.bin", data: "/w==" });
same((await F.readFile({ ...D, path: "x.bin" })).data, "AAEC/w==", "append"); same((await F.readFile({ ...D, path: "x.bin", offset: 1, length: 2 })).data, "AQI=", "a part");
{ const s = await F.stat({ ...D, path: "x.bin" }); ok(s.size === 4 && s.type === "file" && s.mtime > 1.6e12, "stat", s); }
ok((await no(F.readFile({ ...D, path: "none" }))).startsWith("OS-PLUG-FILE-0008 "), "a missing file", await no(F.readFile({ ...D, path: "none" })));
ok((await no(F.readFile({ ...D, path: "../support/x" }))).startsWith("OS-PLUG-FILE-0013"), "no way out"); ok((await no(F.mkdir({ ...D, path: "device-library" }))).startsWith("OS-PLUG-FILE-0010"), "there already"); ok((await no(F.writeFile({ ...D, path: "a/b/c.txt", data: "", encoding: "utf8" }))).startsWith("OS-PLUG-FILE-0011"), "no parent");
await F.rename({ ...D, from: "x.bin", to: "device-library/y.bin" }); await F.copy({ ...D, from: "device-library", to: "copied" }); same((await F.readdir({ ...D, path: "copied" })).files.map(f => f.name).sort(), ["lib.json", "y.bin"], "rename, copy, list");
ok((await no(F.rmdir({ ...D, path: "copied" }))).startsWith("OS-PLUG-FILE-0012"), "a full folder stays"); await F.rmdir({ ...D, path: "copied", recursive: true }); ok(!existsSync(join(dir, "documents/copied")), "removed");

{ // The picked files.
    const K = P.FilePicker, from = join(dir, "caches-x", "Ein Buch ö.m4b"), to = join(dir, "documents/device-library/new/1.m4b"); mkdirSync(dirname(from), { recursive: true }); writeFileSync(from, "0123456789"); const at = f => "file://" + encodeURI(f);
    await K.copyFile({ from: at(from), to: at(to), overwrite: true }); same(readFileSync(to, "utf8"), "0123456789", "a picked file is copied, and its folder is made"); same(readFileSync(from, "utf8"), "0123456789", "the picked one stays");
    writeFileSync(from, "abc"); await K.copyFile({ from: at(from), to: at(to), overwrite: true }); same(readFileSync(to, "utf8"), "abc", "over an older, longer one");
    same(await no(K.copyFile({ from: at(from), to: at(to), overwrite: false })), "File already exists.", "not over it when told so"); same(await no(K.copyFile({ from: at(from + "x"), to: at(to) })), "File does not exist.", "none to copy");
    same(await no(K.copyFile({ from: at(dirname(from)), to: at(to) })), "File could not be converted.", "a folder is none"); await K.copyFile({ from: at(to), to: at(to), overwrite: true }); same(readFileSync(to, "utf8"), "abc", "onto itself");
    notes = []; await send(`!picked ${from}|${to}`); const told = notes.find(n => n.startsWith("picked ")), files = JSON.parse(told.slice(7)).files; same(files.map(f => [f.name, f.size, f.path === at(f === files[0] ? from : to), typeof f.mimeType, f.modifiedAt > 1.6e12]), [["Ein Buch ö.m4b", 3, true, "string", true], ["1.m4b", 3, true, "string", true]], "what the picker answers");
    notes = []; await send(`!picked ${from}x`); ok(notes.some(n => n.includes("unknown error")), "a picked file that is gone", notes);
}

// The player.
const A = P.NativeAudio; for (const e of ["state", "ended", "trackChanged", "error", "intentionalSeek", "sleepTimerEnded"]) await hear("NativeAudio", e);
same(await no(A.load({ url: "", positionSeconds: 0 })), "The audio URL is invalid.", "no address"); same(await no(A.load({ url: wav("a", 10) })), "The playback position is invalid.", "no place"); same(await no(A.seek({})), "The playback position is invalid.", "seek nowhere"); same(await no(A.stop()), { did: undefined }, "stop with nothing");
const q = n => ({ url: wav(n, 10), trackId: n, bookOffsetSeconds: 10 * "ab".indexOf(n), title: n, artist: "A", album: "B", chapters: [{ title: "late", startSeconds: 5, durationSeconds: 5 }, { title: "early", startSeconds: 0, durationSeconds: 5 }, { title: "bad", startSeconds: 1, durationSeconds: 0 }] });
for (const n of ["a", "b"]) writeFileSync(join(dir, `documents/${n}~10.m4b`), "x");
const load = (at, more = {}) => A.load({ url: wav("a", 10), positionSeconds: at, rate: 1, volume: 1, gain: 1, autoplay: false, recoveryScopeKey: "server:user:book", recoveryTrackId: "a", recoveryBookOffsetSeconds: 0, queue: [q("b")], ...more });
await load(3); await A.play(); await send("!pass 1");
ok(got("state").length > 0 && got("state").at(-1).isPlaying && Math.abs(got("state").at(-1).positionSeconds - 4) < 0.6, "it plays", got("state").at(-1));
const s0 = got("state").at(-1); same(Object.keys(s0).filter(k => k !== "durationSeconds").sort(), ["clipPreview", "isBuffering", "isPlaying", "positionReady", "positionSeconds", "readyToPlay", "trackId"].sort().filter(k => k in s0), "the state's words"); ok(["isPlaying", "isBuffering", "positionSeconds", "readyToPlay"].every(k => k in s0), "the state", s0);
await A.setSleepTimer({ seconds: 100, atChapterEnd: false }); await send("!pass 1"); ok(Math.abs((await A.getSleepTimer()).remainingSeconds - 99) < 0.2, "sleep timer");
{ const x = await A.getAdoptableSession({ scopeKey: "server:user:book", trackId: "a", url: wav("a", 10) }); ok(x.positionSeconds > 4.5 && x.sleepTimerSeconds > 90 && x.sleepAtChapterEnd === false, "adoption", x); }
same(plain(await A.getAdoptableSession({ scopeKey: "server:user:other", trackId: "a", url: wav("a", 10) })), {}, "not another's"); await A.setSleepTimer({ seconds: 0 });
await A.pause(); const r1 = await A.getRecoveryState({ scopeKey: "server:user:book" }); ok(r1.trackId === "a" && r1.positionSeconds > 4.5 && r1.bookPositionSeconds === r1.positionSeconds && r1.updatedAt > 0, "noted", r1); same(plain(await A.getRecoveryState({ scopeKey: "other" })), {}, "for this book only");
same(Object.keys(JSON.parse(readFileSync(join(dir, "support/PlaybackRecovery/checkpoint.json"), "utf8"))).sort(), ["bookPositionSeconds", "durationSeconds", "positionSeconds", "scopeKey", "trackId", "updatedAt"], "the note's own file");
await A.play(); await send("!pass 6"); ok(got("trackChanged").length === 1 && got("trackChanged")[0].trackId === "b", "goes on to the next", got("trackChanged"));
await send("!skip -30"); await send("!pass 0.5"); ok(got("intentionalSeek").length === 1, "the lock screen's skip is told");
await send("!behind"); await send("!pass 2"); await send("!front"); ok(got("state").at(-1).positionSeconds > 1.5, "after the background");
await A.pause(); const last = got("state").at(-1).positionSeconds; const stopped = await A.stop({ releaseSession: false }); ok(stopped.scopeKey === "server:user:book" && stopped.trackId === "b" && Math.abs(stopped.positionSeconds - last) < 0.01, "stop says where", stopped);
same((await A.getRecoveryState({ scopeKey: "server:user:book" })).positionSeconds, stopped.positionSeconds, "and it is what was noted");
// A disk that is full.
// (The note is a real file here, so its folder is taken away.)
await load(2); await A.play(); await send("!pass 1"); rmSync(join(dir, "support/PlaybackRecovery"), { recursive: true }); writeFileSync(join(dir, "support/PlaybackRecovery"), ""); same(await no(A.pause()), "CHECKPOINT_WRITE_FAILED Playback paused, but the listening position could not be saved.", "a pause that could not be noted"); rmSync(join(dir, "support/PlaybackRecovery")); await A.stop();

// The car.
const C = P.CarPlayBridge; for (const e of ["carPlaybackStarted", "carPlaybackEnded", "carPlaybackProgress", "widgetResume"]) await hear("CarPlayBridge", e);
const book = { id: "b1", title: "One", durationSeconds: 20, positionSeconds: 2, status: "inProgress", downloaded: true, tracks: ["a", "b"].map((n, i) => ({ id: n, title: n, url: wav(n, 10), durationSeconds: 10, bookOffsetSeconds: i * 10 })), chapters: [], serverRevision: null };
same(await no(C.setLibrary({ snapshot: "{" })), "The car library snapshot could not be read.", "a broken library"); same(await no(C.takeWidgetResume()), "Missing library scope.", "no scope"); same(await no(C.setReadingStreakScope({ scope: "" })), "Invalid reading streak scope.", "no streak scope"); same(await no(C.setReadingStreakLedger({ scope: "x", snapshot: "[]" })), "Invalid reading streak ledger.", "a broken ledger"); same(await no(C.stopPlayback({})), "The book to stop was not specified.", "no book");
await C.setLibrary({ snapshot: JSON.stringify({ scopePrefix: "server:user", playbackRate: 1.25, updatedAt: 5, books: [book] }) }); same(plain(await C.getState()), { connected: false, sessions: "[]" }, "nothing yet");
await C.setReadingStreakScope({ scope: "server:user" }); await C.setReadingStreakLedger({ scope: "server:user", snapshot: JSON.stringify({ today: "2026-12-23", days: ["2026-12-22"], requestedAt: 1 }) }).catch(() => {});
await send("!car"); await send("!carbook b1"); await send("!pass 2"); same(got("carPlaybackStarted").length, 1, "the car plays"); { const s = await C.getState(); ok(s.connected && s.carOwnedBookId === "b1", "the car owns it", s); }
notes = []; await send("!carspeed"); ok(notes.some(n => n.startsWith("speed 1.5")), "the next speed", notes);
await send("!pass 2"); { const s = await C.stopPlayback({ bookId: "b1" }), x = JSON.parse(s.sessions); ok(!s.carOwnedBookId && x.length === 1 && x[0].bookId === "b1" && x[0].bookPositionSeconds > 5 && x[0].trackId === "a", "the page stops it and hears where", s); await C.acknowledgeSessions({ sessions: [{ bookId: "b1", updatedAt: x[0].updatedAt - 1 }] }); same(JSON.parse((await C.getState()).sessions).length, 1, "an older one is not this one"); await C.acknowledgeSessions({ sessions: [{ bookId: "b1", updatedAt: x[0].updatedAt }] }); same((await C.getState()).sessions, "[]", "acknowledged"); }
await send("!carbook b1"); await send("!pass 1"); await load(1); same((await C.getState()).carOwnedBookId, undefined, "the page takes over"); await A.stop();
await C.clearLibrary();

// The address it was opened with waits for the page.
await send("!open operalibre://connect?x=1"); await hear("App", "appUrlOpen"); await send("!pass 0"); same(got("appUrlOpen").map(x => x.url), ["operalibre://connect?x=1"], "an address waits"); same((await P.App.getLaunchUrl()).url, "operalibre://connect?x=1", "and can be asked for");
await hear("App", "appUrlOpen"); await send("!pass 0"); same(got("appUrlOpen").length, 1, "but is told once");
await send('!fold {"posture":"flat"}'); await send('!fold {"posture":"half-open"}'); await hear("DeviceFold", "change"); await send("!pass 0"); same(got("change"), [{ posture: "half-open" }], "of a fold only the last"); notes = []; await P.NativeTabs.hide(); ok(notes.includes("screen NativeTabs hide"), "screens are asked elsewhere");
{ const l = await P.App.addListener("appStateChange", d => heard.push(["left", plain(d)])); await send("!front"); await l.remove(); await send("!front"); await send("!pass 0"); same(got("left"), [{ isActive: true }], "a listener that left"); }

// Downloads: what the policy says is tested elsewhere.
const B = P.BackgroundDownloads; same(await no(B.enqueueBook({ jobId: "b1" })), "A job ID, title, and at least one file are required.", "nothing to fetch"); same(await no(B.getStatus({})), "A job ID is required.", "no job");
const enqueue = path => B.enqueueBook({ jobId: "b1", title: "One", serverOrigin: "https://h.example", files: [{ url: "https://h.example/api/books/b1/tracks/a/stream?token=t", path, label: "a", required: true }] });
same(await no(enqueue(`file://${dir}/documents/device-library/b1/a.m4b`)), "A background download file is invalid.", "downloads do not write to the device library");
await enqueue("file:///var/mobile/Containers/Data/Application/OLD/Documents/offline-media/server/book%201/a.m4b");
ok(existsSync(join(dir, "documents/offline-media/server/book 1")) && !existsSync(join(dir, "documents/server")), "a relocated download keeps the server and book folders inside offline media");
same(plain(await B.getActiveJobIds()), { jobIds: ["b1"] }, "active"); { const s = await B.getStatus({ jobId: "b1" }); ok(s.state === "running" && s.fraction === 0, "status", s); } await B.cancelBook({ jobId: "b1" }); same(plain(await B.getActiveJobIds()), { jobIds: [] }, "cancelled");

// Libro.fm. LibroDeviceResponseTests.swift is among these.
const L = o => P.LibroDevice.request(o); same(plain(await L({ action: "status" })), { connected: false, accounts: [], email: "" }, "no account"); same(await no(L({ action: "page", page: 1 })), "Connect the device account first.", "not connected"); same(await no(L({ action: "connect", email: "a@b", password: "" })), "Enter your Libro.fm email and password.", "no password"); same(await no(L({ action: "connect", email: "a@b", password: "wrong" })), "Libro.fm could not authorize this request. Reconnect the device account.", "a wrong one");
same(plain(await L({ action: "connect", email: " me@x.example ", password: "secret" })), { connected: true, email: "me@x.example" }, "connected, and no token goes to the page"); same(plain(await L({ action: "page", page: 1 })), { total_pages: 1, audiobooks: [{ isbn: "9780000000001", audiobook_info: { narrators: ["Narrator"] } }] }, "a page"); same(plain(await L({ action: "page", page: 2 })), { total_pages: 0, audiobooks: [] }, "an empty one");
for (const n of [3, 4, 5, 6]) same(await no(L({ action: "page", page: n })), "Unexpected Libro.fm response.", "answer " + n); same(await no(L({ action: "page", page: 7 })), "Libro.fm returned HTTP 302. Try again later.", "no redirect"); same(await no(L({ action: "page", page: 8 })), "The device operation could not finish. Check storage and retry.", "no network"); for (const n of [0, 201, 1.5]) same(await no(L({ action: "page", page: n })), "Invalid library page.", "page " + n);
same(plain(await L({ action: "m4b", isbn: "9780000000001" })), { unavailable: true }, "no m4b"); same(await no(L({ action: "manifest", isbn: "../../x/yz" })), "Invalid book identifier.", "a bad number"); await L({ action: "rename", email: "ME@x.example", nickname: " Me " }); same((await L({ action: "status" })).accounts.map(plain), [{ email: "me@x.example", nickname: "Me" }], "renamed"); same(await no(L({ action: "rename", email: "me@x.example", nickname: "x".repeat(81) })), "Use a nickname of at most 80 characters without control characters.", "too long");
await L({ action: "connect", email: "two@x.example", password: "s" }); same(await no(L({ action: "page", page: 1 })), "Choose a Libro.fm account.", "two accounts"); notes = []; await send("!asked"); ok(notes.every(n => /^asked https:\/\/libro\.fm\//.test(n)) && notes.some(n => n.includes("page=1 fixture-token")), "only Libro.fm sees the token"); await send("!locked 1"); same(await no(L({ action: "status" })), "Unlock this device to read the Libro.fm connection.", "locked"); await send("!locked 0");
await send('!accounts {"email":"old@x.example","token":"t"}'); same((await L({ action: "status" })).email, "old@x.example", "the entry of older apps"); await L({ action: "disconnect", email: "old@x.example" }); same((await L({ action: "status" })).connected, false, "disconnected"); same(await no(L({ action: "extract", folder: "../x" })), "Invalid download folder.", "a bad folder");

const folder = "libro-12345678-1234-1234-1234-123456789abc";
const part = await F.writeFile({ ...D, path: `offline-media/${folder}/part-001.m4b`, data: "AAEC", recursive: true });
same(plain(await L({ action: "extract", folder })), { files: [{ name: "part-001.m4b", path: part.uri }] }, "Libro.fm finds the downloaded part in offline media");

// Gifts.
const G = P.GiftImport, giftId = "gift_fixture_000001"; const epub = Buffer.from("book\n".repeat(500)), about = Buffer.from('{"version":1,"title":"Gift"}'); writeFileSync(join(dir, "make.py"), "import sys,zipfile\nz=zipfile.ZipFile(sys.argv[1],'w')\nz.write(sys.argv[2],'book.epub');z.write(sys.argv[3],'metadata.json');z.close()\n"); writeFileSync(join(dir, "e"), epub); writeFileSync(join(dir, "m"), about); execFileSync("python3", ["-I", join(dir, "make.py"), join(dir, "g.zip"), join(dir, "e"), join(dir, "m")]);
const zip = readFileSync(join(dir, "g.zip")), sha = b => createHash("sha256").update(b).digest("hex"), asset = (name, b, kind) => ({ name, size: b.length, sha256: sha(b), kind });
same(plain(await G.loadRecoveryState({ giftId })), { state: null }, "no state"); same(await no(G.compareAndSwapRecoveryState({ giftId, previous: null, next: "one" })), "Gift recovery storage unavailable.", "no record");
const lease = await G.acquireArchive({ giftId, create: true, maximumSize: zip.length }); same(lease.offset, 0, "a lease"); same((await G.appendArchive({ giftId, lease: lease.lease, offset: 0, data: zip.subarray(0, 100).toString("base64") })).offset, 100, "the first part"); same(await no(G.appendArchive({ giftId, lease: lease.lease, offset: 50, data: "AAAA" })), "Gift staging append failed.", "not twice");
// The page goes; another goes on where it was.
c = page(); P = c.Plugins; await send("!new"); const G2 = P.GiftImport, l2 = await G2.acquireArchive({ giftId, create: false, maximumSize: zip.length }); ok(l2.offset === 100 && l2.lease !== lease.lease && l2.prefixSha256 === sha(zip.subarray(0, 100)), "the next page goes on", l2); await G2.appendArchive({ giftId, lease: l2.lease, offset: 100, data: zip.subarray(100).toString("base64") });
same(await no(G2.verifyArchive({ giftId, lease: l2.lease, size: zip.length, sha256: "0".repeat(64) })), "Gift archive integrity check failed.", "a wrong archive"); await no(G2.releaseArchive({ giftId, lease: l2.lease })); Object.assign(l2, await G2.acquireArchive({ giftId, create: false, maximumSize: zip.length })); same(l2.offset, zip.length, "it is all there"); await G2.verifyArchive({ giftId, lease: l2.lease, size: zip.length, sha256: sha(zip) }); await G2.releaseArchive({ giftId, lease: l2.lease });
const done = await G2.extract({ giftId, assets: [asset("book.epub", epub), asset("metadata.json", about, "metadata")] }); same(plain(done), { directory: `device-library/gift-${giftId}`, metadataJson: about.toString() }, "unpacked"); same(readFileSync(join(dir, `documents/device-library/gift-${giftId}/book.epub`)).equals(epub), true, "whole"); same(plain(await G2.loadRecoveryState({ giftId })), { state: null }, "and nothing left behind");
app.stdin.end(); rmSync(dir, { recursive: true, force: true }); console.log(`${good} ok, ${bad} failed`); process.exit(bad ? 1 : 0);
