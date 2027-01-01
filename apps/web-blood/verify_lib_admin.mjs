// Drives the React app and this one side by side against the same made-up server, and compares the pages after each step.
// The verify_*.mjs scripts beside this one hold the scenarios: node verify_X.mjs REACT_DIST BLOOD_DIST NODE_MODULES CHROMIUM [SHOTS_FOLDER]
// ONLY=pattern runs the scenarios whose name fits it, PART=1/3 a third of them; AT_ONCE says how many run side by side (7),
// and DUMP a folder for both pages where they differ.
import { createRequire } from "node:module"; import http from "node:http"; import https from "node:https"; import { execFileSync } from "node:child_process"; import os from "node:os"; import fs from "node:fs"; import path from "node:path";
const [react, blood, modules, exe, shots] = process.argv.slice(2), { chromium } = createRequire(path.resolve(modules) + "/")("playwright");
const TYPES = { html: "text/html", js: "text/javascript", css: "text/css", wasm: "application/wasm", json: "application/json", woff2: "font/woff2", png: "image/png", webmanifest: "application/manifest+json" };
let good = 0, bad = 0; const check = (out, n, ok, note = "") => { ok ? good++ : bad++; out.push(`${ok ? "ok  " : "FAIL"} ${n} ${ok ? "" : note}`); };
// What the React app asks for parts that are not here yet. Every script that leaves something out says so at its end.
const left_out = new Set(), LATER = [/^\/api\/experimental-features\//, /^\/api\/profile\/wrapped/, /^\/api\/jobs/, /^\/api\/books\/[^/]+\/(rating|clips|chapter-notes)$/];
// One server per app and scenario. `api` answers "METHOD /path" with [status, body, headers] or a function of the request.
// An answer with an ETag that the asker already has is sent as 304.
// A certificate nobody has to trust, for the pages that refuse to work without one.
let cert; const proof = () => { if (!cert) { const d = fs.mkdtempSync(path.join(os.tmpdir(), "opl-cert-")); execFileSync("openssl", ["req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", `${d}/k`, "-out", `${d}/c`, "-days", "2", "-subj", "/CN=localhost"], { stdio: "ignore" }); cert = { key: fs.readFileSync(`${d}/k`), cert: fs.readFileSync(`${d}/c`) }; fs.rmSync(d, { recursive: true }); } return cert; };
export async function serve(dist, api, safe) {
  // Only files that are there now, by the address each one has: a request never becomes a path.
  const files = new Map(fs.readdirSync(dist, { recursive: true, withFileTypes: true }).filter(e => e.isFile()).map(e => path.join(e.parentPath, e.name)).map(f => ["/" + path.relative(dist, f).split(path.sep).join("/"), f]));
  const asked = [], answer = (q, r) => { const all = []; q.on("data", d => all.push(d)).on("end", async () => { let b = Buffer.concat(all).toString("latin1"); const kind = q.headers["content-type"] ?? "";
    // The browser draws the line between the parts of a form anew each time.
    const line = /boundary=(\S+)/.exec(kind)?.[1]; if (line) b = b.replaceAll(line, "LINE"); else b = Buffer.concat(all).toString();
    const u = q.url.split("?")[0], f = files.get(u === "/" ? "/index.html" : u);
    if (!u.startsWith("/api/") && f) { r.writeHead(200, { "content-type": TYPES[f.split(".").pop()] ?? "text/plain" }); return r.end(fs.readFileSync(f)); }
    asked.push([q.method, q.url, b, q.headers.authorization ?? null, line ? "multipart/form-data" : kind || null, q.headers["if-none-match"] ?? null]);
    const picture = u.endsWith("/cover"), known = Object.entries(api).find(([k]) => k === `${q.method} ${u}`)?.[1] ?? (picture && api.covers);
    let x = known || [404, { message: "Not here" }]; if (typeof x === "function") x = await x({ body: b && !line ? JSON.parse(b) : b || null, url: q.url, nth: asked.filter(a => a[0] === q.method && a[1] === q.url).length }); if (x === "drop") return q.socket.destroy();
    const h = { "content-type": picture ? "image/png" : "application/json", ...x[2] }; if (h.ETag && h.ETag === q.headers["if-none-match"]) { r.writeHead(304, { ETag: h.ETag }); return r.end(); }
    r.writeHead(x[0], h); r.end(typeof x[1] === "string" || Buffer.isBuffer(x[1]) ? x[1] : JSON.stringify(x[1])); }); }, s = safe ? https.createServer(proof(), answer) : http.createServer(answer);
  await new Promise(done => s.listen(0, "127.0.0.1", done)); return { asked, url: `${safe ? "https" : "http"}://127.0.0.1:${s.address().port}`, stop: () => { s.closeAllConnections(); s.close(); } };
}
// The page without what may differ: attribute order, what a field held at first (what it holds now is compared), adjoining pieces of text, React's wrapper, the numbers in its ids and
// whether a picture came within a fifth of a second. Pictures out of sight are loaded too, so that all of them are there.
const shown = hide => { const found = l => new Set(l.flatMap(h => [...document.querySelectorAll(h)])), skip = found(hide.filter(h => h[0] !== "!")), gone = found(hide.filter(h => h[0] === "!").map(h => h.slice(1))), w = n => { if (n.nodeType === 3) return n.data; if (n.nodeType !== 1) return ""; if (gone.has(n)) return ""; if (skip.has(n)) return "\n<left out>";
    const a = [...n.attributes].filter(x => x.name !== "value" && x.name !== "checked" && !(x.name === "style" && !x.value) && !(x.name === "type" && n.tagName === "INPUT" && x.value === "text")).map(x => ` ${x.name}="${x.value.replace(/_r_\w+?_/g, "_r_").replace(" is-instant", "")}"`).sort().join("");
    const typed = n.type === "checkbox" || n.type === "radio" ? n.checked : n.value;
    return `\n<${n.tagName.toLowerCase()}${a}${"value" in n && n.tagName !== "LI" && n.tagName !== "BUTTON" ? ` =${typed}` : ""}${n === document.activeElement ? " FOCUS" : ""}>${(n.tagName === "TEXTAREA" ? [] : [...n.childNodes]).map(w).join("")}</>`; };
  let root = document.getElementById("root"); const only = root.firstElementChild; if (root.children.length === 1 && only.getAttribute("style") === "display: contents;") root = only;
  const outer = [...document.documentElement.attributes].map(x => ` ${x.name}="${x.value}"`).sort().join(""), beside = [...document.body.children].filter(x => x.id !== "root" && x.tagName !== "SCRIPT").map(w).join("");
  return `<html${outer}>${[...root.childNodes].map(w).join("")}${beside}`; };
const quiet = ms => new Promise(done => { const from = performance.now(); let t = setTimeout(end, ms); const most = setTimeout(end, 5000), eye = new MutationObserver(() => { clearTimeout(t); t = setTimeout(end, ms); }); function end() { if (performance.now() - from < 5000 && (globalThis.$asking || !document.querySelector("main:not(.startup-shell)") || [...document.images].some(x => !x.complete) || document.getAnimations().some(x => x.playState === "running" && x.effect.getComputedTiming().endTime !== Infinity))) { t = setTimeout(end, ms); return; } clearTimeout(t); clearTimeout(most); eye.disconnect(); done(); } eye.observe(document, { subtree: true, childList: true, attributes: true, characterData: true }); });
export const browser = await chromium.launch({ executablePath: exe, args: ["--blink-settings=lazyLoadEnabled=false"] }); const DEFAULTS = { "GET /api/health": [200, { ok: true, ready: true, serverId: "srv-1" }] }, waiting = [];
// A step may be [label, act, answers]: what to say to the questions the page asks meanwhile, true or false or a text. A question
// nobody expects is refused and counts as different. With `once` React may have sent a change twice, but this app must not; `apart` names
// what is stored differently on purpose. `writes` compares how often everything but looking is asked, `sees` lets the
// requests through that parts not here yet would make, and `secret` must never reach storage, the console or an address.
// `safe` serves both over HTTPS and `touch` lets fingers touch them; `patience` is how many ms a click may wait. `calm` asks for less motion, `hide` leaves elements out (with "!" in front also when only one app has them), `ignore` requests, and `count` compares how often each is made.
let nth = 0; const [part, parts] = (process.env.PART ?? "1/1").split("/").map(Number);
export function scenario(name, o) { if (nth++ % parts === part - 1 && (!process.env.ONLY || new RegExp(process.env.ONLY).test(name))) waiting.push([name, o]); }
async function run(name, { api = {}, store = {}, steps = [], width = 1200, height = 800, calm = true, hide = [], ignore = [], count = false, writes = false, once = false, apart = [], sees = [], secret = [], init = null, settle = 4, safe = false, touch = false, patience = 4000 }, out) {
  const leave = [...LATER.filter(x => !sees.some(y => String(x) === String(y))), ...ignore]; for (const x of leave) left_out.add(String(x));
  const both = await Promise.all([react, blood].map(async dist => {
    const s = await serve(dist, { ...DEFAULTS, ...(typeof api === "function" ? api() : api) }, safe), c = await browser.newContext({ ignoreHTTPSErrors: safe, viewport: { width, height }, hasTouch: touch, reducedMotion: calm ? "reduce" : "no-preference" }), p = await c.newPage(), wrong = [], talk = [], logged = []; let answers = [];
    p.on("dialog", async d => { talk.push(`${d.type()}: ${d.message()}`); const x = answers.shift(); if (x === undefined) wrong.push(`unexpected question: ${d.message()}`); await (x === undefined || x === false ? d.dismiss() : d.accept(typeof x === "string" ? x : undefined)).catch(() => 0); });
    p.on("console", m => logged.push(m.text()));
    p.on("pageerror", e => wrong.push(String(e))); p.setDefaultTimeout(patience); const clean = x => x.replaceAll(s.url, "ORIGIN").replace(/operalibre-[0-9a-f]{8}/g, "operalibre-KEY");
    await p.addInitScript(o => { const real = fetch; globalThis.$asking = 0; globalThis.fetch = async (...x) => { $asking++; try { return await real(...x); } finally { setTimeout(() => $asking--, 20); } }; if (!localStorage.getItem("seeded")) { for (const [k, v] of Object.entries(o)) localStorage.setItem(k, v.replaceAll("ORIGIN", location.origin)); localStorage.setItem("seeded", "1"); } }, store);
    if (init) await p.addInitScript(init);
    await p.goto(s.url); return { p, s, c, clean, wrong, talk, logged, expect: l => { if (answers.length) wrong.push(`${answers.length} questions were not asked`); answers = [...l]; } };
  }));
  for (const [label, act, answers = []] of [["at the start", null], ...steps]) {
    const got = await Promise.all(both.map(async ({ p, clean, wrong, talk, expect, s }) => {
      expect(answers); talk.length = 0;
      if (act) await act(p, s).catch(e => wrong.push(`${label}: ${e.message.split("\n")[0]}`));
      // Once nothing has changed for a while. A page that is being loaded again cannot be asked, so that is tried until it can.
      let last = ""; for (let i = 0; i < 40 && !last; i++) last = await p.evaluate(quiet, settle * 40).then(() => p.evaluate(shown, hide)).catch(() => p.waitForTimeout(50));
      return clean(last).replace(/blob:(ORIGIN|https?:\/\/[^/"]*)\/[0-9a-f-]+/g, "blob:PICTURE") + talk.map(x => `\n${x}`).join("");
    }));
    if (process.env.DUMP && got[0] !== got[1]) got.forEach((x, i) => fs.writeFileSync(path.join(process.env.DUMP, `${name} ${label} ${i ? "blood" : "react"}`.replace(/[^\w ]/g, "").replaceAll(" ", "_")), x));
    const [a, b] = got.map(x => x.split("\n")), at = a.findIndex((x, i) => x !== b[i]) < 0 ? a.length : a.findIndex((x, i) => x !== b[i]);
    check(out, `${name}: ${label}`, got[0] === got[1], `\n  React ${a.slice(Math.max(0, at - 1), at + 3).join("\n        ")}\n  Blood ${b.slice(Math.max(0, at - 1), at + 3).join("\n        ")}`);
    if (shots) for (const [i, k] of ["react", "blood"].entries()) await both[i].p.screenshot({ path: path.join(shots, `${name} ${label} ${k}.png`.replaceAll(" ", "-")) });
  }
  // Which requests are made, not in what order: several go out at once. A browser sends one again when the line drops.
  const list = both.map(({ s, clean }, i) => { const all = s.asked.filter(x => !x[1].includes("/cover") && !leave.some(l => l.test(x[1]))).map(x => clean(JSON.stringify(x))).sort(); if (once) return JSON.stringify([...(i ? all.filter(x => !x.startsWith('["GET"')) : new Set(all.filter(x => !x.startsWith('["GET"'))))]); return JSON.stringify(count ? all : writes ? [...all.filter(x => !x.startsWith('["GET"')), ...new Set(all.filter(x => x.startsWith('["GET"')))] : [...new Set(all)]); });
  check(out, `${name}: asks the same of the server`, list[0] === list[1], `\n  React ${list[0]}\n  Blood ${list[1]}`);
  const kept = await Promise.all(both.map(({ p, clean }) => p.evaluate(apart => JSON.stringify(Object.fromEntries(Object.entries(localStorage).filter(([k]) => !apart.some(a => k.includes(a))).sort()), null, 1), apart).then(clean))); check(out, `${name}: keeps the same`, kept[0] === kept[1], `\n  React ${kept[0]}\n  Blood ${kept[1]}`);
  if (secret.length) { const all = await Promise.all(both.map(async ({ p, s, logged }) => JSON.stringify([await p.evaluate(() => [{ ...localStorage }, { ...sessionStorage }, location.href, document.cookie]), logged, s.asked.map(x => x[1])]))); check(out, `${name}: keeps no secret`, !secret.some(x => all[1].includes(x)), "a secret was kept"); }
  for (const { expect } of both) expect([]);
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
