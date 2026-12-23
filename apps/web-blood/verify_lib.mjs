// Drives the React app and this one side by side against the same made-up server, and compares the pages after each step.
// The verify_*.mjs scripts beside this one hold the scenarios: node verify_X.mjs REACT_DIST BLOOD_DIST NODE_MODULES CHROMIUM [SHOTS_FOLDER]
import { createRequire } from "node:module"; import http from "node:http"; import fs from "node:fs"; import path from "node:path";
const [react, blood, modules, exe, shots] = process.argv.slice(2), { chromium } = createRequire(path.resolve(modules) + "/")("playwright");
const TYPES = { html: "text/html", js: "text/javascript", css: "text/css", wasm: "application/wasm", json: "application/json", woff2: "font/woff2", png: "image/png", webmanifest: "application/manifest+json" };
let good = 0, bad = 0; const check = (n, ok, note = "") => { ok ? good++ : bad++; console.log(ok ? "ok  " : "FAIL", n, ok ? "" : note); };
// One server per app and scenario. `api` answers "METHOD /path" with [status, body] or a function of the request.
async function serve(dist, api) {
  // Only files that are there now, by the address each one has: a request never becomes a path.
  const files = new Map(fs.readdirSync(dist, { recursive: true, withFileTypes: true }).filter(e => e.isFile()).map(e => path.join(e.parentPath, e.name)).map(f => ["/" + path.relative(dist, f).split(path.sep).join("/"), f]));
  const asked = [], s = http.createServer((q, r) => { let b = ""; q.on("data", d => b += d).on("end", () => {
    const u = q.url.split("?")[0], f = files.get(u === "/" ? "/index.html" : u);
    if (!u.startsWith("/api/") && f) { r.writeHead(200, { "content-type": TYPES[f.split(".").pop()] ?? "text/plain" }); return r.end(fs.readFileSync(f)); }
    asked.push([q.method, q.url, b, q.headers.authorization ?? null, q.headers["content-type"] ?? null]);
    let x = Object.entries(api).find(([k]) => k === `${q.method} ${u}`)?.[1] ?? [404, { message: "Not here" }]; if (typeof x === "function") x = x({ body: b ? JSON.parse(b) : null, url: q.url }); if (x === "drop") return q.socket.destroy();
    r.writeHead(x[0], { "content-type": "application/json" }); r.end(typeof x[1] === "string" ? x[1] : JSON.stringify(x[1])); }); });
  await new Promise(done => s.listen(0, "127.0.0.1", done)); return { asked, url: `http://127.0.0.1:${s.address().port}`, stop: () => { s.closeAllConnections(); s.close(); } };
}
// The page without what may differ: attribute order, adjoining pieces of text and React's wrapper.
const shown = () => { const w = n => { if (n.nodeType === 3) return n.data; if (n.nodeType !== 1) return "";
    const a = [...n.attributes].filter(x => x.name !== "value" && !(x.name === "type" && n.tagName === "INPUT" && x.value === "text")).map(x => ` ${x.name}="${x.value}"`).sort().join("");
    return `\n<${n.tagName.toLowerCase()}${a}${"value" in n && n.tagName !== "LI" && n.tagName !== "BUTTON" ? ` =${n.value}` : ""}${n === document.activeElement ? " FOCUS" : ""}>${[...n.childNodes].map(w).join("")}</>`; };
  let root = document.getElementById("root"); const only = root.firstElementChild; if (root.children.length === 1 && only.getAttribute("style") === "display: contents;") root = only; return [...root.childNodes].map(w).join(""); };
const browser = await chromium.launch({ executablePath: exe }), DEFAULTS = { "GET /api/health": [200, { ok: true, ready: true, serverId: "srv-1" }] };
export async function scenario(name, { api = {}, store = {}, steps = [], width = 1200, height = 800 }) {
  const out = [], both = [];
  for (const dist of [react, blood]) {
    const s = await serve(dist, { ...DEFAULTS, ...api }), c = await browser.newContext({ viewport: { width, height } }), p = await c.newPage(), wrong = [];
    p.on("pageerror", e => wrong.push(String(e))); const clean = x => x.replaceAll(s.url, "ORIGIN");
    await p.addInitScript(o => { if (!localStorage.getItem("seeded")) { for (const [k, v] of Object.entries(o)) localStorage.setItem(k, v.replaceAll("ORIGIN", location.origin)); localStorage.setItem("seeded", "1"); } }, store);
    await p.goto(s.url); both.push({ p, s, c, clean, wrong });
  }
  for (const [label, act] of [["at the start", null], ...steps]) {
    const got = [];
    for (const { p, clean, wrong } of both) {
      if (act) await act(p).catch(e => wrong.push(`${label}: ${e.message.split("\n")[0]}`));
      let last = "", same = 0; for (let i = 0; i < 80 && same < 4; i++) { const now = await p.evaluate(shown); same = now === last ? same + 1 : 0; last = now; await p.waitForTimeout(40); }
      got.push(clean(last));
    }
    const [a, b] = got.map(x => x.split("\n")), at = a.findIndex((x, i) => x !== b[i]);
    check(`${name}: ${label}`, got[0] === got[1], `\n  React ${a.slice(Math.max(0, at - 1), at + 3).join("\n        ")}\n  Blood ${b.slice(Math.max(0, at - 1), at + 3).join("\n        ")}`);
    if (shots) for (const [i, k] of ["react", "blood"].entries()) await both[i].p.screenshot({ path: path.join(shots, `${name} ${label} ${k}.png`.replaceAll(" ", "-")) });
  }
  // A browser sends a request again when the line drops, as often as it likes, so repeats count once.
  out.push(...both.map(({ s, clean }) => clean(JSON.stringify(s.asked.map(x => JSON.stringify(x)).filter((x, i, all) => x !== all[i - 1]))))); check(`${name}: asks the same of the server`, out[0] === out[1], `\n  React ${out[0]}\n  Blood ${out[1]}`);
  const kept = await Promise.all(both.map(({ p, clean }) => p.evaluate(() => JSON.stringify(Object.fromEntries(Object.entries(localStorage).sort()))).then(clean))); check(`${name}: keeps the same`, kept[0] === kept[1], `\n  React ${kept[0]}\n  Blood ${kept[1]}`);
  for (const [i, k] of ["React", "Blood"].entries()) if (both[i].wrong.length) check(`${name}: no errors in ${k}`, false, both[i].wrong.join("; "));
  for (const { c, s } of both) { await c.close(); s.stop(); }
}
export const label = (l, v) => p => p.getByLabel(l, { exact: true }).fill(v), press = n => p => p.getByRole("button", { name: n, exact: true }).click();
// What is stored once a server was chosen.
export const known = { "operalibre.serverUrl": "ORIGIN", "operalibre.serverIdentityUrl": "ORIGIN", "operalibre.serverType": "operalibre", "operalibre.serverId": "srv-1" };
export async function done() { await browser.close(); console.log(`${good} ok, ${bad} failed`); process.exit(bad ? 1 : 0); }
