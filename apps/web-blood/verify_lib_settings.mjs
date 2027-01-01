// Drives the React app and this one side by side against the same made-up server, and compares the pages after each step.
// The verify_*.mjs scripts beside this one hold the scenarios: node verify_X.mjs REACT_DIST BLOOD_DIST NODE_MODULES CHROMIUM [SHOTS_FOLDER]
// ONLY=pattern runs the scenarios whose name fits it, PART=1/3 a third of them; AT_ONCE says how many run side by side (7),
// and DUMP a folder for both pages where they differ.
import { createRequire } from "node:module"; import http from "node:http"; import fs from "node:fs"; import path from "node:path";
const [react, blood, modules, exe, shots] = process.argv.slice(2), { chromium } = createRequire(path.resolve(modules) + "/")("playwright");
const TYPES = { html: "text/html", js: "text/javascript", css: "text/css", wasm: "application/wasm", json: "application/json", woff2: "font/woff2", png: "image/png", webmanifest: "application/manifest+json" };
let good = 0, bad = 0; const check = (out, n, ok, note = "") => { ok ? good++ : bad++; out.push(`${ok ? "ok  " : "FAIL"} ${n} ${ok ? "" : note}`); };
// What the React app asks for parts that are not here yet. Every script that leaves something out says so at its end.
const left_out = new Set(), LATER = [/^\/api\/experimental-features\//, /^\/api\/jobs/, /^\/api\/books\/[^/]+\/(clips|chapter-notes)$/];
// One server per app and scenario. `api` answers "METHOD /path" with [status, body, headers] or a function of the request.
// An answer with an ETag that the asker already has is sent as 304.
export async function serve(dist, api) {
  // Only files that are there now, by the address each one has: a request never becomes a path.
  const list = dist => new Map(fs.readdirSync(dist, { recursive: true, withFileTypes: true }).filter(e => e.isFile()).map(e => path.join(e.parentPath, e.name)).map(f => ["/" + path.relative(dist, f).split(path.sep).join("/"), f])); let files = list(dist);
  const asked = [], s = http.createServer((q, r) => { let b = ""; q.on("data", d => b += d).on("end", async () => {
    const u = q.url.split("?")[0], f = files.get(u === "/" ? "/index.html" : u);
    if (!u.startsWith("/api/") && f) { r.writeHead(200, { "content-type": TYPES[f.split(".").pop()] ?? "text/plain" }); return r.end(fs.readFileSync(f)); }
    asked.push([q.method, q.url, b, q.headers.authorization ?? null, q.headers["content-type"] ?? null, q.headers["if-none-match"] ?? null]);
    const picture = u.endsWith("/cover"), known = Object.entries(api).find(([k]) => k === `${q.method} ${u}`)?.[1] ?? (picture && api.covers);
    let x = known || [404, { message: "Not here" }]; if (typeof x === "function") x = await x({ body: b ? JSON.parse(b) : null, url: q.url, nth: asked.filter(a => a[0] === q.method && a[1] === q.url).length }); if (x === "drop") return q.socket.destroy();
    const h = { "content-type": picture ? "image/png" : "application/json", ...x[2] }; if (h.ETag && h.ETag === q.headers["if-none-match"]) { r.writeHead(304, { ETag: h.ETag }); return r.end(); }
    r.writeHead(x[0], h); r.end(typeof x[1] === "string" || Buffer.isBuffer(x[1]) ? x[1] : JSON.stringify(x[1])); }); });
  await new Promise(done => s.listen(0, "127.0.0.1", done)); return { asked, change: dist => { files = list(dist); }, url: `http://127.0.0.1:${s.address().port}`, stop: () => { s.closeAllConnections(); s.close(); } };
}
// The page without what may differ: attribute order, adjoining pieces of text, React's wrapper, the numbers in its ids and
// whether a picture came within a fifth of a second. Pictures out of sight are loaded too, so that all of them are there.
const shown = ({ hide, only: part }) => { const skip = new Set(hide.flatMap(h => [...document.querySelectorAll(h)])), w = n => { if (n.nodeType === 3) return n.data; if (n.nodeType !== 1) return ""; if (skip.has(n)) return "\n<left out>";
    const a = [...n.attributes].filter(x => x.name !== "value" && !(x.name === "style" && !x.value) && !(x.name === "type" && n.tagName === "INPUT" && x.value === "text")).filter(x => !(n.className === "wrapped-canvas" && /^(width|height)$/.test(x.name))).map(x => ` ${x.name}="${x.value.replace(/^(data:image\/jpeg|blob:).*/s, "PICTURE").replace(/^-?\d+\.\d{6,}(e-\d+)?$/, y => (+y).toFixed(4).replace("-0.0000", "0.0000")).replace(/_r_\w+?_/g, "_r_").replace(" is-instant", "")}"`).sort().join("");
    const typed = n.type === "checkbox" ? n.checked : n.value;
    return `\n<${n.tagName.toLowerCase()}${a}${"value" in n && n.tagName !== "LI" && n.tagName !== "BUTTON" ? ` =${typed}` : ""}${n === document.activeElement ? " FOCUS" : ""}>${[...n.childNodes].map(w).join("")}</>`; };
  if (part) { const x = document.querySelector(part); const h = document.documentElement;
    return `<html${[...h.attributes].filter(a => /^data-(dark|light|color|stronger)/.test(a.name)).map(a => ` ${a.name}="${a.value}"`).sort().join("")}${h.classList.contains("dark-mode") ? " dark" : ""}>${(globalThis.$native ?? []).filter(x => !/^Haptics.selection(Start|End)/.test(x)).join("\n")}${x ? w(x) : "<nothing>"}`; }
  let root = document.getElementById("root"); const only = root.firstElementChild; if (root.children.length === 1 && only.getAttribute("style") === "display: contents;") root = only;
  const outer = [...document.documentElement.attributes].map(x => ` ${x.name}="${x.value}"`).sort().join(""), beside = [...document.body.children].filter(x => x.id !== "root" && x.tagName !== "SCRIPT").map(w).join("");
  return `<html${outer}>${[...root.childNodes].map(w).join("")}${beside}`; };
const quiet = ms => new Promise(done => { const from = performance.now(); let t = setTimeout(end, ms); const most = setTimeout(end, 5000), eye = new MutationObserver(() => { clearTimeout(t); t = setTimeout(end, ms); }); function end() { if (performance.now() - from < 5000 && (globalThis.$asking || !document.querySelector("main:not(.startup-shell)") || [...document.images].some(x => !x.complete) || document.getAnimations().some(x => x.playState === "running" && x.effect.getComputedTiming().endTime !== Infinity))) { t = setTimeout(end, ms); return; } clearTimeout(t); clearTimeout(most); eye.disconnect(); done(); } eye.observe(document, { subtree: true, childList: true, attributes: true, characterData: true }); });
export const browser = await chromium.launch({ executablePath: exe, args: ["--blink-settings=lazyLoadEnabled=false", "--host-resolver-rules=MAP *.lan 127.0.0.1", "--disable-features=WebRtcHideLocalIpsWithMdns"] }); const DEFAULTS = { "GET /api/health": [200, { ok: true, ready: true, serverId: "srv-1" }] }, waiting = [];
// `now` stops the clock at that moment for both, `zone` is where the reader lives, `platform` stands in for a phone's
// shell, and `only` compares one element instead of the page.
// `look` compares pictures of the page too, or of one element, but for a few hundred dots: React cuts sentences into pieces, which moves letters by a hair. `calm` asks for less motion, `hide` leaves elements out, `ignore` requests, and `count` compares how often each is made.
let nth = 0; const [part, parts] = (process.env.PART ?? "1/1").split("/").map(Number);
export function scenario(name, o) { if (nth++ % parts === part - 1 && (!process.env.ONLY || new RegExp(process.env.ONLY).test(name))) waiting.push([name, o]); }
async function run(name, { api = {}, store = {}, steps = [], width = 1200, height = 800, calm = true, hide = [], ignore = [], count = false, settle = 4, now, zone, platform, only, title, noGl, tones, look, also, unkept, init }, out) {
  const leave = [...LATER, ...ignore]; for (const x of leave) left_out.add(String(x));
  const both = await Promise.all([react, blood].map(async dist => {
    const s = await serve(dist, { ...DEFAULTS, ...(typeof api === "function" ? api() : api) }), c = await browser.newContext({ viewport: { width, height }, acceptDownloads: true, reducedMotion: calm ? "reduce" : "no-preference", ...(zone && { timezoneId: zone }) }), p = await c.newPage(), wrong = [];
    p.on("pageerror", e => wrong.push(String(e))); p.setDefaultTimeout(4000); const clean = x => x.replaceAll(s.url, "ORIGIN").replace(RegExp(`(?<!\\w)${new URL(s.url).port}(?!\\w)`, "g"), "PORT").replace(/operalibre-[0-9a-f]{8}/g, "operalibre-KEY");
    if (init) await p.addInitScript(init);
    await p.addInitScript(({ now, platform, noGl, tones }) => {
      if (now) { const Real = Date, at = Real.parse(now); globalThis.Date = class extends Real { constructor(...x) { if (x.length) super(...x); else super(at); } static now() { return at; } }; }
      if (platform) {
        // A phone's shell that only notes what is asked of it. `$fails` holds the names of plugins that refuse.
        const methods = { ScreenOrientation: ["lock", "unlock", "orientation"], AppIcon: ["current", "select"], StatusBar: ["setStyle"], Haptics: ["impact", "selectionStart", "selectionChanged", "selectionEnd"] }; let icon = "Fern";
        globalThis.$native = []; globalThis.$fails = new Set(); globalThis.CapacitorCustomPlatform = { name: platform, plugins: {} };
        globalThis.Capacitor = { getPlatform: () => platform, PluginHeaders: Object.entries(methods).map(([name, l]) => ({ name, methods: l.map(name => ({ name, rtype: "promise" })) })),
          nativePromise: async (name, method, how) => { if (!methods[name]) throw Error(`"${name}" plugin is not implemented`); /* as a phone says of a plugin it lacks */ $native.push(`${name}.${method} ${JSON.stringify(how ?? {})}`); await new Promise(d => setTimeout(d, 30)); if ($fails.has(name)) throw Error(`${name} refused`); if (method === "select") icon = how.name; return method === "orientation" ? { type: "portrait-primary" } : name === "AppIcon" ? { name: icon } : undefined; } };
      }
      if (noGl) { const real = HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext = function (kind, ...x) { return kind === "webgl2" ? null : real.call(this, kind, ...x); }; }
      // A sound system that only writes down: every source that is started, with all its sound passes through on the way to the
      // parts made before the first of them. `$tones()` tells those of the first beats after the last change of mood.
      if (tones) {
        let begun = false; const heard = [], round = x => +(x + 1e-7).toFixed(4);
        globalThis.AudioParam = class { constructor(v) { this.v = v; this.l = []; } get value() { return this.v; } set value(v) { this.v = v; } setValueAtTime(v, t) { this.l.push(["=", v, t]); } exponentialRampToValueAtTime(v, t) { this.l.push(["~", v, t]); } linearRampToValueAtTime(v, t) { this.l.push(["/", v, t]); } setTargetAtTime() {} cancelScheduledValues() {} say(from) { return this.l.length ? this.l.map(([k, v, t]) => `${k}${round(v)}@${round(t - from)}`).join(",") : `${round(this.v)}`; } };
        class Node_ { constructor(kind, params) { this.kind = kind; this.to = []; this.stays = !begun; for (const [k, v] of Object.entries(params)) this[k] = new AudioParam(v); this.params = Object.keys(params); } connect(x) { this.to.push(x); return x; } disconnect() {} start(t) { if (t === undefined) return; begun = true; heard.push([this, t]); } stop(t) { this.end = t; }
          say(from) { return this.stays ? this.kind : `${this.kind}:${this.type ?? (this.kind === "Oscillator" ? "sine" : "")}(${this.params.map(k => `${k} ${k === "detune" && !Number.isInteger(this.detune.v) ? "?" : this[k].say(from)}`).join("; ")})>[${this.to.map(x => x.say(from)).sort().join(" & ")}]`; } }
        globalThis.AudioContext = class { state = "running"; sampleRate = 100; destination = new Node_("Out", {}); get currentTime() { return performance.now() / 1000; } resume() { this.state = "running"; return Promise.resolve(); } suspend() { this.state = "suspended"; return Promise.resolve(); } createBuffer(n, l) { const d = new Float32Array(l); return { getChannelData: () => d }; } };
        for (const [k, params] of Object.entries({ Gain: { gain: 1 }, Oscillator: { frequency: 440, detune: 0 }, BufferSource: {}, BiquadFilter: { frequency: 350, Q: 1 }, DynamicsCompressor: { threshold: 0, ratio: 0, knee: 0, attack: 0, release: 0 }, Convolver: {}, Delay: { delayTime: 0 } })) AudioContext.prototype[`create${k}`] = () => new Node_(k, params);
        globalThis.$tones = () => { const crash = heard.filter(([n]) => n.kind === "BufferSource" && n.to[0]?.frequency?.v === 4200).at(-1), from = crash ? crash[1] : Math.min(...heard.map(x => x[1])); return heard.filter(([, t]) => t >= from - 1e-6 && t < from + 1.6).map(([n, t]) => `${round(t - from)}-${round(n.end - from)} ${n.say(from)}`).sort().join("\n"); };
      }
    }, { now, platform, noGl, tones }); await p.addInitScript(o => { const real = fetch; globalThis.$asking = 0; globalThis.$said = []; for (const k of ["log", "info", "warn", "error", "debug"]) { const real = console[k]; console[k] = (...x) => { $said.push(x.map(String).join(" ")); real(...x); }; } globalThis.fetch = async (...x) => { $asking++; try { return await real(...x); } finally { setTimeout(() => $asking--, 20); } }; if (!localStorage.getItem("seeded")) { for (const [k, v] of Object.entries(o)) localStorage.setItem(k, v.replaceAll("ORIGIN", location.origin).replaceAll("PORT", location.port)); localStorage.setItem("seeded", "1"); } }, store);
    await p.goto(s.url); return { p, s, c, clean, wrong };
  }));
  for (const [label, act] of [["at the start", null], ...steps]) {
    const got = await Promise.all(both.map(async ({ p, clean, wrong }) => {
      if (act) await act(p).catch(e => wrong.push(`${label}: ${e.message.split("\n")[0]}`));
      // Once nothing has changed for a while. A page that is being loaded again cannot be asked, so that is tried until it can.
      let last = ""; for (let i = 0; i < 40 && !last; i++) last = await p.evaluate(quiet, settle * 40).then(() => p.evaluate(shown, { hide, only }).then(async x => title ? `${await p.title()}\n${x}` : x)).catch(() => p.waitForTimeout(50));
      return clean(last + (also ? `\n${await also(p).catch(e => `cannot be asked: ${e.message.split("\n")[0]}`)}` : ""));
    }));
    if (process.env.DUMP && got[0] !== got[1]) got.forEach((x, i) => fs.writeFileSync(path.join(process.env.DUMP, `${name} ${label} ${i ? "blood" : "react"}`.replace(/[^\w ]/g, "").replaceAll(" ", "_")), x));
    const [a, b] = got.map(x => x.split("\n")), at = a.findIndex((x, i) => x !== b[i]) < 0 ? a.length : a.findIndex((x, i) => x !== b[i]);
    check(out, `${name}: ${label}`, got[0] === got[1], `\n  React ${a.slice(Math.max(0, at - 1), at + 3).join("\n        ")}\n  Blood ${b.slice(Math.max(0, at - 1), at + 3).join("\n        ")}`);
    if (look && (look === true || await both[0].p.locator(look).count())) { const [x, y] = await Promise.all(both.map(({ p }) => (typeof look === "string" ? p.locator(look).boundingBox().then(clip => p.screenshot({ clip, timeout: 30000 })) : p.screenshot({ timeout: 30000 })))); let off = -1; if (!x.equals(y)) off = await both[0].p.evaluate(async l => { const [m, n] = await Promise.all(l.map(async s => { const b = await createImageBitmap(await (await fetch(`data:image/png;base64,${s}`)).blob()), c = new OffscreenCanvas(b.width, b.height), d = c.getContext("2d"); d.drawImage(b, 0, 0); return d.getImageData(0, 0, b.width, b.height).data; })); let k = 0; for (let i = 0; i < m.length; i += 4) if (Math.abs(m[i] - n[i]) + Math.abs(m[i + 1] - n[i + 1]) + Math.abs(m[i + 2] - n[i + 2]) > 6) k++; return k; }, [x, y].map(b => b.toString("base64"))); check(out, `${name}: ${label}, as a picture`, off < 500, `${off} dots differ`); if (off > 0 && process.env.DIFFS) for (const [i, b] of [x, y].entries()) fs.writeFileSync(path.join(process.env.DIFFS, `${name} ${label} ${i ? "blood" : "react"}.png`.replaceAll(/[ :,]+/g, "-")), b); }
    if (shots) for (const [i, k] of ["react", "blood"].entries()) await both[i].p.screenshot({ path: path.join(shots, `${name} ${label} ${k}.png`.replaceAll(" ", "-")) });
  }
  // Which requests are made, not in what order: several go out at once. A browser sends one again when the line drops.
  const list = both.map(({ s, clean }) => { const all = s.asked.filter(x => !x[1].includes("/cover") && !leave.some(l => l.test(x[1]))).map(x => clean(JSON.stringify(x))).sort(); return JSON.stringify(count ? all : [...new Set(all)]); });
  check(out, `${name}: asks the same of the server`, list[0] === list[1], `\n  React ${list[0]}\n  Blood ${list[1]}`);
  const kept = await Promise.all(both.map(({ p, clean }) => p.evaluate(q => JSON.stringify(Object.fromEntries(Object.entries(localStorage).filter(([k]) => !q || !new RegExp(q, "i").test(k)).sort()), null, 1), unkept).then(clean))); check(out, `${name}: keeps the same`, kept[0] === kept[1], `\n  React ${kept[0]}\n  Blood ${kept[1]}`);
  for (const [i, k] of ["React", "Blood"].entries()) if (both[i].wrong.length) check(out, `${name}: no errors in ${k}`, false, both[i].wrong.join("; "));
  for (const { c, s } of both) { await c.close(); s.stop(); }
}
export const label = (l, v) => p => p.getByLabel(l, { exact: true }).fill(v), press = n => p => p.getByRole("button", { name: n, exact: true }).first().click();
// What is stored once a server was chosen.
export const known = { "operalibre.serverUrl": "ORIGIN", "operalibre.serverIdentityUrl": "ORIGIN", "operalibre.serverType": "operalibre", "operalibre.serverId": "srv-1" };
export async function done() {
  const outs = waiting.map(() => []); let next = 0;
  await Promise.all(Array.from({ length: +(process.env.AT_ONCE ?? 7) }, async () => { while (next < waiting.length) { const i = next++, from = Date.now(); await run(...waiting[i], outs[i]).catch(e => check(outs[i], `${waiting[i][0]}: runs`, false, e.message)); if (process.env.TIMES) console.log(`${Date.now() - from} ms`, waiting[i][0]); } }));
  for (const o of outs) console.log(o.join("\n")); await browser.close(); if (left_out.size) console.log("requests left out:", [...left_out].join(" ")); console.log(`${good} ok, ${bad} failed`); process.exit(bad ? 1 : 0);
}
