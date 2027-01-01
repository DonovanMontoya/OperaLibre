// Made-up EPUBs, and a server that hands them out file by file or, as older ones do, only whole. For the scripts that
// compare the reader. Every run makes the same books.
import zlib from "node:zlib"; import { png } from "./shelf_books.mjs"; import { heardBook, player } from "./player_books.mjs";
const crc = b => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c >>> 1 ^ (c & 1 ? 0xEDB88320 : 0); } return ~c >>> 0; };
// A ZIP archive of `files`, name to text or bytes. Pictures are stored as they are and the rest is packed.
export function zip(files, tweak = () => ({})) {
  const out = [], list = []; let at = 0;
  for (const [name, text] of Object.entries(files)) {
    const plain = Buffer.from(text), stored = /\.(png|jpg)$|^mimetype$/.test(name), data = stored ? plain : zlib.deflateRawSync(plain), n = Buffer.from(name), t = { method: stored ? 0 : 8, size: plain.length, packed: data.length, ...tweak(name) }, h = Buffer.alloc(30), c = Buffer.alloc(46);
    h.writeUInt32LE(0x04034b50, 0); h.writeUInt16LE(20, 4); h.writeUInt16LE(t.method, 8); h.writeUInt32LE(crc(plain), 14); h.writeUInt32LE(t.packed, 18); h.writeUInt32LE(t.size, 22); h.writeUInt16LE(n.length, 26);
    c.writeUInt32LE(0x02014b50, 0); c.writeUInt16LE(20, 4); c.writeUInt16LE(20, 6); c.writeUInt16LE(t.method, 10); c.writeUInt32LE(crc(plain), 16); c.writeUInt32LE(t.packed, 20); c.writeUInt32LE(t.size, 24); c.writeUInt16LE(n.length, 28); c.writeUInt32LE(t.at ?? at, 42);
    out.push(h, n, data); list.push(c, n); at += 30 + n.length + data.length;
  }
  const l = Buffer.concat(list), e = Buffer.alloc(22); e.writeUInt32LE(0x06054b50, 0); e.writeUInt16LE(list.length / 2, 8); e.writeUInt16LE(list.length / 2, 10); e.writeUInt32LE(l.length, 12); e.writeUInt32LE(at, 16); return Buffer.concat([...out, l, e]);
}
const WORDS = "the old harbour lay quiet under a thin rain while the lamps along the quay were lit one after another and somebody far away was singing about ships that never came home again".split(" ");
let seed = 1; const next = n => (seed = seed * 48271 % 2147483647) % n;
export const sentence = (k, c) => { const n = 6 + next(16); return `${c ? `In chapter ${c}, sentence ${k}: ` : ""}${Array.from({ length: n }, () => WORDS[next(WORDS.length)]).join(" ")}${"..!?"[next(4)]}`.replace(/^./, x => x.toUpperCase()); };
export const page = (title, body, head = "") => `<?xml version="1.0" encoding="utf-8"?>\n<!DOCTYPE html>\n<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">\n<head><title>${title}</title><link rel="stylesheet" type="text/css" href="../style.css"/>${head}</head>\n<body>\n${body}\n</body>\n</html>`;
// Chapters of `paragraphs` paragraphs with four sentences each; `said` lists the sentences of each.
export function chapters(n, paragraphs = 18) {
  seed = 7; const said = [], pages = [];
  for (let c = 1; c <= n; c++) { const mine = [], body = [`<h2 id="top${c}">Chapter ${c}</h2>`]; for (let k = 0; k < paragraphs; k++) { const s = Array.from({ length: 4 }, (_, i) => sentence(k * 4 + i + 1, c)); mine.push(...s); body.push(`<p${k === 9 ? ` id="mid${c}"` : ""}>${s[0]} <em>${s[1]}</em> ${s[2]} ${s[3]}</p>`); } if (c === 2) body.splice(5, 0, `<p><img src="../images/map.png" alt="A map"/></p>`); if (c === 1) body.push(`<p>See <a href="c3.xhtml#mid3">the third chapter</a> or <a href="#mid1">above</a>, not <a href="https://example.com/">elsewhere</a>.</p>`); said.push(mine); pages.push(page(`Chapter ${c}`, body.join("\n"))); }
  return { said, pages };
}
// The files of a book with these pages. `more` adds or replaces files and `spine` what stands in the package's own list.
export function epubFiles(pages, { more = {}, items = "", spine = null, nav = null, spineTag = "<spine>", meta = "" } = {}) {
  const id = i => `c${i + 1}`;
  return { mimetype: "application/epub+zip", "META-INF/container.xml": `<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>`,
    "OPS/book.opf": `<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Made up</dc:title>${meta}</metadata><manifest><item id="nav" href="nav.xhtml" properties="nav" media-type="application/xhtml+xml"/><item id="css" href="style.css" media-type="text/css"/><item id="map" href="images/map.png" media-type="image/png"/>${pages.map((_, i) => `<item id="${id(i)}" href="Text/${id(i)}.xhtml" media-type="application/xhtml+xml"/>`).join("")}${items}</manifest>${spineTag}${spine ?? pages.map((_, i) => `<itemref idref="${id(i)}"/>`).join("")}</spine></package>`,
    "OPS/nav.xhtml": nav ?? `<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol>${pages.map((_, i) => `<li><a href="Text/${id(i)}.xhtml">Chapter ${i + 1}</a>${i === 2 ? `<ol><li><a href="Text/c3.xhtml#mid3">Half way</a></li></ol>` : ""}</li>`).join("")}</ol></nav></body></html>`,
    "OPS/style.css": "h2 { text-align: center; margin: 2em 0 1em; } p { margin: 0; text-indent: 1.2em; } em { font-style: italic; }", "OPS/images/map.png": png(300, 200, [90, 120, 60]), ...Object.fromEntries(pages.map((p, i) => [`OPS/Text/${id(i)}.xhtml`, p])), ...more };
}
const TYPES = { xhtml: "application/xhtml+xml", css: "text/css", png: "image/png", opf: "application/xml", xml: "application/xml", ncx: "application/xml", svg: "image/svg+xml", html: "text/html" };
/** A book `id` of ten minutes with this EPUB, and what the server says about it. `whole` has no files one by one. */
export function readBook(id, files, more = {}) { return heardBook(id, [600], more.marks ?? [0, 100, 200, 300, 400, 500], { title: `Book ${id}`, readingFile: { id: `f-${id}`, fileName: `${id}.epub`, extension: "epub", contentType: "application/epub+zip", url: `/api/books/${id}/companions/f-${id}` }, companions: [{ id: `f-${id}`, fileName: `${id}.epub`, extension: "epub", contentType: "application/epub+zip", url: `/api/books/${id}/companions/f-${id}`, kind: "book", sizeBytes: 9, textCharacters: 5600 }, ...(more.papers ?? [])], ...more.book, $files: files, $archive: more.archive }); }
export function reading(books, { places = {}, whole = false, more = {} } = {}) {
  const api = player(books.map(({ $files, $archive, ...b }) => b), places, more);
  for (const b of books) if (b.$files) { const at = `/api/books/${b.id}/companions/f-${b.id}`, all = b.$archive ?? zip(b.$files);
    api[`GET ${at}`] = [200, all, { "content-type": "application/epub+zip" }];
    if (!whole) for (const [name, x] of Object.entries(b.$files)) { const path = `${at}/entries/${name.split("/").map(encodeURIComponent).join("/")}`; api[`GET ${path}`] ??= [200, Buffer.from(x), { "content-type": TYPES[name.split(".").pop()] ?? "text/plain" }]; } }
  return api;
}
// What is in the frame and which part of it can be seen: the page's own elements and texts, the letters in sight, and marks.
export const inside = async p => {
  await p.waitForFunction(() => { const f = document.querySelector(".epub-view iframe"), d = f?.contentDocument; return document.querySelector(".epub-error") || !document.querySelector(".epub-reader:has(.epub-stage)") || (d?.URL === "about:srcdoc" && d.readyState === "complete" && d.getElementById("__operalibre-layout-style") && !document.querySelector(".epub-loading")); }, null, { timeout: 4000 }).catch(() => 0);
  let last; for (let i = 0; i < 20; i++) { const now = await p.evaluate(() => { const f = document.querySelector(".epub-view iframe"); if (!f) return "no page"; const d = f.contentDocument, box = document.querySelector(".epub-container"), at = box.scrollLeft, w = box.clientWidth, own = x => { const n = x.localName; if (x.nodeType === 3) return JSON.stringify(x.data.replace(/\s+/g, " ")); if (x.nodeType === 8) return "<!---->"; if (x.nodeType !== 1) return ""; const keep = [...x.attributes].filter(a => /^(id|class|alt|style|colspan|width|height|dir)$/.test(a.name)).map(a => ` ${a.name}=${a.value}`).sort().join(""); return `<${n}${keep}>${/^(script|style|iframe|title|textarea|noembed|noframes|xmp)$/.test(n) ? "" : [...x.childNodes].map(own).join("")}</>`; };
    const seen = [], walk = d.createTreeWalker(d.body, NodeFilter.SHOW_TEXT); for (let n; (n = walk.nextNode());) { for (let i = 0; i < n.data.length; i += 7) { const r = d.createRange(); r.setStart(n, i); r.setEnd(n, i + 1); const b = r.getClientRects()[0]; if (b && b.left >= at - 1 && b.left < at + w - 1) seen.push(n.data[i]); } }
    const look = x => { const s = d.defaultView.getComputedStyle(x); return [s.color, s.backgroundColor, s.fontSize, s.fontFamily, s.lineHeight, s.direction, s.writingMode].join(" "); };
    /* A blank after the last element shows nowhere. */ return [own(d.body).replace(/" "<\/>$/, "</>"), `seen ${seen.join("")}`, `at ${at} of ${f.offsetWidth} x ${f.offsetHeight}, page ${w}`, `look ${look(d.body)}`, f.getAttribute("sandbox"), d.querySelector("meta[http-equiv]")?.content, ...[...document.querySelectorAll(".epub-view > svg g")].map(g => `mark ${[...g.attributes].map(a => a.name + "=" + a.value).sort().join(" ")} ${[...g.children].map(r => ["x", "y", "width", "height"].map(k => Math.round(r.getAttribute(k))).join(",")).join(" ")}`)].join("\n"); }); if (now === last) break; last = now; await p.waitForTimeout(60); }
  return last; };
