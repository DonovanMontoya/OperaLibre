// How soon a finished book's page shows its picture and the rating buttons when the server takes 1.5 s for the large picture and for the rating.
// Usage: node verify_slow.mjs REACT_DIST BLOOD_WEB NODE_MODULES CHROMIUM, as the other tests; React's is not looked at
import http from "node:http"; import fs from "node:fs"; import path from "node:path"; import { createRequire } from "node:module";
const [web, modules, exe] = process.argv.slice(3), { chromium } = createRequire(path.resolve(modules) + "/")("playwright");
const svg = c => Buffer.from(`<svg xmlns="http://www.w3.org/2000/svg" width="300" height="300"><rect width="300" height="300" fill="${c}"/></svg>`);
const track = { id: "t1", title: "One", durationSeconds: 100, index: 0, url: "/api/books/b1/tracks/t1", relativePath: "1.mp3" };
const B = i => ({ id: "b" + i, title: "Book " + i, author: "A", addedAt: "2026-01-01T00:00:00Z", coverArtUrl: `/api/books/b${i}/cover?v=abc${i}`, durationSeconds: 100, tracks: [track], chapters: [], progress: { bookId: "b" + i, trackId: "t1", positionSeconds: 100, percentComplete: 100, status: "finished", updatedAt: "2026-01-02T00:00:00Z" } });
const U = { id: "u1", username: "t", role: "admin", createdAt: "1735700400" };
const s = http.createServer(async (q, r) => { const u = new URL(q.url, "http://x"), p = u.pathname, j = (c, b) => { r.writeHead(c, { "content-type": "application/json" }); r.end(JSON.stringify(b)); };
  if (p.startsWith("/api/")) {
    if (p === "/api/health") return j(200, { ok: true, ready: true, serverId: "s" });
    if (p === "/api/auth/status") return j(200, { setupRequired: false, user: U, mediaToken: "m" });
    if (p === "/api/auth/me") return j(200, U); if (p === "/api/books") return j(200, [1, 2, 3].map(B));
    if (p.endsWith("/rating")) { await new Promise(g => setTimeout(g, 1500)); return j(200, { rating: q.method === "PUT" ? "loved" : "liked" }); }
    if (p.endsWith("/cover")) { const big = u.searchParams.getAll("size")[0] !== "thumb"; if (big) await new Promise(g => setTimeout(g, 1500)); r.writeHead(200, { "content-type": "image/svg+xml", "cache-control": "max-age=9999" }); return r.end(svg(big ? "red" : "blue")); }
    return j(404, {}); }
  let f = path.join(web, p === "/" ? "index.html" : p); if (!fs.existsSync(f)) { r.writeHead(404); return r.end(); }
  r.writeHead(200, { "content-type": { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm" }[path.extname(f)] ?? "application/octet-stream" }); fs.createReadStream(f).pipe(r); }).listen(0, "127.0.0.1");
await new Promise(g => s.once("listening", g)); const b = await chromium.launch({ executablePath: exe }), p = await b.newPage({ viewport: { width: 1200, height: 844 } });
await p.addInitScript(() => { localStorage.setItem("operalibre.serverUrl", location.origin); }); p.on("pageerror", e => console.log("PAGE ERROR", e.message)); await p.goto(`http://127.0.0.1:${s.address().port}/`); await p.waitForSelector('[data-book-id="b2"]', { timeout: 8000 }); await p.waitForTimeout(2500);
await p.evaluate(() => { window.T = {}; const look = () => { const now = performance.now() - window.from, f = [...document.querySelectorAll(".player-pane .large-cover")].pop(), im = f?.querySelector("img"); if (im?.src.includes("/b2/")) { if (f.classList.contains("is-loaded")) T.art ??= now; if (im.complete && im.naturalWidth) T.large ??= now; } if (document.querySelector('.book-rating[aria-label*="Book 2"]')) { T.bar ??= now; if (document.querySelector('.rating-button-liked[aria-pressed="true"]')) T.told ??= now; } requestAnimationFrame(look); }; window.from = 1e12; document.addEventListener("click", () => { window.from = performance.now(); requestAnimationFrame(look); }, { capture: true, once: true }); });
await p.click('[data-book-id="b2"]'); await p.waitForTimeout(3500);
const t = await p.evaluate(() => Object.fromEntries(Object.entries(T).map(([k, v]) => [k, Math.round(v)]))), left = await p.evaluate(() => [...document.querySelectorAll(".player-pane .large-cover")].pop()?.style.background);
const checks = [["a picture is there at once", t.art < 500], ["the buttons are there at once", t.bar < 500], ["the large picture follows", t.large > 1400], ["what was chosen follows", t.told > 1400], ["nothing stays behind the large picture", left === ""]];
for (const [n, ok] of checks) console.log(ok ? "ok  " : "FAIL", n, ok ? "" : JSON.stringify(t));
await b.close(); s.close(); const bad = checks.filter(c => !c[1]).length; console.log(`${checks.length - bad} ok, ${bad} failed`, JSON.stringify(t)); process.exit(bad ? 1 : 0);
