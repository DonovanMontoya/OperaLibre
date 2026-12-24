// Drives the React app and this one side by side against the same made-up server, and compares the pages after each step.
// The verify_*.mjs scripts beside this one hold the scenarios: node verify_X.mjs REACT_DIST BLOOD_DIST NODE_MODULES CHROMIUM [SHOTS_FOLDER]
// ONLY=pattern runs the scenarios whose name fits it, PART=1/3 a third of them; AT_ONCE says how many run side by side (7).
import { createRequire } from "node:module"; import http from "node:http"; import fs from "node:fs"; import path from "node:path";
const [react, blood, modules, exe, shots] = process.argv.slice(2), { chromium } = createRequire(path.resolve(modules) + "/")("playwright");
const TYPES = { html: "text/html", js: "text/javascript", css: "text/css", wasm: "application/wasm", json: "application/json", woff2: "font/woff2", png: "image/png", webmanifest: "application/manifest+json" };
let good = 0, bad = 0; const check = (out, n, ok, note = "") => { ok ? good++ : bad++; out.push(`${ok ? "ok  " : "FAIL"} ${n} ${ok ? "" : note}`); };
// What the React app asks for parts that are not here yet. Every script that leaves something out says so at its end.
const left_out = new Set(), LATER = [/^\/api\/experimental-features\//, /^\/api\/profile\/wrapped/, /^\/api\/jobs/, /^\/api\/books\/[^/]+\/(rating|chapter-notes)$/];
// One server per app and scenario. `api` answers "METHOD /path" with [status, body, headers] or a function of the request.
// An answer with an ETag that the asker already has is sent as 304.
export async function serve(dist, api) {
  // Only files that are there now, by the address each one has: a request never becomes a path.
  const files = new Map(fs.readdirSync(dist, { recursive: true, withFileTypes: true }).filter(e => e.isFile()).map(e => path.join(e.parentPath, e.name)).map(f => ["/" + path.relative(dist, f).split(path.sep).join("/"), f]));
  const asked = [], s = http.createServer((q, r) => { let b = ""; q.on("data", d => b += d).on("end", async () => {
    const u = q.url.split("?")[0], f = files.get(u === "/" ? "/index.html" : u);
    if (!u.startsWith("/api/") && f) { r.writeHead(200, { "content-type": TYPES[f.split(".").pop()] ?? "text/plain" }); return r.end(fs.readFileSync(f)); }
    asked.push([q.method, q.url, b, q.headers.authorization ?? null, q.headers["content-type"] ?? null, q.headers["if-none-match"] ?? null]);
    const picture = u.endsWith("/cover"), known = Object.entries(api).find(([k]) => k === `${q.method} ${u}`)?.[1] ?? (picture && api.covers);
    let x = known || [404, { message: "Not here" }]; if (typeof x === "function") x = await x({ body: b ? JSON.parse(b) : null, url: q.url, asked, nth: asked.filter(a => a[0] === q.method && a[1] === q.url).length }); if (x === "drop") return q.socket.destroy();
    const h = { "content-type": picture ? "image/png" : "application/json", ...x[2] }; if (h.ETag && h.ETag === q.headers["if-none-match"]) { r.writeHead(304, { ETag: h.ETag }); return r.end(); }
    // Sound is fetched in pieces.
    const part = Buffer.isBuffer(x[1]) && /^bytes=(\d+)-(\d*)$/.exec(q.headers.range ?? ""); if (part) { const all = x[1], from = +part[1], to = Math.min(part[2] ? +part[2] : all.length - 1, all.length - 1); r.writeHead(206, { ...h, "content-range": `bytes ${from}-${to}/${all.length}`, "accept-ranges": "bytes", "content-length": to - from + 1 }); return r.end(all.subarray(from, to + 1)); }
    r.writeHead(x[0], h); r.end(typeof x[1] === "string" || Buffer.isBuffer(x[1]) ? x[1] : JSON.stringify(x[1])); }); });
  await new Promise(done => s.listen(0, "127.0.0.1", done)); return { asked, url: `http://127.0.0.1:${s.address().port}`, stop: () => { s.closeAllConnections(); s.close(); } };
}
// The page without what may differ: attribute order, adjoining pieces of text, React's wrapper, the numbers in its ids and
// whether a picture came within a fifth of a second. Pictures out of sight are loaded too, so that all of them are there.
const shown = hide => { const skip = new Set(hide.flatMap(h => [...document.querySelectorAll(h)])), w = n => { if (n.nodeType === 3) return n.data; if (n.nodeType !== 1) return ""; if (skip.has(n)) return "\n<left out>";
    const a = [...n.attributes].filter(x => x.name !== "value" && !(x.name === "style" && !x.value) && !(x.name === "type" && n.tagName === "INPUT" && x.value === "text")).map(x => ` ${x.name}="${x.value.replace(/_r_\w+?_/g, "_r_").replace(" is-instant", "")}"`).sort().join("");
    const typed = n.type === "checkbox" ? n.checked : n.value;
    return `\n<${n.tagName.toLowerCase()}${a}${"value" in n && n.tagName !== "LI" && n.tagName !== "BUTTON" ? ` =${typed}` : ""}${n === document.activeElement ? " FOCUS" : ""}>${n.tagName === "TEXTAREA" ? "" : [...n.childNodes].map(w).join("")}</>`; };
  let root = document.getElementById("root"); const only = root.firstElementChild; if (root.children.length === 1 && only.getAttribute("style") === "display: contents;") root = only;
  const outer = [...document.documentElement.attributes].map(x => ` ${x.name}="${x.value}"`).sort().join(""), beside = [...document.body.children].filter(x => x.id !== "root" && x.tagName !== "SCRIPT").map(w).join("");
  return `<html${outer}>${[...root.childNodes].map(w).join("")}${beside}`; };
const quiet = ([ms, limit]) => new Promise(done => { const from = performance.now(); let t = setTimeout(end, ms); const most = setTimeout(end, limit), eye = new MutationObserver(() => { clearTimeout(t); t = setTimeout(end, ms); }); function end() { if (performance.now() - from < limit && (globalThis.$asking || document.documentElement.dataset.webShelfResize || !document.querySelector("main:not(.startup-shell)") || [...document.images].some(x => !x.complete) || document.getAnimations().some(x => x.playState === "running" && x.effect.getComputedTiming().endTime !== Infinity))) { t = setTimeout(end, ms); return; } clearTimeout(t); clearTimeout(most); eye.disconnect(); done(); } eye.observe(document, { subtree: true, childList: true, attributes: true, characterData: true }); });
export const browser = await chromium.launch({ executablePath: exe, args: ["--blink-settings=lazyLoadEnabled=false"] }); const DEFAULTS = { "GET /api/health": [200, { ok: true, ready: true, serverId: "srv-1" }] }, waiting = [];
// `unkept` names what is stored that may differ. `also` tells more about a page, to be compared after every step. `calm` asks for less motion, `hide` leaves elements out, `ignore` requests, and `count` compares how often each is made.
let nth = 0; const [part, parts] = (process.env.PART ?? "1/1").split("/").map(Number);
export function scenario(name, o) { if (nth++ % parts === part - 1 && (!process.env.ONLY || new RegExp(process.env.ONLY).test(name))) waiting.push([name, o]); }
// With sound the clock runs, so what belongs to it may differ by a moment: times, bars and places. All else must be the same.
const heard = () => [...document.querySelectorAll("main > audio, .book-sample > audio")].map(m => ({ src: m.getAttribute("src"), at: m.currentTime, rate: m.playbackRate, volume: +m.volume.toFixed(4), paused: m.paused, muted: m.muted }));
const TIMES = /(?<=[ >"])<?\d+(?=%[ <])|(?<=(?:left|top|width|height|right): )[\d.-]+(?=px)|(?<=<progress[^\n]*? =)[\d.]+|\d+:\d\d(?::\d\d)?|(?<=(?:progress|width|left): )[\d.e-]+(?=%)|(?<=aria-valuenow=")[\d.]+|(?<= type="range"[^\n]*? =)[\d.]+/g, seconds = x => x.split(":").reduce((n, p) => n * 60 + +p, 0);
function sounded(out, n, got, clocks) {
  const [a, b] = got.map(x => x.split("\n")), at = Array.from({ length: Math.max(a.length, b.length) }, (_, i) => i).find(i => { const [x, y] = [a[i] ?? "", b[i] ?? ""]; if (x === y) return false; if (x.replace(TIMES, "T") !== y.replace(TIMES, "T")) return true; const [p, q] = [x, y].map(z => (z.match(TIMES) ?? []).map(seconds)); return p.some((v, k) => Math.abs(v - q[k]) > 2.01); }) ?? -1;
  check(out, n, at < 0, `\n  React ${a.slice(Math.max(0, at - 1), at + 3).join("\n        ")}\n  Blood ${b.slice(Math.max(0, at - 1), at + 3).join("\n        ")}`);
  const [r, l] = clocks.map(x => JSON.parse(x)); check(out, `${n}, the sound`, alikeValue(r, l), `\n  React ${clocks[0]}\n  Blood ${clocks[1]}`);
}
const NOW = Date.now(), PLACES = /^(at|sequence|positionSeconds|bookPositionSeconds|fromSeconds|toSeconds|targetBookPosition|startSeconds|endSeconds)$/;
const plainValue = (v, k) => typeof v === "string" ? (/^[0-9a-f]{32}$/.test(v) || /^\d+-\d+-\d+-\d+$/.test(v) ? "ID" : /^\d{4}-\d\d-\d\dT[\d:.]+Z$/.test(v) && Math.abs(Date.parse(v) - NOW) < 864e5 ? "NOW" : v) : typeof v === "number" && Math.abs(v - NOW) < 864e5 ? "NOW" : v;
function alikeValue(a, b, k = "") {
  // React notes a paused place again when it moved the clock there; here only what is heard or chosen is noted.
  if (k === "parentEditId" || k === "sequence" || k === "syncStatus" && a === "pending" && b === "synced" || k === "accepted" && a === undefined && b === true) return true; a = plainValue(a, k); b = plainValue(b, k); if (a === b || (a ?? null) === (b ?? null)) return true; if (typeof a === "number" && typeof b === "number") return PLACES.test(k) && Math.abs(a - b) <= 2; if (!a || !b || typeof a !== "object" || typeof b !== "object") return false;
  const keys = o => k === "priorBranches" ? Object.keys(o).map((_, i) => i) : Object.keys(o); if (k === "priorBranches") return JSON.stringify(Object.values(a)) === JSON.stringify(Object.values(b));
  return [...new Set([...keys(a), ...keys(b)])].every(x => alikeValue(a[x], b[x], x));
}
// What differs, each with the way to it.
function apart(a, b, path = "", k = "") { if (alikeValue(a, b, k)) return []; if (!a || !b || typeof a !== "object" || typeof b !== "object") return [`${path || "all"}: React ${JSON.stringify(a)}, Blood ${JSON.stringify(b)}`]; if (Array.isArray(a) && a.length !== b.length) return [`${path}: React has ${a.length}, Blood ${b.length}: ${[a, b].map(l => l.map(x => { const y = x?.[2] ?? x; return y?.trackId ? `${y.trackId}@${y.positionSeconds}` : y?.kind ? y.kind + (y.reason ?? "") : "-"; }).join(" ")).join(" | ")}`]; return [...new Set([...Object.keys(a), ...Object.keys(b)])].flatMap(x => apart(a[x], b[x], `${path}.${x}`, x)); }
// While it plays, a place is told every so often, and whether that falls before or after a moment is chance. So of the places
// told every chosen one counts, and the last; and stops only where a scenario leaves
// them their second and a half to count (`diary`).
function settledList(k, l, diary) {
  if (/^PUT .*progress$/.test(k)) return l.filter((x, i) => x[2].intentionalSeek || i === l.length - 1).filter((x, i, all) => !i || x[2].trackId !== all[i - 1][2].trackId || Math.abs(x[2].positionSeconds - all[i - 1][2].positionSeconds) > 0.05);
  if (/listening-events$/.test(k)) { return diary ? l : l.filter(x => x[2].kind !== "sessionEnded"); } return l;
}
// `better` says of two values that differ whether that is a place React loses and Blood keeps, as a scenario means it to be.
// The requests to each address in their order, and how each reported place follows the one before.
function alike(out, name, both, leave, diary, better) {
  const lists = both.map(({ s, clean }) => { const m = {}, last = {}, before = {}; for (const [method, url, body, auth, type] of s.asked) { if (url.includes("/cover") || leave.some(l => l.test(url))) continue; const x = body ? JSON.parse(body) : null; if (x?.recording) { const o = last[url], r = x.recording; last[url] = r; } const l = m[clean(`${method} ${url}`)] ??= [], sent = JSON.stringify([body, auth]), to = method + url; if (before[to] === sent) continue; before[to] = sent; l.push([auth, type, x]); } return m; });
  for (const k of [...new Set(lists.flatMap(l => Object.keys(l)))].sort()) { const [a, b] = lists.map(l => settledList(k, l[k] ?? [], diary)), once = k.startsWith("GET") && !/progress|clips|rating/.test(k); check(out, `${name}: ${k}`, once ? !a.length === !b.length : alikeValue(a, b) || !!better?.(a, b), `\n  ${apart(a, b).join("\n  ")}`); }
}
async function alikeKept(out, name, both, unkept, better) {
  const [a, b] = await Promise.all(both.map(({ p, clean }) => p.evaluate(async () => { const db = await new Promise((g, b) => { const r = indexedDB.open("operalibre-offline"); r.onsuccess = () => g(r.result); r.onerror = b; }), s = db.transaction("data").objectStore("data"), ask = r => new Promise(g => { r.onsuccess = () => g(r.result); }), keys = await ask(s.getAllKeys()), all = await ask(s.getAll()); return JSON.stringify([Object.fromEntries(Object.entries(localStorage)), Object.fromEntries(keys.map((k, i) => [k, all[i]]).filter(x => x[0].includes(":progress:")))]); }).then(clean).then(JSON.parse)));
  for (const [i, what] of ["storage", "database"].entries()) for (const k of [...new Set([...Object.keys(a[i]), ...Object.keys(b[i])])].sort()) { if (unkept?.test(k)) continue; const v = [a, b].map(x => { const s = x[i][k]; try { return typeof s === "string" ? JSON.parse(s) : s; } catch { return s; } }); check(out, `${name}: keeps ${what} ${decodeURIComponent(k)}`, alikeValue(...v) || !!better?.(...v), `\n  ${apart(...v).join("\n  ")}`); }
}
async function run(name, { api = {}, store = {}, steps = [], width = 1200, height = 800, calm = true, hide = [], ignore = [], count = false, settle = 4, rated = false, diary = false, sound = false, init = null, also = null, unkept = null, better = null }, out) {
  const leave = [...LATER.filter(x => !rated || !String(x).includes("rating")), ...ignore]; for (const x of leave) left_out.add(String(x));
  const both = await Promise.all([react, blood].map(async dist => {
    const s = await serve(dist, { ...DEFAULTS, ...(typeof api === "function" ? api() : api) }), c = await browser.newContext({ viewport: { width, height }, reducedMotion: calm ? "reduce" : "no-preference" }), p = await c.newPage(), wrong = [];
    p.on("pageerror", e => wrong.push(String(e))); /* A fault inside the app: it is caught, and the page loaded again. */ p.on("console", m => m.type() === "error" && /RuntimeError|wasm/.test(m.text()) && wrong.push((m.args()[0]?.toString() ?? m.text()).slice(0, 1500))); p.setDefaultTimeout(sound ? 2500 : 4000); const clean = x => x.replaceAll(s.url, "ORIGIN").replace(/operalibre-[0-9a-f]{8}/g, "operalibre-KEY");
    await p.addInitScript(o => { if (self !== top) return; const real = fetch; globalThis.$asking = 0; globalThis.fetch = async (...x) => { $asking++; try { return await real(...x); } finally { setTimeout(() => $asking--, 20); } }; if (!localStorage.getItem("seeded")) { for (const [k, v] of Object.entries(o)) localStorage.setItem(k, v.replaceAll("ORIGIN", location.origin)); localStorage.setItem("seeded", "1"); } }, store);
    if (init) await p.addInitScript(init);
    await p.goto(s.url); return { p, s, c, clean, wrong };
  }));
  for (const [label, act] of [["at the start", null], ...steps]) {
    const got = await Promise.all(both.map(async ({ p, clean, wrong }) => {
      if (act) await act(p).catch(e => wrong.push(`${label}: ${e.message.split("\n")[0]}`));
      // Once nothing has changed for a while. A page that is being loaded again cannot be asked, so that is tried until it can.
      let last = ""; for (let i = 0; i < 40 && !last; i++) last = await p.evaluate(quiet, [settle * 40, sound ? 1200 : 9000]).then(() => p.evaluate(shown, hide)).catch(() => p.waitForTimeout(50));
      return clean(last + (also ? `\n${await also(p).catch(e => `cannot be asked: ${e.message.split("\n")[0]}`)}` : ""));
    }));
    if (sound) { sounded(out, `${name}: ${label}`, got, await Promise.all(both.map(({ p, clean }) => p.evaluate(heard).then(x => clean(JSON.stringify(x))).catch(() => "null")))); continue; }
    const [a, b] = got.map(x => x.split("\n")), at = a.findIndex((x, i) => x !== b[i]) < 0 ? a.length : a.findIndex((x, i) => x !== b[i]);
    check(out, `${name}: ${label}`, got[0] === got[1], `\n  React ${a.slice(Math.max(0, at - 1), at + 3).join("\n        ")}\n  Blood ${b.slice(Math.max(0, at - 1), at + 3).join("\n        ")}`);
    if (shots) for (const [i, k] of ["react", "blood"].entries()) await both[i].p.screenshot({ path: path.join(shots, `${name} ${label} ${k}.png`.replaceAll(" ", "-")) });
  }
  if (sound) await Promise.all(both.map(({ p }) => p.waitForTimeout(1700)));
  if (sound) { alike(out, name, both, leave, diary, better); await alikeKept(out, name, both, unkept, better); } else {
  // Which requests are made, not in what order: several go out at once. A browser sends one again when the line drops.
  const list = both.map(({ s, clean }) => { const all = s.asked.filter(x => !x[1].includes("/cover") && !leave.some(l => l.test(x[1]))).map(x => clean(JSON.stringify(x))).sort(); return JSON.stringify(count ? all : [...new Set(all)]); });
  check(out, `${name}: asks the same of the server`, list[0] === list[1], `\n  React ${list[0]}\n  Blood ${list[1]}`);
  const kept = await Promise.all(both.map(({ p, clean }) => p.evaluate(() => JSON.stringify(Object.fromEntries(Object.entries(localStorage).sort()), null, 1)).then(clean))); check(out, `${name}: keeps the same`, kept[0] === kept[1], `\n  React ${kept[0]}\n  Blood ${kept[1]}`);
  }
  for (const [i, k] of ["React", "Blood"].entries()) if (both[i].wrong.length) check(out, `${name}: no errors in ${k}`, false, both[i].wrong.join("; "));
  for (const { c, s } of both) { await c.close(); s.stop(); }
}
export const label = (l, v) => p => p.getByLabel(l, { exact: true }).fill(v), press = n => p => p.getByRole("button", { name: n, exact: true }).first().click();
// What is stored once a server was chosen.
export const known = { "operalibre.serverUrl": "ORIGIN", "operalibre.serverIdentityUrl": "ORIGIN", "operalibre.serverType": "operalibre", "operalibre.serverId": "srv-1" };
export async function done() {
  const outs = waiting.map(() => []); let next = 0;
  await Promise.all(Array.from({ length: +(process.env.AT_ONCE ?? 7) }, async () => { while (next < waiting.length) { const i = next++, from = Date.now(); await run(...waiting[i], outs[i]).catch(e => check(outs[i], `${waiting[i][0]}: runs`, false, e.message)); if (process.env.TIMES) console.log(`${Date.now() - from} ms`, waiting[i][0]); } }));
  for (const o of outs) console.log(o.join("\n")); await browser.close(); if (left_out.size) console.log("requests left out:", [...left_out].join(" ")); console.log(`${good} ok, ${bad} failed`); process.exit(bad || process.exitCode ? 1 : 0);
}
