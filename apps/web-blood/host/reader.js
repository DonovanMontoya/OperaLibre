// The page of a book in its frame, loaded with the reader. It lays out, measures, marks and scrolls what the app says and
// tells what was tapped; which page that is, what may be in it and where a place lies, the app knows.
// Nodes go by their number in the list `told` hands over, letters as JavaScript counts them.
const SVG = "http://www.w3.org/2000/svg"; let stage, box, view, frame, svg, say, eye, nodes = [], spots, bytes, urls = [], finger, turn = 0;
const doc = () => frame?.contentDocument, make = (tag, css) => { const x = document.createElement(tag); x.style.cssText = css; return x; };
// Every element and text below the page's root: `["p","id"]` goes into one, a number says how many to leave.
function told(d) {
  nodes = [d]; const out = []; let up = 0; const flush = () => { if (up) { out.push(up); up = 0; } }, add = x => { x.$n = nodes.push(x) - 1; };
  const into = (x, deep) => { flush(); add(x); const id = x.getAttribute("id"); out.push(id ? [x.localName, id] : [x.localName]); if (deep) for (let c = x.firstChild; c; c = c.nextSibling) { if (c.nodeType === 1) into(c, true); else if (c.nodeType === 3) { flush(); add(c); out.push(c.data); } } up++; };
  const root = d.documentElement; flush(); add(root); out.push([root.localName]); for (const c of root.children) into(c, c === d.body); return out;
}
const range = (a, i, b = a, k = i) => { const r = doc().createRange(); r.setStart(a, i); r.setEnd(b, k); return r; };
const solid = r => { for (const x of r.getClientRects()) if (x.width > 0 || x.height > 0) return x; const x = r.getBoundingClientRect(); return x.width > 0 || x.height > 0 ? x : null; };
const letter = (n, i) => solid(range(n, i, n, Math.min(i + 1, n.data.length)));
// Where the texts stand, measured once for every way the page is laid out.
const places = () => spots ??= nodes.filter(x => x.nodeType === 3 && x.data.trim() && doc().body.contains(x)).map(x => { const r = doc().createRange(); r.selectNodeContents(x); const at = []; for (const b of r.getClientRects()) if (b.width || b.height) at.push(b.left, b.right); return [x, at]; });
// The first or last letter of a text whose left edge lies between the two; letters come in reading order.
function edge(n, from, to, back, last) {
  let lo = 0, hi = n.data.length - 1, best = -1; const inside = b => b.left >= from - 1 && b.left < to - 1;
  while (lo <= hi) { const mid = (lo + hi) >> 1, b = letter(n, mid); if (!b) { if (last) hi = mid - 1; else lo = mid + 1; continue; }
    const before = back ? b.left >= to - 1 : b.left < from - 1, after = back ? b.left < from - 1 : b.left >= to - 1; if (inside(b)) best = mid; if (last ? after : !before) hi = mid - 1; else lo = mid + 1; }
  if (best < 0) for (let i = last ? n.data.length - 1 : 0; i >= 0 && i < n.data.length; i += last ? -1 : 1) if (/\S/.test(n.data[i])) { const b = letter(n, i); if (b && inside(b)) { best = i; break; } }
  return best < 0 ? (last ? n.data.length : 0) : last ? Math.min(best + 1, n.data.length) : best;
}
// "text letter text letter" of what is between the two, "node" of a picture there, or nothing.
function seen({ from, to, back }) {
  let a, b; for (const [x, at] of places()) { let here = false, past = false; for (let i = 0; i < at.length; i += 2) { if (at[i] >= from - 1 && at[i] < to - 1) { here = true; break; } if (back ? at[i + 1] <= from + 1 : at[i] >= to - 1) past = true; } if (here) { a ??= x; b = x; } else if (past && a) break; }
  if (a) return `${a.$n} ${edge(a, from, to, back, false)} ${b.$n} ${edge(b, from, to, back, true)}`;
  for (const x of doc().body.querySelectorAll("img, svg")) { const r = x.getBoundingClientRect(); if (r.width > 0 && r.height > 0 && r.right > from + 1 && r.left < to - 1) return `${x.$n}`; } return "";
}
const size = () => { const d = doc(), r = d.documentElement, s = d.defaultView.getComputedStyle(r), b = d.defaultView.getComputedStyle(d.body); return { wide: Math.max(r.scrollWidth, d.body.scrollWidth), writing: s.writingMode, way: s.direction, bodyWay: b.direction, line: parseFloat(b.lineHeight) || 32, set: r.hasAttribute("dir") }; };
// What a page looks like: its sheets by name, its root's own properties and the size of its letters.
function dress({ sheets, root, letters, way, width, height, sized }) {
  const d = doc(), r = d.documentElement; for (const [k, v] of Object.entries(root ?? {})) r.style.setProperty(k, v); if (letters) d.body.style.fontSize = letters; if (way) r.dir = way;
  for (const [id, text] of Object.entries(sheets ?? {})) { let x = d.getElementById(id); if (!x) { x = d.createElement("style"); x.id = id; (d.head ?? r).append(x); } if (x.textContent !== text) x.textContent = text; }
  if (sized) { box.style.width = `${width}px`; box.style.height = `${height}px`; }
  frame.style.width = `${width}px`; frame.style.height = `${height}px`; spots = undefined;
}
// The letter under a point of the frame: its text, its number and whether the point is on its line.
function under(x, y) {
  const d = doc(), c = d.caretPositionFromPoint?.(x, y), r = c ? null : d.caretRangeFromPoint?.(x, y); let n = c?.offsetNode ?? r?.startContainer, i = c?.offset ?? r?.startOffset ?? 0; if (!n) return "";
  const on = n.nodeType === 3 && [...(q => { q.selectNodeContents(n); return q; })(d.createRange()).getClientRects()].some(b => x >= b.left - 6 && x <= b.right + 6 && y >= b.top - 6 && y <= b.bottom + 6); return n.$n === undefined ? "" : `${n.$n} ${i} ${on ? 1 : 0}`;
}
function hear(d) {
  const near = (t, what) => t?.closest?.(what) ? 1 : 0, link = t => { const a = t?.closest?.("a, area"); return (a?.getAttribute("href") ?? a?.getAttribute("xlink:href"))?.trim() ?? ""; };
  // No link in a book leads out of its frame; the app turns to those within it.
  d.addEventListener("click", x => { const t = x.target; if (near(t, "a, area")) x.preventDefault(); say(2, JSON.stringify(["click", x.clientX, x.clientY, near(t, "a, button, input, textarea, select, svg"), link(t)])); });
  d.addEventListener("auxclick", x => { if (near(x.target, "a, area")) x.preventDefault(); });
  d.addEventListener("touchstart", x => { const t = x.touches[0]; finger = t && [t.clientX, t.clientY, performance.now()]; }, { passive: true });
  // A finger would drag the wide page sideways, and tear it between two columns.
  d.addEventListener("touchmove", x => x.preventDefault(), { passive: false });
  d.addEventListener("touchend", x => { const t = x.changedTouches[0], f = finger; finger = undefined; if (f && t) say(2, JSON.stringify(["lift", t.clientX, t.clientY, near(x.target, "a, button, input, textarea, select"), "", t.clientX - f[0], t.clientY - f[1], performance.now() - f[2]])); });
  d.addEventListener("keydown", x => { if (["ArrowRight", "PageDown", "ArrowLeft", "PageUp"].includes(x.key)) { x.preventDefault(); say(2, JSON.stringify(["key", 0, 0, 0, x.key])); } });
  // What arrives late moves the text along.
  const late = () => { spots = undefined; say(2, '["late"]'); }; d.defaultView.addEventListener("load", late); d.addEventListener("load", x => { if (x.target !== d) late(); }, true); d.fonts?.addEventListener("loadingdone", late);
}
const drop = () => { turn++; frame?.remove(); svg?.remove(); frame = svg = spots = undefined; nodes = []; };

const acts = {
  // The room for pages in `on`; from then on its size and all that happens in the page is told.
  begin({ on }, answer, id, { until }) {
    stage = document.querySelector(on); if (!stage) return answer(0, ""); say = answer; box = make("div", "position: relative; width: 100%; height: 100%; overflow: hidden;"); box.className = "epub-container"; view = make("div", "position: relative; height: 100%; width: 100%;"); view.className = "epub-view"; box.append(view); stage.append(box);
    const own = box, tell = () => { const b = stage.getBoundingClientRect(); say(2, JSON.stringify(["size", b.width, b.height])); }; eye = new ResizeObserver(tell); eye.observe(stage);
    until(id, () => { eye.disconnect(); drop(); own.remove(); for (const u of urls) URL.revokeObjectURL(u); urls = []; bytes = undefined; });
  },
  // Shows a page. The frame runs no script and sends no form; `html` begins with what the page may load.
  async page({ html, title, width, height, ...how }, answer) {
    drop(); const mine = turn, f = frame = make("iframe", `border: none; display: block; width: ${width}px; height: ${height}px;`); f.setAttribute("scrolling", "no"); f.setAttribute("sandbox", "allow-same-origin"); f.setAttribute("title", title); let done = false; f.addEventListener("load", () => { done = true; }, { once: true }); f.srcdoc = html; view.append(f);
    // The text is there before its pictures are, and need not wait for them.
    const ready = () => { const d = f.contentDocument; return done || (d?.URL === "about:srcdoc" && d.readyState !== "loading"); }; while (!ready()) { await new Promise(go => { const c = new MessageChannel(); c.port1.onmessage = go; c.port2.postMessage(0); }); if (mine !== turn) return; }
    const d = doc(); if (!d?.body) return answer(0, ""); hear(d); dress({ width, height, ...how });
    svg = document.createElementNS(SVG, "svg"); svg.style.cssText = "position: absolute; top: 0px; left: 0px; pointer-events: none; overflow: visible;"; view.append(svg); const tree = told(d); answer(1, JSON.stringify({ ...size(), tree }));
  },
  dress(how, answer) { dress(how); answer(1, JSON.stringify(size())); },
  // How wide all pages are together, and how far along they stand. Then what can be seen there.
  show({ wide, height, left, ...look }, answer) { if (wide) { for (const x of [frame, view]) { x.style.width = `${wide}px`; x.style.height = `${height}px`; } svg.setAttribute("width", wide); svg.setAttribute("height", height); spots = undefined; } if (left != null) box.scrollLeft = left; answer(1, look.to ? seen(look) : ""); },
  // Where a letter or an element stands: left, right, top and bottom in the frame.
  where({ node, at }, answer) { const n = nodes[node]; let b = n?.nodeType === 3 ? at < n.data.length ? letter(n, at) : solid(range(n, at)) : n?.getBoundingClientRect?.(); answer(b ? 1 : 0, b ? `${b.left} ${b.right} ${b.top} ${b.bottom}` : ""); },
  // With `on` the point counts from that element; then how far it is into the stage comes first.
  under({ x, y, on }, answer) { let at = ""; if (on) { const a = document.querySelector(on).getBoundingClientRect(), s = stage.getBoundingClientRect(), f = (frame ?? stage).getBoundingClientRect(); at = `${a.left + x - s.left} ${s.width} `; x += a.left - f.left; y += a.top - f.top; } answer(1, at + (frame && doc() ? under(x, y) : "")); },
  // Marks a stretch of text, or nothing.
  mark({ from, to, name, look, blend }) {
    svg?.replaceChildren(); if (!from || !svg) return; const all = [...range(nodes[from[0]], from[1], nodes[to[0]], to[1]).getClientRects()].filter(b => b.width > 0 && b.height > 0); if (!all.length) return;
    const g = document.createElementNS(SVG, "g"); g.setAttribute("class", name); g.style.cssText = "pointer-events: auto; cursor: pointer;"; for (const [k, v] of Object.entries(look)) g.setAttribute(k, v); g.style.mixBlendMode = blend; g.addEventListener("click", x => { x.stopPropagation(); say(2, '["mark"]'); });
    for (const b of all) { const r = document.createElementNS(SVG, "rect"); for (const [k, v] of [["x", b.left], ["y", b.top], ["width", b.width], ["height", b.height], ["rx", 2]]) r.setAttribute(k, v); g.append(r); } svg.append(g);
  },
  // The book's archive stays here. `take` answers how large it is, `piece` hands over some of its bytes, and `file` makes a
  // piece of it, or bytes the app unpacked, into something a page can load.
  async take({ file }, answer, id, { files }) { const f = files[file]; delete files[file]; bytes = new Uint8Array(await f[0].arrayBuffer()); answer(1, `${bytes.length}`); },
  piece({ from, to }, answer) { answer(1, bytes ? bytes.subarray(from, to) : new Uint8Array(), "", -2); },
  file({ from, to, held, type }, answer, id, { held_bytes }) { const b = held ? held_bytes[held] : bytes.subarray(from, to); delete held_bytes[held]; const u = URL.createObjectURL(new Blob([b], { type })); urls.push(u); answer(1, u); },
  close: drop,
  // Moves only what `on` itself scrolls, so that `to` stands in its middle, when it is out of sight or `always`.
  middle({ on, to, always }) { requestAnimationFrame(() => { const x = document.querySelector(on), y = x?.querySelector(to); if (!y) return; const top = y.offsetTop - x.scrollTop; if (always || top < 0 || top + y.offsetHeight > x.clientHeight) x.scrollTop = Math.max(0, y.offsetTop - x.clientHeight / 2 + y.offsetHeight / 2); }); },
  // The screen stays lit while a book is open and the page in sight. A browser may refuse, and nothing is lost then.
  awake(_, answer, id, { until }) {
    const lock = navigator.wakeLock; let held, asks = false, over = false; if (!lock) return;
    const see = async () => { if (over || document.visibilityState !== "visible") { const h = held; held = undefined; h?.release().catch(() => 0); return; } if (held || asks) return; asks = true; try { const h = await lock.request("screen"); if (over || document.visibilityState !== "visible" || h.released) await h.release(); else { held = h; h.addEventListener("release", () => { if (held === h) held = undefined; }, { once: true }); } } catch { /* refused */ } finally { asks = false; } };
    document.addEventListener("visibilitychange", see); see(); until(id, () => { over = true; document.removeEventListener("visibilitychange", see); see(); });
  },
  // Lends the archive to whoever writes it to the phone.
  lend(_, answer, id, { held_bytes }) { held_bytes.whole = bytes; },
  // While the reader fills the window, what is behind it stays where it is.
  still({ on }) { document.body.style.overflow = on ? "hidden" : ""; }
};
export default ({ act, ...how }, answer, id, tools) => acts[act](how, answer, id, tools);
