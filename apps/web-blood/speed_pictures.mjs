// What it costs both apps to find the pictures a narrator describes: from opening a book whose chapters have pictures and
// pauses until its first sentence is marked, the longest the page was held up meanwhile, and the memory afterwards.
// Usage: node speed_pictures.mjs REACT_DIST BLOOD_DIST NODE_MODULES CHROMIUM. ROUNDS=3 CHAPTERS=30 PARAGRAPHS=60 SLOW=ms an answer takes
import { serve, browser, known } from "./verify_lib.mjs"; import { readBook, reading, epubFiles, page, sentence } from "./reader_books.mjs"; import { library } from "./shelf_books.mjs";
const [react, blood] = process.argv.slice(2), rounds = +(process.env.ROUNDS ?? 3), chapters = +(process.env.CHAPTERS ?? 30), paragraphs = +(process.env.PARAGRAPHS ?? 60), slow = +(process.env.SLOW ?? 0), out = {}, mid = l => [...l].sort((a, b) => a - b)[l.length >> 1], note = (app, what, x) => (out[what] ??= { React: [], Blood: [] })[app].push(x);
const fragments = [], marks = [], pages = []; let at = 0;
for (let c = 1; c <= chapters; c++) {
  const body = [`<h2>Chapter ${c}</h2>`]; marks.push(at);
  for (let k = 0; k < paragraphs; k++) { const s = Array.from({ length: 4 }, (_, i) => sentence(k * 4 + i + 1, c)); body.push(`<p>${s.join(" ")}</p>`); for (const text of s) { fragments.push({ startSeconds: +at.toFixed(2), endSeconds: +(at + 1.5).toFixed(2), href: `Text/c${c}.xhtml`, text }); at += 1.6; } if (k % 5 === 4 && k + 1 < paragraphs) { body.push(`<p><img src="../images/map.png" alt="Plate ${c}.${k}"/></p>`); at += 4; } }
  pages.push(page(`Chapter ${c}`, body.join("\n")));
}
const named = marks.map((s, k) => ({ id: `x${k}`, title: `Chapter ${k + 1}`, trackId: "r-t0", trackIndex: 0, startSeconds: s, endSeconds: null, source: "embedded" })), files = epubFiles(pages), book = () => readBook("r", files, { book: { chapters: named, syncFile: { fileName: "s.json", source: "generated", url: "/api/books/r/sync" } } });
const memory = () => { const real = WebAssembly.instantiateStreaming; WebAssembly.instantiateStreaming = async (...x) => { const r = await real.apply(WebAssembly, x); globalThis.$wasm ??= r.instance.exports.memory; return r; }; };
for (let round = 0; round < rounds; round++) for (const [app, dist] of round % 2 ? [["Blood", blood], ["React", react]] : [["React", react], ["Blood", blood]]) {
  const api = { "GET /api/health": [200, {}], ...reading([book(), ...library(8)], { more: { "GET /api/books/r/sync": [200, { version: 2, precision: "sentence", fragments }] } }) }; let asked = 0; for (const [k, v] of Object.entries(api)) if (/entries.*xhtml/.test(k)) api[k] = async () => { asked++; if (slow) await new Promise(d => setTimeout(d, slow)); return v; };
  const s = await serve(dist, api), c = await browser.newContext({ viewport: { width: 1300, height: 900 }, reducedMotion: "reduce" }), p = await c.newPage(); p.setDefaultTimeout(40000); p.on("pageerror", e => console.log(app, String(e))); await p.addInitScript(memory);
  await p.addInitScript(o => { if (self === top) for (const [k, v] of Object.entries(o)) localStorage.setItem(k, v.replaceAll("ORIGIN", location.origin)); }, { ...known, "operalibre.readerFollow": "1" });
  await p.goto(s.url); await p.locator('.book-row[data-book-id="r"]').evaluate(x => x.click()); await p.locator(".book-quick-play").evaluate(x => x.click()); await p.waitForFunction(() => document.querySelector("main > audio")?.currentTime > 0.2); await p.locator("main > audio").evaluate(x => x.pause()); await p.waitForTimeout(1000);
  const [first, held] = await p.evaluate(() => new Promise(done => { const from = performance.now(), c = new MessageChannel(); let last = from, most = 0; c.port1.onmessage = () => { const now = performance.now(); most = Math.max(most, now - last); last = now; if (document.querySelector(".epub-view > svg g")) done([now - from, most]); else c.port2.postMessage(0); }; document.querySelector(".native-now-read").click(); c.port2.postMessage(0); }));
  note(app, "until the first sentence is marked, ms", first); note(app, "the page held up for, ms at most", held); note(app, "chapters asked for", asked);
  await p.waitForTimeout(300); const [js, wasm] = await p.evaluate(() => [performance.memory.usedJSHeapSize, globalThis.$wasm?.buffer.byteLength ?? 0]); note(app, "memory of script and program, MB", (js + wasm) / 1e6);
  await c.close(); s.stop();
}
console.log(`${chapters} chapters of ${pages[0].length >> 10} KB, medians of ${rounds} rounds${slow ? `, every chapter after ${slow} ms` : ""}`);
for (const [k, v] of Object.entries(out)) console.log(`${k.padEnd(44)} React ${mid(v.React).toFixed(1).padStart(8)}   Blood ${mid(v.Blood).toFixed(1).padStart(8)}`);
await browser.close(); process.exit(0);
