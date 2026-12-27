// Drives both apps as a phone's shell would: a made-up shell stands in for Capacitor's, notes what is asked of every plugin,
// answers like the Swift and Java sides and writes into the page what they write. See verify_lib.mjs for the arguments.
import path from "node:path"; import fs from "node:fs";
import { serve, browser } from "./verify_lib_settings.mjs"; import { png } from "./shelf_books.mjs"; import { heard, near, alike, alikeKept, apart } from "./compare_sound.mjs"; import { Engine, Car } from "./phone_engine.mjs";
const [react, blood, , , shots] = process.argv.slice(2);
let good = 0, bad = 0; const check = (out, n, ok, note = "") => { ok ? good++ : bad++; out.push(`${ok ? "ok  " : "FAIL"} ${n} ${ok ? "" : note}`); };
const LISTENS = ["addListener", "removeListener", "removeAllListeners"], BOTH = { Haptics: ["impact", "notification", "vibrate", "selectionStart", "selectionChanged", "selectionEnd"], StatusBar: ["setStyle", "setBackgroundColor", "show", "hide", "getInfo", "setOverlaysWebView"], ScreenOrientation: ["lock", "unlock", "orientation"], App: ["exitApp", "getInfo", "getState", "getLaunchUrl", "minimizeApp"], Share: ["canShare", "share"], LocalNotifications: ["createChannel", "schedule", "checkPermissions", "requestPermissions", "cancel", "getPending"], FilePicker: ["pickFiles", "copyFile", "checkPermissions", "requestPermissions"],
  Filesystem: ["readFile", "writeFile", "appendFile", "deleteFile", "mkdir", "rmdir", "readdir", "getUri", "stat", "rename", "copy", "downloadFile", "checkPermissions", "requestPermissions"], AppIcon: ["current", "select"], GiftImport: ["acquireArchive", "appendArchive", "verifyArchive", "releaseArchive", "cleanupArchive", "extract", "loadRecoveryState", "compareAndSwapRecoveryState"], BackgroundDownloads: ["enqueueBook", "getStatus", "getActiveJobIds", "cancelBook"], LibroDevice: ["request"] };
const PLUGINS = { android: BOTH, ios: { ...BOTH, NativeTabs: ["configure", "ground", "launchCoverShown", "hide", "reveal"], DeviceFold: ["getState"], NativeAudio: ["load", "play", "pause", "seek", "setRate", "setVolume", "setGain", "setSleepTimer", "getSleepTimer", "setNowPlaying", "getRecoveryState", "getAdoptableSession", "stop"], CarPlayBridge: ["setReadingStreakScope", "setReadingStreakLedger", "takeWidgetResume", "setLibrary", "clearLibrary", "stopPlayback", "getState", "acknowledgeSessions"] } };
// The files of a phone: folders and bytes by path, with the refusals of Capacitor's plugin. `full` refuses every write.
class Disk {
  constructor() { this.all = new Map([["", null]]); this.full = false; }
  at({ path = "", directory }) { return `${directory ?? ""}/${path}`.replace(/\/+$/, ""); }
  get(how) { const k = this.at(how); if (!this.all.has(k)) throw Error("File does not exist."); return [k, this.all.get(k)]; }
  grow(k, deep) { const up = k.slice(0, k.lastIndexOf("/")); if (!up || !up.includes("/") || this.all.has(up)) return; if (!deep) throw Error("Parent folder doesn't exist."); this.grow(up, true); this.all.set(up, null); }
  put(how, bytes) { if (this.full) throw Error("No space left on device"); const k = this.at(how); this.grow(k, how.recursive); this.all.set(k, { bytes, at: Date.now() }); return { uri: `file://${k}` }; }
  told(k) { const f = this.all.get(k); return { name: k.split("/").pop(), type: f ? "file" : "directory", size: f?.bytes.length ?? 0, ctime: f?.at ?? 0, mtime: f?.at ?? 0, uri: `file://${k}` }; }
  under(k) { return [...this.all.keys()].filter(x => x.startsWith(`${k}/`)); }
  async do(what, how) {
    switch (what) {
      case "stat": return this.told(this.get(how)[0]);
      case "getUri": return { uri: `file://${this.at(how)}` };
      case "readFile": { const [, f] = this.get(how); if (!f) throw Error("File does not exist."); return { data: f.bytes.toString(how.encoding ? "utf8" : "base64") }; }
      case "writeFile": return this.put(how, Buffer.from(how.data, how.encoding ? "utf8" : "base64"));
      case "appendFile": { const old = this.all.get(this.at(how))?.bytes ?? Buffer.alloc(0); return this.put(how, Buffer.concat([old, Buffer.from(how.data, how.encoding ? "utf8" : "base64")])); }
      case "deleteFile": { const [k] = this.get(how); this.all.delete(k); return; }
      case "mkdir": { const k = this.at(how); if (this.all.has(k)) { if (how.recursive) return; throw Error("Directory exists"); } if (this.full) throw Error("No space left on device"); this.grow(k, how.recursive); this.all.set(k, null); return; }
      case "rmdir": { const [k] = this.get(how), l = this.under(k); if (l.length && !how.recursive) throw Error("Folder is not empty"); for (const x of [...l, k]) this.all.delete(x); return; }
      case "readdir": { const [k] = this.get(how); return { files: this.under(k).filter(x => !x.slice(k.length + 1).includes("/")).map(x => this.told(x)) }; }
      case "rename": case "copy": { const [k] = this.get({ path: how.from, directory: how.directory }), to = this.at({ path: how.to, directory: how.toDirectory ?? how.directory }); this.grow(to, false); for (const x of [k, ...this.under(k)]) { this.all.set(to + x.slice(k.length), this.all.get(x)); if (what === "rename") this.all.delete(x); } return { uri: `file://${to}` }; }
      case "downloadFile": { const r = await fetch(how.url.replace("books.lan", "127.0.0.1"), { headers: how.headers }); if (!r.ok) throw Error(`HTTP ${r.status}`); this.put(how, Buffer.from(await r.arrayBuffer())); return { path: this.at(how) }; }
    }
  }
}
// The phone's own downloader. A job stands still at `at` until it is told to go on: `step(share)` moves it, `finish()` puts
// the files in place, all but those `lacks` fits, and `fail(why)` ends it. It outlives the page, as the real one does.
class Downloads {
  constructor(disk) { this.jobs = new Map(); this.disk = disk; this.auto = true; this.lacks = null; }
  step(share) { for (const j of this.jobs.values()) if (j.state !== "completed") { j.state = "running"; j.fraction = share; } }
  finish() { for (const j of this.jobs.values()) if (/queued|running/.test(j.state)) this.end(j); }
  fail(why) { for (const j of this.jobs.values()) if (/queued|running/.test(j.state)) { j.state = "failed"; j.error = why; } }
  end(j) { for (const f of j.files) if (!this.lacks?.test(f.path)) this.disk.put({ path: f.path.replace("file://DATA/", ""), directory: "DATA", recursive: true }, Buffer.from(f.path.endsWith("sync.json") ? this.map ?? '{"fragments":[{}]}' : f.path.includes("cover") ? png(20, 20, [90, 120, 90]) : this.sound?.(f) ?? f.url)); j.state = "completed"; j.fraction = 1; }
  do(what, how) {
    const j = this.jobs.get(how.jobId);
    if (what === "enqueueBook") { if (!how.files?.length) throw Error("A job ID, title, and at least one file are required."); if (/queued|running/.test(j?.state)) return; const x = { ...how, state: "queued", fraction: 0 }; this.jobs.set(how.jobId, x); if (this.disk.full) { x.state = "failed"; x.error = "There is not enough free space for this book."; } else if (this.auto) this.end(x); return; }
    if (what === "getActiveJobIds") return { jobIds: [...this.jobs].filter(x => /queued|running/.test(x[1].state)).map(x => x[0]) };
    if (what === "getStatus") { if (!j) throw Error("The background download was not found."); const { state, fraction, error } = j; return { state, fraction, ...(error && { error }) }; }
    if (what === "cancelBook") { this.jobs.delete(how.jobId); return; }
  }
}
// One phone: what is on it outlives the page. `answers` replaces what a method says, by "Plugin.method".
export class Phone {
  lost = [];
  constructor(o) { Object.assign(this, { platform: "ios", device: "iphone", fold: { posture: "unknown" }, answers: {}, without: [] }, o); this.log = []; this.fails = new Set(o.fails ?? []); this.icon = "Fern"; this.disk = new Disk(); this.downloads = new Downloads(this.disk); if (o.avplayer) { this.engine = new Engine(this, o.avplayer); this.car = new Car(this); } this.prepare?.(this); this.turned = "portrait-primary"; }
  headers() { return Object.entries(PLUGINS[this.platform]).filter(([n]) => !this.without.includes(n)).map(([name, l]) => ({ name, methods: [...l.map(name => ({ name, rtype: "promise" })), { name: "addListener", rtype: "callback" }, { name: "removeListener" }, { name: "removeAllListeners", rtype: "promise" }] })); }
  async call(name, method, how) {
    const id = `${name}.${method}`; this.log.push([id, how ?? {}]); if (this.fails.has(name) || this.fails.has(id)) throw Error(`${name} refused`);
    const own = this.answers[id]; if (own) return typeof own === "function" ? await own(how, this) : own;
    if (name === "NativeAudio" && this.engine) return this.engine.do(method, how ?? {}) ?? null;
    if (name === "CarPlayBridge" && this.car) return this.car.do(method, how ?? {}) ?? null;
    if (name === "Filesystem") return await this.disk.do(method, how ?? {}) ?? null;
    if (name === "BackgroundDownloads") return this.downloads.do(method, how ?? {}) ?? null;
    // `picks` are the files the listener chooses next, or the words of a refusal; `from` holds what is in them.
    if (id === "FilePicker.pickFiles") { if (typeof this.picks === "string" || !this.picks) throw Error(this.picks ?? "pickFiles canceled."); return { files: this.picks.map(([name, bytes, more]) => { const path = `file:///picked/${name}`; (this.from ??= {})[path] = bytes; return { name, path, mimeType: "", size: bytes.length, ...more }; }) }; }
    if (id === "FilePicker.copyFile") { if (!this.from?.[how.from]) throw Error("The file does not exist."); this.disk.put({ path: how.to.replace("file://DATA/", ""), directory: "DATA" }, this.from[how.from]); return; }
    if (name === "GiftImport") return await this.gifts?.do(method, how ?? {}) ?? null;
    if (this.more?.[id]) return this.more[id](how, this);
    return ({ "AppIcon.current": () => ({ name: this.icon }), "AppIcon.select": () => ({ name: this.icon = how.name }), "ScreenOrientation.orientation": () => ({ type: this.turned }), "DeviceFold.getState": () => this.fold, "CarPlayBridge.getState": () => ({ connected: false, sessions: "[]" }), "CarPlayBridge.stopPlayback": () => ({ connected: false, sessions: "[]" }), "App.getInfo": () => ({ version: "1.0", build: "1", id: "x", name: "OperaLibre" }), "App.getState": () => ({ isActive: true }), "LocalNotifications.checkPermissions": () => ({ display: "denied" }), "LocalNotifications.requestPermissions": () => ({ display: "denied" }) })[id]?.() ?? null;
  }
}
// The page's side of the shell. `$tell(plugin, event, data)` says that something happened.
const shell = ({ platform, headers, device }) => {
  const root = () => document.documentElement, hears = {}; let n = 0, shown = false, inset = false; globalThis.CapacitorCustomPlatform = { name: platform, plugins: {} };
  // A page of the app counts as safe, and one from a made-up name does not.
  crypto.randomUUID ??= () => "10000000-1000-4000-8000-100000000000".replace(/[018]/g, c => (+c ^ crypto.getRandomValues(new Uint8Array(1))[0] & 15 >> +c / 4).toString(16));
  if (device === "ipad") { Object.defineProperty(navigator, "maxTouchPoints", { value: 5 }); Object.defineProperty(navigator, "platform", { value: "MacIntel" }); }
  // Nor has it a lock for the screen, so a made-up one says when it is asked for and let go.
  navigator.wakeLock ?? Object.defineProperty(navigator, "wakeLock", { value: { async request(kind) { await __phone("WakeLock", "request", { kind }); const x = new EventTarget(); x.released = false; x.release = async () => { if (x.released) return; x.released = true; await __phone("WakeLock", "release", {}); x.dispatchEvent(new Event("release")); }; return x; } } });
  // The system ends a page without a word to it.
  for (const n of ["pagehide", "visibilitychange", "beforeunload", "freeze"]) addEventListener(n, e => { if (globalThis.$dead) e.stopImmediatePropagation(); }, true);
  globalThis.$tell = (plugin, event, data) => { for (const f of Object.values(hears[`${plugin}.${event}`] ?? {})) f(data); };
  // What NativeTabs.swift writes into the page when the bar comes or goes.
  const tabs = how => {
    if (!inset) { inset = true; root().style.setProperty("--native-home-inset", device === "ipad" ? "20px" : "34px"); }
    if (how.visible === shown) return; shown = how.visible; if (device === "ipad") { root().style.setProperty("--native-tabs-top", shown ? "50px" : "0px"); root().classList.toggle("floating-tabs", shown); } else dispatchEvent(new CustomEvent("operalibre:viewportchange", { detail: { width: innerWidth, height: innerHeight } }));
  };
  globalThis.Capacitor = { getPlatform: () => platform, PluginHeaders: headers, convertFileSrc: x => x.replace(/^file:\/\//, `${location.origin}/_capacitor_file_`),
    nativePromise: async (name, method, how) => { const r = await __phone(name, method, how ?? {}); if (r.bad) throw Object.assign(Error(r.bad), { code: r.code }); if (name === "NativeTabs" && method === "configure") tabs(how); return r.good ?? undefined; },
    nativeCallback: (name, method, how, f) => { const id = `cb${++n}`; if (method === "addListener") { (hears[`${name}.${how.eventName}`] ??= {})[id] = f; __phone(name, `listens to ${how.eventName}`, {}); } else if (method === "removeListener") delete hears[`${name}.${how.eventName}`]?.[how.callbackId]; return id; } };
};
// The height of the small player is measured where it is shown; React shows it for a moment first when it opens on the player.
const page = ([hide, drop]) => { const skip = new Set(hide.flatMap(h => [...document.querySelectorAll(h)])), none = new Set(drop.flatMap(h => [...document.querySelectorAll(h)])), sorted = s => s.split(/;(?![^(]*\))/).map(x => x.trim().replace(/^(--launch-elapsed:).*/, "$1 T")).map(x => x.replace(/\d+\.\d{4,}(?=px|$)/g, y => `${+(+y).toFixed(3)}`)).filter(Boolean).filter(x => !(x.startsWith("--mini-player-height") && document.querySelector("main.tab-reading"))).sort().join("; "), w = n => { if (n.nodeType === 3) return n.data; if (n.nodeType !== 1 || none.has(n)) return ""; if (skip.has(n)) return "\n<left out>";
    const a = [...n.attributes].filter(x => x.name !== "value" && x.name !== "checked" && !(x.name === "style" && !sorted(x.value)) && !(x.name === "type" && n.tagName === "INPUT" && x.value === "text")).map(x => ` ${x.name}="${(x.name === "style" ? sorted(x.value) : x.value).replace(/^(data:image\/jpeg|blob:).*/s, "PICTURE").replace(/^.*(\/_capacitor_file_DATA\/(cover-cache|offline-media)|\/api\/books\/[^/]+\/cover).*/, y => globalThis.$covers ? y : "COVER").replace(/_r_\w+?_/g, "_r_").replace(" is-instant", "")}"`).sort().join("");
    const typed = n.type === "checkbox" ? n.checked : n.value;
    return `\n<${n.tagName.toLowerCase()}${a}${"value" in n && n.tagName !== "LI" && n.tagName !== "BUTTON" ? ` =${typed}` : ""}${n === document.activeElement ? " FOCUS" : ""}>${[...n.childNodes].map(w).join("")}</>`; };
  let root = document.getElementById("root"); const only = root.firstElementChild; if (root.children.length === 1 && only.getAttribute("style") === "display: contents;") root = only;
  const h = document.documentElement, outer = [...h.attributes].map(x => ` ${x.name}="${x.name === "data-launch-handoff" ? "T" : x.name === "class" ? x.value.split(/\s+/).filter(Boolean).sort().join(" ") : x.name === "style" ? sorted(x.value) : x.value}"`).filter(x => x !== ' style=""').sort().join(""), beside = [...document.body.children].filter(x => x.id !== "root" && x.tagName !== "SCRIPT").map(w).join("");
  return `<html${outer}>${[...root.childNodes].map(w).join("")}${beside}`; };
const quiet = ([ms, limit]) => new Promise(done => { const from = performance.now(); let t = setTimeout(end, ms); const most = setTimeout(end, limit), eye = new MutationObserver(() => { clearTimeout(t); t = setTimeout(end, ms); }); function end() { if (performance.now() - from < limit && (globalThis.$asking || !document.querySelector("main") || document.querySelector('.native-launch-cover, [style*="display: none !important"], .cover-art-pending, .cover-art-frame:not(.is-loaded)') || [...document.images].some(x => !x.complete) || document.getAnimations().some(x => x.playState === "running" && x.effect.getComputedTiming().endTime !== Infinity))) { t = setTimeout(end, ms); return; } clearTimeout(t); clearTimeout(most); eye.disconnect(); done(); } eye.observe(document, { subtree: true, childList: true, attributes: true, characterData: true }); });
const waiting = []; const [part, parts] = (process.env.PART ?? "1/1").split("/").map(Number); let nth = 0;
export function scenario(name, o) { if (nth++ % parts === part - 1 && (!process.env.ONLY || new RegExp(process.env.ONLY).test(name))) waiting.push([name, o]); }
// The calls since the last look, those of one plugin in their order. Listening is not a call. Of the words to the bar only
// those count that show or hide it, and the last: React sends each change by itself, with the colours of the page before.
// When the picture held over the page is lifted is a race, so those calls are only counted at the end.
const asked = (phone, leave, clean) => {
  const by = {}; phone.lifted ??= 0; phone.asked ??= {}; for (const [id] of phone.log) phone.asked[id] = (phone.asked[id] ?? 0) + 1;
  for (const [id, how] of phone.log.splice(0)) { if (id === "NativeTabs.reveal") phone.lifted++; else if (id === "NativeTabs.ground" && phone.ground === how.chrome) continue; else if (id === "NativeTabs.ground") { phone.ground = how.chrome; (by.NativeTabs ??= []).push(`${id} ${how.chrome}`); } else if (!leave.some(l => l.test(l.source.includes(" ") ? `${id} ${JSON.stringify(how)}` : id)) && !id.includes("listens")) (by[id.split(".")[0]] ??= []).push(clean(`${id} ${JSON.stringify(how, (k, v) => k === "at" && v > 1e12 ? "NOW" : k === "data" && v?.length > 80 ? `${v.length} letters` : v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort()) : v)}`)); }
  if (by.NativeTabs) { const words = by.NativeTabs.filter(x => x.includes(".configure")), shows = x => /"visible":true/.test(x); by.NativeTabs = [...words.filter((x, i, l) => i === l.length - 1 || (i && shows(x) !== shows(l[i - 1]) && shows(x) !== shows(l.at(-1)))), ...new Set(by.NativeTabs.filter(x => !x.includes(".configure")))].sort(); }
  return Object.keys(by).sort().flatMap(k => by[k]);
};
// In `store`, ORIGIN is the server's address and KEY the name under which things are kept for it.
// `disk` compares the phone's files too, but for those it `skip`s, and `covers` where pictures come from.
// What is kept under names that `forget` fits is not compared.
// With `updates` one phone goes from React's app to this one at the step that is `update`, or from this one "back" to React's,
// and keeps all it has; the other phone stays with React's.
// `safe` leaves the page at an address that browsers trust, which seals and signatures need. `tidy` takes out of all that is
// compared what is drawn by lot, and `before` readies a page that is not open yet.
// `looks` counts how often the phone's folders and files are looked at, which is to be no more often than React does it.
// `also` tells more about the page, to be compared after every step.
// `phone` says what it is; `leave` which calls and `ignore` which requests are not compared, `hide` which elements.
export const update = async p => { p.$swap?.(); await p.reload(); };
const clean0 = (b, s) => b.clean(s);
async function run(name, { phone = {}, api = {}, store = {}, steps = [], width = 390, height = 844, calm = true, hide = [], drop = [], ignore = [], leave = [], settle = 5, limit = 8000, car, alone, init, disk, covers, forget, sound, diary, updates, also, tidy = x => x, safe, before, looks }, out) {
  const both = await Promise.all([react, blood].map(async (dist, side) => {
    const made = await serve(updates && side && updates !== "back" ? react : dist, { "GET /api/health": [200, { ok: true, ready: true, serverId: "srv-1" }], ...(typeof api === "function" ? api() : api) }), c = await browser.newContext({ viewport: { width, height }, hasTouch: true, reducedMotion: calm ? "reduce" : "no-preference" }), wrong = [], it = new Phone(phone), s = { ...made, url: safe ? made.url : made.url.replace("127.0.0.1", "books.lan") }; // The apps refuse an address that means the phone itself.
    await c.exposeFunction("__phone", async (n, m, how) => { try { return { good: await it.call(n, m, how) }; } catch (e) { return { bad: e.message, code: e.code }; } });
    await c.route(/\/_capacitor_file_/, r => { const f = it.disk.all.get(decodeURIComponent(new URL(r.request().url()).pathname.split("_capacitor_file_")[1])); if (!f) return r.fulfill({ status: 404 }); const all = f.bytes, w = /bytes=(\d+)-(\d*)/.exec(r.request().headers().range ?? ""); if (!w || +w[1] >= all.length) return r.fulfill({ body: all, headers: { "accept-ranges": "bytes" } }); const a = +w[1], b = Math.min(w[2] ? +w[2] : all.length - 1, all.length - 1); r.fulfill({ status: 206, body: all.subarray(a, b + 1), headers: { "accept-ranges": "bytes", "content-range": `bytes ${a}-${b}/${all.length}`, "content-length": `${b + 1 - a}`, "access-control-expose-headers": "content-range" } }); });
    const p = await c.newPage(); p.$phone = it; p.$server = s; p.on("pageerror", e => /localStorage/.test(e) || wrong.push(String(e))); p.setDefaultTimeout(4000); const clean = x => tidy(x).replaceAll(s.url, "ORIGIN").replace(RegExp(`(?<!\\w)${new URL(s.url).port}(?!\\w)`, "g"), "PORT").replace(/(operalibre|jellyfin)-[0-9a-f]{8}(?!-[0-9a-f]{4}-)/g, "$1-KEY").replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "UUID");
    it.tell = (...x) => p.evaluate(x => globalThis.$tell?.(...x), x).catch(() => {});
    await p.addInitScript(shell, { platform: it.platform, headers: it.headers(), device: it.device });
    await p.addInitScript(o => { const real = fetch; globalThis.$asking = 0; globalThis.fetch = async (...x) => { $asking++; try { return await real(...x); } finally { setTimeout(() => $asking--, 20); } }; if (!localStorage.getItem("seeded")) { let h = 0x811c9dc5; for (const c of `operalibre:${location.origin}`) h = Math.imul(h ^ c.charCodeAt(0), 0x01000193) >>> 0; const own = x => x.replaceAll("ORIGIN", location.origin).replaceAll("KEY", `operalibre-${h.toString(16).padStart(8, "0")}`); for (const [k, v] of Object.entries(o)) localStorage.setItem(own(k), own(v)); localStorage.setItem("seeded", "1"); } }, store);
    if (init) await p.addInitScript(init); if (covers) await p.addInitScript(() => { globalThis.$covers = true; }); if (updates && side) p.$swap = () => made.change(updates === "back" ? react : blood);
    if (before) await before(p, side); await p.goto(s.url); return { p, s, c, clean, wrong, it };
  }));
  // `alone` lets each app go its own way for as long as it likes, and asks only what it lost.
  if (alone) { await Promise.all(both.map(({ p, it, s }, i) => Promise.resolve(alone(p, it, s, i)).catch(e => { it.lost.push(`stopped: ${e.message.split("\n")[0]}`); if (process.env.STEPS) console.log(it.log.slice(-15).map(x => `${x[0]} ${JSON.stringify(x[1]).slice(0, 150)}`).join("\n"), s.asked.length, s.asked.slice(-15).map(x => `\n${x[0]} ${x[1]} ${(x[2] ?? "").slice(0, 200)}`).join("")); }).then(() => { const l = it.lost; if (i) check(out, `${name}: no place lost`, !l.length, `\n  ${l.join("\n  ")}`); else out.push(`     React in ${name}: ${l.length ? l.join("\n         ") : "no place lost"}`); }))); for (const { c, s, it } of both) { it.engine?.end(); await c.close(); s.stop(); } return; }
  for (const [label, act] of [["at the start", null], ...steps]) {
    const got = await Promise.all(both.map(async ({ p, clean, wrong, it }) => {
      if (act) await act(p).catch(e => wrong.push(`${label}: ${e.message.split("\n")[0]}`));
      let last = ""; for (let i = 0; i < 40 && !last; i++) last = await p.evaluate(quiet, [settle * 40, limit]).then(() => p.evaluate(page, [hide, drop])).catch(() => p.waitForTimeout(50));
      if (also) last += `\n${await also(p).catch(e => `cannot be asked: ${e.message.split("\n")[0]}`)}`;
      return [clean(last ?? ""), asked(it, leave, clean)];
    }));
    if (process.env.DUMP) got.forEach((x, i) => fs.writeFileSync(path.join(process.env.DUMP, `${name} ${label} ${i ? "blood" : "react"}`.replace(/[^\w ]/g, "").replaceAll(" ", "_")), `${x[0]}\n${x[1].join("\n")}`));
    const [a, b] = got.map(x => (both[0].it.engine ? x[0].replace(/--scrub-progress: [\d.]+%/g, "--scrub-progress") : x[0]).split("\n")), first = sound ? near(a, b, both[0].it.engine ? 3.01 : 2.01) : a.findIndex((x, i) => x !== b[i]), at = first < 0 ? a.length : first;
    check(out, `${name}: ${label}`, sound ? first < 0 : got[0][0] === got[1][0], `\n  React ${a.slice(Math.max(0, at - 1), at + 3).join("\n        ")}\n  Blood ${b.slice(Math.max(0, at - 1), at + 3).join("\n        ")}`);
    const [x, y] = got.map(g => g[1]); check(out, `${name}: ${label}, asks the same of the phone`, x.join("\n") === y.join("\n"), `\n  only React ${x.filter(k => !y.includes(k)).join("\n             ")}\n  only Blood ${y.filter(k => !x.includes(k)).join("\n             ")}\n  ${x.length} and ${y.length}`);
    // How AVPlayer and the car stand, and that it was not asked to begin again more often than React asks.
    if (both[0].it.engine) { const l = both.map(({ it, clean }) => [...it.engine.lines(), ...it.car.lines(car)].map(clean)), k = near(...l, 3.01), n = both.map(({ it }) => it.engine.log.splice(0)); check(out, `${name}: ${label}, AVPlayer and the car`, k < 0, both[0].wrong.length ? "" : l[0][k]?.startsWith("{") && l[1][k]?.startsWith("{") ? `\n  ${apart(...l.map(x => JSON.parse(x[k]))).join("\n  ")}` : `\n  React ${l[0][k]}\n  Blood ${l[1][k]}`); const loads = n.map(x => x.filter(y => y[0] === "load").length); check(out, `${name}: ${label}, loads no more often`, loads[1] <= loads[0], `${loads}`); if (process.env.DUMP) n.forEach((x, i) => fs.writeFileSync(path.join(process.env.DUMP, `${name} ${label} engine ${i ? "blood" : "react"}`.replace(/[^\w ]/g, "").replaceAll(" ", "_")), clean0(both[i], [...x.map(y => `${y[0]} ${JSON.stringify(y[1], (k, v) => k === "queue" ? v.map(q => q.trackId).join() : v)}`), ...l[i]].join("\n")))); }
    if (shots) for (const [i, k] of ["react", "blood"].entries()) await both[i].p.screenshot({ path: path.join(shots, `${name} ${label} ${k}.png`.replaceAll(" ", "-")) });
  }
  check(out, `${name}: the picture held over the page is lifted, and no more often`, both[1].it.lifted <= both[0].it.lifted && !both[1].it.lifted === !both[0].it.lifted, `${both[0].it.lifted} and ${both[1].it.lifted}`);
  if (looks) { const n = both.map(({ it }) => ["readdir", "stat"].reduce((n, k) => n + (it.asked[`Filesystem.${k}`] ?? 0), 0)); check(out, `${name}: looks at the phone's files no more often`, n[1] <= n[0], `${n[0]} and ${n[1]}`); out.push(`     ${name}, looks at files: React ${n[0]}, Blood ${n[1]}`); }
  if (disk) { const l = both.map(({ it, clean }) => [...it.disk.all].filter(([k, f]) => !disk.skip?.test(k)).map(([k, f]) => clean(`${k} ${!f ? "folder" : /library-.*json$/.test(k) ? JSON.stringify(JSON.parse(f.bytes).books) : `${f.bytes.length} ${f.bytes.subarray(0, 60).toString("latin1").replace(/[^ -~]/g, ".")}`}`)).sort()); check(out, `${name}: leaves the same files`, l[0].join() === l[1].join(), `\n  only React ${l[0].filter(x => !l[1].includes(x)).join("\n             ").slice(0, 900)}\n  only Blood ${l[1].filter(x => !l[0].includes(x)).join("\n             ").slice(0, 900)}`); }
  if (process.env.CALLS) out.push(`     ${name}, calls: ${both.map(({ it }) => Object.values(it.asked).reduce((a, b) => a + b, 0)).join(" and ")}`);
  if (process.env.PUTS) for (const [i, { s, clean }] of both.entries()) for (const x of s.asked.filter(x => x[0] === "PUT" || /rating|auth.me|Sessions|UserPlayed/.test(x[1]))) out.push(`     ${i ? "Blood" : "React"} ${clean(x[1])} ${x[2]}`);
  if (sound) { await both[0].p.waitForTimeout(1700); alike(check, out, name, both, ignore, diary); alikeKept(check, out, name, await Promise.all(both.map(({ p, clean }) => p.evaluate(() => Object.fromEntries(Object.entries(localStorage))).then(o => Object.fromEntries(Object.entries(o).filter(x => !forget?.test(x[0])).map(x => x.map(clean))))))); } else {
  const list = both.map(({ s, clean }) => [...new Set(s.asked.filter(x => !x[1].includes("/cover") && !ignore.some(l => l.test(x[1]))).map(x => clean(JSON.stringify(x))))].sort());
  check(out, `${name}: asks the same of the server`, list[0].join() === list[1].join(), `\n  only React ${list[0].filter(x => !list[1].includes(x)).join("\n             ")}\n  only Blood ${list[1].filter(x => !list[0].includes(x)).join("\n             ")}`);
  const kept = await Promise.all(both.map(({ p, clean }) => p.evaluate(() => Object.entries(localStorage).filter(x => !x[0].startsWith("operalibre.games.chapter")).sort().map(x => x.join(" = "))).then(l => l.filter(x => !forget?.test(x)).map(x => clean(x).replace(/\d{4}-\d\d-\d\dT[\d:.]+Z/g, y => Math.abs(Date.parse(y) - Date.now()) < 864e5 ? "NOW" : y).replace(/"[0-9a-f]{32}"/g, "\"ID\""))))); check(out, `${name}: keeps the same`, kept[0].join() === kept[1].join(), `\n  only React ${kept[0].filter(x => !kept[1].includes(x)).join("\n             ")}\n  only Blood ${kept[1].filter(x => !kept[0].includes(x)).join("\n             ")}`);
  }
  for (const [i, k] of ["React", "Blood"].entries()) if (both[i].wrong.length) check(out, `${name}: no errors in ${k}`, false, both[i].wrong.join("; "));
  for (const { c, s, it } of both) { it.engine?.end(); await c.close(); s.stop(); }
}
export const signed = { "operalibre.serverUrl": "ORIGIN", "operalibre.serverIdentityUrl": "ORIGIN", "operalibre.serverType": "operalibre", "operalibre.serverId": "srv-1", "operalibre.credentials.v2": '{"ORIGIN":{"token":"t","mediaToken":"m"}}' };
export async function done() {
  const outs = waiting.map(() => []); let next = 0;
  await Promise.all(Array.from({ length: +(process.env.AT_ONCE ?? 6) }, async () => { while (next < waiting.length) { const i = next++; await run(...waiting[i], outs[i]).catch(e => check(outs[i], `${waiting[i][0]}: runs`, false, e.message)); } }));
  for (const o of outs) console.log(o.join("\n")); await browser.close(); console.log(`${good} ok, ${bad} failed`); process.exit(bad ? 1 : 0);
}
