// What the app asks of the page only inside a phone's shell. host.js loads this then, and never in a browser. Like that one
// it decides nothing but what cannot wait for the app: what a finger does while it moves, and what is measured in between.
let tools, held = new Uint8Array(); const read = new TextDecoder(), write = new TextEncoder(), plain_of = b => { let s = ""; for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000)); return s; }, letters_of = b => btoa(plain_of(b)), unletter = s => Uint8Array.from(atob(s), c => c.charCodeAt(0)); const root = document.documentElement, frame = () => new Promise(requestAnimationFrame), wait = ms => new Promise(done => setTimeout(done, ms));
const calm = () => matchMedia("(prefers-reduced-motion: reduce)").matches, box = q => tools.one(q)?.getBoundingClientRect() ?? null, own = (n, name) => n ? getComputedStyle(n).getPropertyValue(name).trim() : "";
// UIKit wants colours as #rrggbb. The first takes them as a stylesheet has them, the second as the browser works them out,
// with two more digits where they can be seen through.
const long = v => { if (/^#[0-9a-f]{6}$/i.test(v)) return v; const s = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/i.exec(v); return s ? `#${s[1]}${s[1]}${s[2]}${s[2]}${s[3]}${s[3]}` : ""; };
const hex = v => { const m = /^rgba?\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)\s*(?:[,/]\s*([\d.]+)(%?)\s*)?\)$/i.exec(v.trim()); if (!m) return; const two = x => Math.round(Math.min(255, Math.max(0, x))).toString(16).padStart(2, "0"), a = m[4] === undefined ? 1 : m[4] / (m[5] ? 100 : 1); return `#${m.slice(1, 4).map(x => two(+x)).join("")}${a < 1 ? two(a * 255) : ""}`; };
const solid = v => { const c = hex(v); return c?.length === 7 ? c : undefined; };
const watching = (tell, on, how) => { const eye = new MutationObserver(tell); eye.observe(on, how); return () => eye.disconnect(); }, looks = { attributes: true, attributeFilter: ["class", "data-dark-theme", "data-light-theme", "data-color-vision"] };

// The heights the stylesheet lays the page out by. iOS changes them late and without saying so, and the keyboard makes only
// the one that can be seen smaller.
function heights() {
  const v = visualViewport; let f = 0, late = 0;
  const sync = () => { f = 0; const seen = Math.max(1, Math.round(v?.height ?? innerHeight)), all = Math.max(1, Math.round(root.clientHeight || innerHeight)); root.style.setProperty("--native-viewport-height", `${seen}px`); root.style.setProperty("--native-viewport-top", `${Math.round(v?.offsetTop ?? 0)}px`); root.style.setProperty("--native-layout-height", `${all}px`); root.classList.toggle("native-keyboard-open", all - seen > 120); };
  const soon = () => { cancelAnimationFrame(f); f = requestAnimationFrame(sync); }, moved = () => { soon(); clearTimeout(late); late = setTimeout(soon, 300); }, now = () => { sync(); moved(); };
  sync(); for (const e of ["resize", "orientationchange", "pageshow"]) addEventListener(e, moved, { passive: true });
  addEventListener("operalibre:viewportchange", now); document.addEventListener("visibilitychange", () => { if (!document.hidden) now(); }); v?.addEventListener("resize", moved, { passive: true }); v?.addEventListener("scroll", soon, { passive: true }); new ResizeObserver(moved).observe(root);
}
// The page's letters grow with the size of text set in iOS, which WebKit tells only by the size of a font of its own.
function letters() {
  const x = document.createElement("span"); x.setAttribute("aria-hidden", "true"); x.style.cssText = "position:absolute;top:0;left:0;visibility:hidden;pointer-events:none;font-size:0;font:-apple-system-body"; x.textContent = "A"; root.append(x); let last = 1;
  const look = () => { const n = parseFloat(getComputedStyle(x).fontSize), s = n > 0 && Number.isFinite(n) ? Math.min(2, Math.max(0.9, n / 17)) : 1; if (s === last) return; last = s; root.style.fontSize = s === 1 ? "" : `${16 * s}px`; root.toggleAttribute("data-text-large", s >= 1.35); };
  look(); document.addEventListener("visibilitychange", () => { if (!document.hidden) look(); });
}
// A finger that slid off a button before it was lifted did not press it, though the web view says so.
function presses() {
  const what = 'button, [role="button"], a[href], summary', how = { capture: true, passive: true }; let down, left;
  document.addEventListener("pointerdown", e => { left = down = undefined; if (e.pointerType === "mouse" || !e.isPrimary) return; const on = e.target?.closest?.(what); if (on) down = { id: e.pointerId, on }; }, how);
  document.addEventListener("pointerup", e => { if (down?.id !== e.pointerId) return; const { on } = down, b = on.getBoundingClientRect(), { clientX: x, clientY: y } = e; down = undefined; if (!(x >= b.left - 12 && x <= b.right + 12 && y >= b.top - 12 && y <= b.bottom + 12) && document.elementFromPoint(x, y)?.closest(what) !== on) left = { on, at: e.timeStamp }; }, how);
  document.addEventListener("pointercancel", () => { down = undefined; }, how);
  document.addEventListener("click", e => { const l = left; left = undefined; if (l && e.timeStamp - l.at <= 1000 && l.on.contains(e.target)) { e.preventDefault(); e.stopImmediatePropagation(); } }, true);
}
// The page's own ground, sized and placed so that a sheet of it lands without a seam.
const ground = (name, page) => { const b = getComputedStyle(document.body), image = b.backgroundImage, layers = []; let deep = 0, from = 0; for (let i = 0; i <= image.length; i++) { const c = image[i]; if (c === "(") deep++; else if (c === ")") deep--; else if (i === image.length || (c === "," && !deep)) { layers.push(image.slice(from, i).trim()); from = i + 1; } }
  return { [`--${name}-ground`]: b.backgroundColor, [`--${name}-ground-image`]: image, [`--${name}-ground-size`]: layers.map(l => l.startsWith("url(") || l === "none" ? "auto" : `${innerWidth}px ${innerHeight}px`).join(", "), [`--${name}-ground-position`]: `${-(page?.left ?? 0)}px ${-(page?.top ?? 0)}px` }; };
const sheets = {
  phone: () => { const page = box(".native-shell.library-book-open > .player-pane"); return { "--phone-sheet-reach": `${Math.max(0, innerHeight - (page?.bottom ?? innerHeight))}px`, ...ground("phone-sheet", page) }; },
  ipad: () => { const page = box(".native-shell.device-ipad > .player-pane"), l = box(".native-shell.device-ipad > .library-pane"); return { "--ipad-sheet-column-travel": `${Math.max(0, l?.right ?? 0) + 48}px`, "--ipad-sheet-page-travel": `${Math.max(0, innerWidth - (page?.left ?? innerWidth)) + 48}px`, ...ground("ipad-sheet", page) }; },
  duo: () => { const page = box(".native-shell.tab-shelf.library-book-open > .player-pane"); return { "--duo-sheet-travel": `${Math.max(0, innerWidth - (page?.left ?? innerWidth)) + 48}px`, ...ground("duo-sheet", page) }; }
};
const cover_waits = () => !!tools.one(".native-shell .player-pane .large-cover:is(.cover-art-pending, .cover-art-frame:not(.is-loaded))");
const cover_drawn = async () => { const until = performance.now() + 250; while (cover_waits() && performance.now() < until) await wait(16); };
// A drawing can be put off, so what is to be watched may come a moment later.
const once_there = (id, q, then) => { if (tools.one(q)) return then(tools.one(q)); let f = 0; const look = () => { const x = tools.one(q); if (x) { tools.until(id, () => 0); then(x); } else f = setTimeout(look, 50); }; tools.until(id, () => clearTimeout(f)); look(); };
// A page of a book turns as paper: the stylesheet moves pictures of the old page and the new, while the page itself is
// where it will be. `lean`, `shown` and `travel` are how the stylesheet cuts it. Only one page turns at a time.
const lean = 0.07, shown = 0.8, travel = 1.16; let leaf, placed; const held_for = async go => { let t; await Promise.race([go, new Promise(done => { t = setTimeout(done, 1500); })]); clearTimeout(t); };
function turning(stage, to, held, change) {
  leaf?.motion.skipTransition(); const b = stage.getBoundingClientRect(), a = b.height > 0 ? Math.atan(2 * lean * b.width / b.height) : 0, reach = 1 + shown, set = { lean: `${(a * 180 / Math.PI).toFixed(3)}deg`, across: (reach * Math.cos(a) ** 2).toFixed(4), down: `${(reach * Math.sin(a) * Math.cos(a) * b.width / 100).toFixed(3)}px`, paper: getComputedStyle(stage).backgroundColor };
  for (const k in set) root.style.setProperty(`--page-turn-${k}`, set[k]); root.dataset.pageTurn = to; if (held) root.dataset.pageTurnDrag = ""; else delete root.dataset.pageTurnDrag;
  const me = { off: false }; me.motion = document.startViewTransition(async () => { if (!me.off) await held_for(change()); }); leaf = me; me.motion.ready.catch(() => 0);
  const end = () => { if (leaf !== me) return; leaf = undefined; delete root.dataset.pageTurn; delete root.dataset.pageTurnDrag; for (const k in set) root.style.removeProperty(`--page-turn-${k}`); }; me.motion.finished.then(end, end); return me;
}
// Whether the page has come that was asked for by `ask`.
const comes = ask => new Promise(done => { placed?.(); placed = done; ask(); });
// The same under a finger: the fold lies where the finger is, and from there the page falls over or is laid down again.
function lifting(stage, to, change, undo) {
  let far = 0, all, let_go, settles, there, over, f, ends; const show = () => { if (!over) for (const m of all ?? []) m.currentTime = far * (Number(m.effect?.getComputedTiming().duration) || 0); };
  const finish = async () => { if (ends) return; ends = true; if (let_go === false && there) { await held_for(comes(undo)); if (!over) await frame(); } if (!over) me.motion.skipTransition(); };
  const settle = () => { if (over) { if (let_go === false) finish(); return; } if (settles || let_go === undefined || !all) return; settles = true; const from = far, end = let_go ? 1 : 0, ms = all.length ? 140 + 280 * Math.abs(end - from) : 0, began = performance.now(), step = () => { if (over) return; const n = ms > 0 ? Math.min(1, (performance.now() - began) / ms) : 1; far = from + (end - from) * (1 - (1 - n) ** 3); show(); if (n < 1) f = requestAnimationFrame(step); else finish(); }; step(); };
  const me = turning(stage, to, true, () => { there = true; return comes(change); }), stop = () => { over = true; cancelAnimationFrame(f); for (const m of all ?? []) if (m.playState === "paused") m.play(); all = undefined; if (let_go === false) finish(); }; me.motion.finished.then(stop, stop);
  me.motion.ready.then(() => { if (over) return; all = document.getAnimations().filter(m => m.effect?.pseudoElement?.includes("(reader-page")); for (const m of all) m.pause(); show(); settle(); }, () => { if (over) return; all = []; settle(); });
  return { to, move(n) { if (over || let_go !== undefined) return; far = Math.max(0, Math.min(1, n / travel)); show(); }, drop(done) { if (let_go !== undefined) return; let_go = done; settle(); } };
}
let grip;
const marks = {}, timers = {}; let announced = false, folding;

const acts = {
  // Dresses the page for a phone: its own stylesheet in place of the trimmed one, and what follows the window.
  async dress({ ios, sheet }, answer) {
    heights(); if (ios) letters(); presses(); document.querySelector('meta[name="viewport"]')?.setAttribute("content", "width=device-width, initial-scale=1.0, viewport-fit=cover, maximum-scale=1.0, user-scalable=no");
    const old = tools.one('link[href*="app.css"]'), l = document.createElement("link"); l.rel = "stylesheet"; l.href = sheet;
    await Promise.race([new Promise(done => { l.onload = () => { old?.remove(); done(); }; l.onerror = done; document.head.append(l); }), wait(3000)]); answer(1, "");
  },
  // What a plugin says by itself: 2 once it is listened to, then 1 with every word.
  hear({ name, event }, answer, id) {
    if (!tools.cap.PluginHeaders?.some(x => x.name === name)) return answer(0, "");
    try { const n = tools.cap.nativeCallback(name, "addListener", { eventName: event }, x => answer(1, JSON.stringify(x ?? {}))); tools.until(id, () => tools.cap.nativeCallback(name, "removeListener", { eventName: event, callbackId: n }, () => 0)); answer(2, ""); } catch { answer(0, ""); }
  },
  // The phone's own files, several at once or, with `row`, one after another until one fails. Bytes travel to the phone as
  // letters. "gone" takes a whole address instead of a path, and "hold" writes what `picture` fetched.
  async disk({ all, row }, answer) {
    const fs = (what, how) => tools.cap.nativePromise("Filesystem", what, { directory: "DATA", ...how }), said = x => x?.message ?? "", absent = x => x?.code ? x.code === "OS-PLUG-FILE-0008" : x?.message === "File does not exist.";
    const does = {
      // Nothing at all for a folder that is not there, and an empty list for one with nothing in it.
      list: path => fs("readdir", { path }).catch(x => { if (absent(x)) return null; throw x; }), uri: path => fs("getUri", { path }).then(x => x.uri), src: path => fs("getUri", { path }).then(x => tools.cap.convertFileSrc(x.uri)), stat: path => fs("stat", { path }),
      mkdir: async path => { const there = () => fs("stat", { path }).then(x => x.type === "directory", () => false); if (await there()) return; try { await fs("mkdir", { path, recursive: true }); } catch (x) { if (!await there()) throw x; } },
      // A book normally has only one of its two possible folders. Only explicit absence counts as removed.
      rmdir: async path => {
        try { await fs("rmdir", { path, recursive: true }); }
        catch (x) { if (!absent(x)) throw x; }
      },
      delete: path => fs("deleteFile", { path }), gone: path => tools.cap.nativePromise("Filesystem", "deleteFile", { path }).catch(() => 0),
      rename: (from, to) => fs("rename", { from, to, toDirectory: "DATA" }), read: async path => read.decode(unletter((await fs("readFile", { path })).data)), write: (path, text) => fs("writeFile", { path, data: letters_of(write.encode(text)) }), hold: path => fs("writeFile", { path, data: letters_of(held) }),
      // A picked file is copied into the app. Bytes that are letters already are written as they are.
      copy: async (from, path) => { const { uri } = await fs("getUri", { path }); await tools.cap.nativePromise("FilePicker", "copyFile", { from, to: uri, overwrite: true }); }, raw: (path, data) => fs("writeFile", { path, data }), keep: (path, name) => { const b = tools.bytes[name]; delete tools.bytes[name]; return fs("writeFile", { path, data: letters_of(b) }); },
      // What a map of a book's text is good for.
      map: async src => { const m = await (await fetch(src)).json(); return (m?.precision ?? "sentence") !== "sentence" ? "coarse" : Array.isArray(m.fragments) && m.fragments.length ? "sentence" : "empty"; },
      // An early version kept books in the page's database, where they are not looked for any more.
      blobs: async () => { await tools.db("readonly", s => s.count()); const t = (await tools.base()).transaction("media", "readwrite"); t.objectStore("media").clear(); }
    }, one = async ([what, ...x]) => { try { return [true, await does[what](...x) ?? null]; } catch (e) { return [false, said(e)]; } };
    let out = []; if (row) for (const x of all) { out.push(await one(x)); if (!out.at(-1)[0]) break; } else for (let i = 0; i < all.length;) { const first = all[i][0], n = /^(list|src|uri|stat|map)$/.test(first) ? all.slice(i).findIndex(x => x[0] !== first) : 1, l = all.slice(i, n < 0 ? undefined : i + n); out.push(...await Promise.all(l.map(one))); i += l.length; } answer(1, JSON.stringify(out));
  },
  // The library as it was last heard: in the browser's store, and as a file for when the system has cleared that. The newer
  // of the two counts, and the file tells its age by its first letters.
  async library({ key, path }, answer) {
    const file = how => tools.cap.nativePromise("Filesystem", "readFile", { path, directory: "DATA", ...how }).then(x => read.decode(unletter(x.data))), get = k => tools.db("readonly", s => s.get(k)).catch(() => 0), known = x => Array.isArray(x) ? { cachedAt: 0, books: x } : x && Number.isFinite(x.cachedAt) && (x.bytes || Array.isArray(x.books)) ? x : null;
    const own = known(await get(key)), early = known(await get(key.slice(key.indexOf(":") + 1))); let best = early && (!own || early.cachedAt > own.cachedAt) ? early : own;
    try { const age = best && /^\{"cachedAt":(\d+),/.exec(await file({ offset: 0, length: 48 }).catch(() => "")); if (!best || !age || +age[1] > best.cachedAt) { const x = known(JSON.parse(await file())); if (x && (!best || x.cachedAt > best.cachedAt)) best = x; } } catch { /* there is none */ }
    answer(best ? 1 : 0, best?.bytes ? new Uint8Array(best.bytes) : best ? JSON.stringify(best.books) : "", best?.etag ?? "");
  },
  // Whether a book is finished is kept with the library too, or the shelf would not know it without a server.
  async mend({ key, path, id, progress }, answer) {
    await acts.library({ key, path }, async (there, said, etag) => { if (!there) return answer(0, ""); const books = JSON.parse(typeof said === "string" ? said : read.decode(said)); for (const b of books) if (b.id === id) b.progress = progress; tools.bytes.mended = write.encode(JSON.stringify(books)); await acts.shelve({ key, path, hold: "mended", etag, at: Date.now() }, answer); });
  },
  async shelve({ key, hold, etag, at, path }, answer) {
    const text = read.decode(tools.bytes[hold]); delete tools.bytes[hold]; const dir = path.slice(0, path.lastIndexOf("/"));
    let books; try { books = JSON.parse(text); } catch { return answer(0, ""); }
    if (!Array.isArray(books)) return answer(0, "");
    const file = async () => { await acts.disk({ row: true, all: [["mkdir", dir], ["write", path, `{"cachedAt":${at},"books":${text}${etag ? `,"etag":${JSON.stringify(etag)}` : ""}}`]] }, (_, s) => { if (JSON.parse(s).some(x => !x[0])) throw Error("full"); }); };
    const l = await Promise.allSettled([tools.db("readwrite", s => s.put({ cachedAt: at, etag, books }, key)), file()]); answer(l.some(x => x.status === "fulfilled") ? 1 : 0, "");
  },
  // Some bytes of a sound file, each as the character of its number, since the app takes nothing but texts. A file server that ignores the range sends all of a gigabyte, of which only these are kept.
  async part({ src, at, n }, answer) {
    if (n < 1) return answer(1, "");
    try { const r = await fetch(src, { headers: { Range: `bytes=${at}-${at + n - 1}` } }); if (!r.ok) throw 0; const c = /bytes\s+(\d+)-\d+\/(\d+|\*)/i.exec(r.headers.get("content-range") ?? ""), size = c && c[2] !== "*" ? c[2] : "", long = +(r.headers.get("content-length") ?? NaN); let skip = at - (c ? +c[1] : 0);
      if (!skip && long <= n) return answer(1, plain_of(new Uint8Array(await r.arrayBuffer())), size); const out = new Uint8Array(n); let had = 0; for (const from = r.body.getReader(); had < n;) { const { done, value } = await from.read(); if (done) break; const x = value.subarray(Math.min(skip, value.length), skip + n - had); skip = Math.max(0, skip - value.length); out.set(x, had); had += x.length; if (had >= n) from.cancel().catch(() => 0); } answer(1, plain_of(out.subarray(0, had)), size); } catch { answer(0, ""); }
  },
  // How long a sound file plays, for one that does not say so itself.
  length({ src }, answer) { const x = new Audio(); let over = false; const end = n => { if (over) return; over = true; x.removeAttribute("src"); x.load(); answer(Number.isFinite(n) ? 1 : 0, `${n}`); }; x.preload = "metadata"; x.onloadedmetadata = () => end(x.duration); x.onerror = () => end(NaN); setTimeout(() => end(NaN), 12000); x.src = src; },
  // Fetches a picture and holds it. Answers how large it is; nothing larger than `most` is taken.
  async picture({ url, most }, answer) {
    try { const r = await fetch(url, { signal: AbortSignal.timeout(15000) }); if (!r.ok || !(r.headers.get("content-type") ?? "").startsWith("image/") || +(r.headers.get("content-length") ?? 0) > most) throw 0; const parts = []; let n = 0; for (const from = r.body.getReader();;) { const { done, value } = await from.read(); if (done) break; if ((n += value.length) > most) { from.cancel(); throw 0; } parts.push(value); } if (!n) throw 0;
      held = new Uint8Array(n); let at = 0; for (const x of parts) { held.set(x, at); at += x.length; } answer(1, `${n}`); } catch { answer(0, ""); }
  },
  set({ name, value }) { value == null ? root.style.removeProperty(name) : root.style.setProperty(name, value); },
  async frames({ n, ms }, answer) { for (let i = 0; i < n; i++) await frame(); if (ms) await wait(ms); answer(1, ""); },
  // UIKit gives the page its new size after the bar has come or gone.
  settled(_, answer) { new Promise(done => { const end = () => { removeEventListener("resize", end); clearTimeout(t); done(); }, t = setTimeout(end, 300); addEventListener("resize", end); }).then(frame).then(() => answer(1, "")); },
  // The colours of the shell, now and whenever the look of the page changes.
  tones({ on, names }, answer, id) { let last; const tell = () => { const n = tools.one(on), x = names.map(k => long(own(n, k))).join("\n"); if (x !== last) answer(1, last = x); }; tools.until(id, watching(tell, root, looks)); tell(); },
  // Keeps the screen lit for as long as it is watched and the page is in sight.
  awake(_, answer, id) { let held, over = false; const see = async () => { if (document.hidden) { held?.release().catch(() => 0); held = undefined; return; } if (held && !held.released) return; try { const x = await navigator.wakeLock.request("screen"); if (over || document.hidden) return x.release(); held = x; } catch { /* the phone may refuse */ } }; document.addEventListener("visibilitychange", see); see(); tools.until(id, () => { over = true; document.removeEventListener("visibilitychange", see); held?.release().catch(() => 0); }); },
  // Whether the screen is as small as a folded phone's cover, and whether it lies on its side: as two digits, together.
  screen(_, answer, id) { const l = ["(max-width: 499px), (max-height: 499px)", "(orientation: landscape) and (max-height: 499px)"].map(q => matchMedia(q)); let last; const see = () => { const x = l.map(m => +m.matches).join(""); if (x !== last) answer(1, last = x); }; for (const m of l) m.addEventListener("change", see); tools.until(id, () => { for (const m of l) m.removeEventListener("change", see); }); see(); },
  // Before there is a shell, UIKit is told the colour of the page itself.
  ground(_, answer, id) { let sent; const tell = () => { const chrome = solid(getComputedStyle(document.body).backgroundColor); if (chrome && chrome !== sent) { sent = chrome; tools.cap.nativePromise("NativeTabs", "ground", { chrome }).catch(() => 0); } }; tools.until(id, watching(tell, root, { attributes: true, attributeFilter: looks.attributeFilter.slice(0, 3) })); tell(); },
  // Whether something stands over the page, and for a card beside the bar where it is and how dark it makes the rest.
  layers(_, answer, id) {
    let before, last;
    const dim = (open, all) => {
      const layer = open.length === 1 && open[0].matches(".shelf-menu-layer") ? open[0] : null, card = layer?.querySelector(".shelf-menu-card");
      if (card) { const s = layer.querySelector(".user-menu-scrim"), c = s && getComputedStyle(s), a = c ? +(/rgba?\([^)]*,\s*([\d.]+)\)/.exec(c.backgroundColor)?.[1] ?? 0) : 0, f = c?.getPropertyValue("backdrop-filter") ?? "none", blurred = root.dataset.foldPosture === "closed" && f !== "none" && f !== "";
        return { card: { x: card.offsetLeft, y: card.offsetTop, width: card.offsetWidth, height: card.offsetHeight }, strength: Math.min(0.9, blurred ? a + 0.2 : a), at: before && !before.closing ? before.at : Date.now() }; }
      if (open.length || !before || !all.some(x => x.matches(".shelf-menu-layer"))) return undefined; return before.closing ? before : { ...before, closing: true, at: Date.now() };
    };
    const tell = () => { const all = [...document.querySelectorAll('.modal-scrim, [aria-modal="true"]')], open = all.filter(x => !x.closest(".sheet-presence[data-closing]")); before = dim(open, all); const x = JSON.stringify({ open: open.length > 0, dim: before }); if (x !== last) answer(open.length ? 2 : 1, (last = x, before ? JSON.stringify(before) : "")); };
    tools.until(id, watching(tell, document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-closing"] })); tell();
  },
  // The launch screen lets go once the page has drawn the same word in the same place, and learns its colours for next time.
  async word(_, answer) {
    if (announced || !tools.one(".native-launch-word")) return; announced = true;
    const look = () => {
      const c = tools.one(".native-launch-cover"), w = c?.querySelector(".native-launch-word"), r = c?.querySelector(".native-launch-rule"), gilt = r && /rgba?\([^)]*\)/g.exec(getComputedStyle(r).backgroundImage.replace(/rgba\([^)]*,\s*0\)/g, ""));
      return c && { ground: solid(getComputedStyle(c).backgroundColor), ink: w ? hex(getComputedStyle(w).color) : undefined, rule: gilt ? solid(gilt[0]) : undefined };
    };
    // A quick start may have taken the cover away before two frames are over, so its colours are read before, too.
    const early = look(), s = getComputedStyle(tools.one(".native-launch-word"));
    await document.fonts.load(`${s.fontStyle} ${s.fontWeight} ${s.fontSize} ${s.fontFamily}`).catch(() => 0); await frame(); await frame();
    tools.cap.nativePromise("NativeTabs", "launchCoverShown", look() ?? early ?? {}).then(() => { root.dataset.launchHandoff = `${Math.round(performance.now())}`; }, () => 0);
  },
  // How long ago the page was opened, and the launch screen began to draw its line.
  since(_, answer) { const line = +root.dataset.launchRuleStart, gone = +root.dataset.launchHandoff; answer(1, `${performance.now()} ${line ? Math.max(0, Date.now() - line) : gone ? Math.max(0, performance.now() - gone) : 0}`); },
  // Keeps a height of one element on another as a property, but not while it is hidden.
  tall({ of, on, name }, answer, id) { once_there(id, of, x => { const to = tools.one(on); const see = () => { const h = Math.ceil(x.getBoundingClientRect().height); if (h > 0) to.style.setProperty(name, `${h}px`); }, eye = new ResizeObserver(see); see(); eye.observe(x); tools.until(id, () => { eye.disconnect(); to.style.removeProperty(name); }); }); },
  // Changes the page as one motion that the stylesheet knows by an attribute of the root. `measure` names a sheet whose way
  // is measured while its page is there; with `cover` the change waits for the picture of the page that opens.
  motion({ attr, value, measure, back, cover, unless }, answer) {
    if (unless && root.classList.contains(unless)) return answer(1, "");
    clearTimeout(timers.step); if (attr === "data-phone-sheet") root.removeAttribute("data-phone-step"); root.setAttribute(attr, value); const set = [], look = () => { for (const [k, v] of Object.entries(sheets[measure]())) { set.push(k); root.style.setProperty(k, v); } }; if (measure && back) look();
    const t = document.startViewTransition(async () => { answer(1, ""); if (measure && !back) look(); if (cover) await cover_drawn(); }); marks[attr] = t; t.ready.catch(() => 0);
    const end = () => { if (marks[attr] === t) { root.removeAttribute(attr); for (const k of set) root.style.removeProperty(k); } }; t.finished.then(end, end); if (attr === "data-fold-transition") folding = t;
  },
  // A posture of a phone that folds can change again before the last change was shown.
  skip() { folding?.skipTransition(); folding = undefined; delete marks["data-fold-transition"]; root.removeAttribute("data-fold-transition"); },
  // Holds a page that arrives a little short of its place until frames come steadily, then lets it slide.
  step({ attr, back, slow, unless }, answer) {
    if (unless && root.classList.contains(unless)) return answer(1, "");
    clearTimeout(timers[attr]); const hold = back ? "back-hold" : "open-hold"; root.setAttribute(attr, hold); answer(1, ""); const until = performance.now() + 150; let n = 0, last = performance.now();
    const go = t => { const gap = t - last; last = t; n++; if (root.getAttribute(attr) !== hold) return; if ((n < 2 || gap >= 25 || (!back && (slow || n < 4) && cover_waits())) && performance.now() < until) return requestAnimationFrame(go); root.setAttribute(attr, back ? "back" : "open"); timers[attr] = setTimeout(() => root.removeAttribute(attr), 300); }; requestAnimationFrame(go);
  },
  // An attribute that stays for a moment only.
  brief({ attr, value, ms }) { clearTimeout(timers[attr]); root.removeAttribute(attr); if (value == null) return; root.setAttribute(attr, value); timers[attr] = setTimeout(() => root.removeAttribute(attr), ms); },
  // A sheet pulled down from its top follows the finger, and answers when it was let go far enough down or fast enough.
  drag({ on }, answer, id) {
    const x = tools.one(on); if (!x) return; let from, going = false, by = 0, last = {}, speed = 0;
    const back = () => { x.style.transition = "transform 0.22s cubic-bezier(0.2, 0.8, 0.2, 1)"; x.style.transform = ""; };
    const start = e => { from = undefined; if (e.touches.length !== 1) return; const t = e.touches[0]; from = { x: t.clientX, y: t.clientY }; last = { y: t.clientY, at: e.timeStamp }; going = false; by = speed = 0; };
    const move = e => { if (!from) return; const t = e.touches[0], dy = t.clientY - from.y; if (!going) { const dx = Math.abs(t.clientX - from.x); if (Math.abs(dy) < 8 && dx < 8) return; if (dy <= 0 || dx > dy || x.scrollTop > 0) { from = undefined; return; } going = true; x.style.transition = "none"; x.style.animation = "none"; }
      e.preventDefault(); by = Math.max(0, dy); const ms = e.timeStamp - last.at; if (ms > 0) speed = (t.clientY - last.y) / ms; last = { y: t.clientY, at: e.timeStamp }; x.style.transform = `translateY(${by}px)`; };
    const end = () => { const was = going; from = undefined; going = false; if (!was) return; if (by > 0 && (by >= Math.min(120, x.offsetHeight * 0.3) || (by >= 24 && speed >= 0.5))) { x.style.transition = "transform 0.18s ease-in"; x.style.transform = `translateY(${x.offsetHeight}px)`; setTimeout(() => answer(1, ""), 160); } else back(); }, stop = () => { from = undefined; if (going) { going = false; back(); } };
    const all = [["touchstart", start, { passive: true }], ["touchmove", move, { passive: false }], ["touchend", end], ["touchcancel", stop]]; for (const [e, f, o] of all) x.addEventListener(e, f, o); tools.until(id, () => all.forEach(([e, f]) => x.removeEventListener(e, f)));
  },
  // The shelf pulled down from its top: 2 when it has come far enough, 1 when it is let go there. `sign` turns with it.
  pull({ on, sign }, answer, id) { once_there(id, on, x => {
    let from = null, by = 0; const show = n => { if (by < 64 && n >= 64) answer(2, ""); by = n; const s = tools.one(sign);
      // In the middle of the shelf, or of its first leaf where a fold goes through it: half the screen would be the hinge.
      if (s && n > 0) { const b = x.getBoundingClientRect(), f = root.dataset.foldAxis === "vertical" ? parseFloat(root.style.getPropertyValue("--fold-x")) : NaN; s.style.left = `${(b.left + (f > b.left && f < b.right ? f : b.right)) / 2}px`; }
      if (s && !s.classList.contains("refreshing")) { s.style.opacity = `${Math.min(1, n / 64)}`; s.style.transform = `translateX(-50%) rotate(${Math.round(n * 2.8)}deg)`; } }, busy = () => tools.one(sign)?.classList.contains("refreshing");
    const start = e => { if (!busy()) from = x.scrollTop <= 0 ? e.touches[0].clientY : null; }, move = e => { if (busy() || from === null) return; if (x.scrollTop > 0) { from = null; show(0); return; } const d = e.touches[0].clientY - from; show(d > 0 ? Math.min(96, d * 0.45) : 0); }, stop = () => { from = null; show(0); }, end = () => { const far = by >= 64; stop(); if (!busy() && far) answer(1, ""); };
    const all = [["touchstart", start], ["touchmove", move], ["touchend", end], ["touchcancel", stop]]; for (const [e, f] of all) x.addEventListener(e, f, { passive: true }); tools.until(id, () => all.forEach(([e, f]) => x.removeEventListener(e, f)));
  }); },
  // A swipe from the left edge, well to the right, goes back.
  edge({ on }, answer, id) { once_there(id, on, x => { let from; const start = e => { const t = e.touches[0]; from = t && { x: t.clientX, y: t.clientY }; }, end = e => { const s = from, t = e.changedTouches[0]; from = undefined; if (s && t && s.x <= 28 && t.clientX - s.x >= 72 && t.clientX - s.x >= Math.abs(t.clientY - s.y) * 1.5) answer(1, ""); }, stop = () => { from = undefined; }; const all = [["touchstart", start], ["touchend", end], ["touchcancel", stop]]; for (const [e, f] of all) x.addEventListener(e, f, { passive: true }); tools.until(id, () => all.forEach(([e, f]) => x.removeEventListener(e, f))); }); },
  // Whether it is scrolled further than this, at once and then whenever that changes.
  past({ on, by, of }, answer, id) { once_there(id, on, x => { let last; const see = () => { const n = x.scrollTop > (of ? (tools.one(of)?.offsetTop ?? Infinity) : 0) + by; if (n !== last) answer((last = n) ? 1 : 0, ""); }; x.addEventListener("scroll", see, { passive: true }); tools.until(id, () => x.removeEventListener("scroll", see)); see(); }); },
  // Where a shelf's scrolling stood, and a book's place in the window. Kept here, since it is only given back.
  stood({ on, row }, answer) { const x = tools.one(on), n = row && x?.scrollTop ? x.querySelector(row) : null; answer(1, `${x?.scrollTop ?? ""}\n${n ? n.getBoundingClientRect().top : ""}`); },
  // A book for an e-reader: fetched to the phone's cache by the phone itself, then handed to whatever the listener shares with.
  // The last one stays there, since what took it may still be reading.
  async epub({ url, token, name, title }, answer, id) {
    const fs = (what, how) => tools.cap.nativePromise("Filesystem", what, { directory: "CACHE", ...how }), folder = "kobo-export", path = `${folder}/${name}`; let gone = false; const over = tools.until(id, () => { gone = true; }), go = () => { if (gone) throw Error("cancelled"); };
    try { await fs("rmdir", { path: folder, recursive: true }).catch(() => 0); await fs("mkdir", { path: folder, recursive: true }); await fs("downloadFile", { url, headers: token ? { Authorization: `Bearer ${token}` } : {}, path }); go(); const { uri } = await fs("getUri", { path }); go(); await tools.cap.nativePromise("Share", "share", { files: [uri], title }); if (!gone) answer(1, ""); }
    catch (x) { await fs("deleteFile", { path }).catch(() => 0); if (!gone) answer(0, x?.message ?? ""); } over();
  },
  // A folded part of the page is opened and kept in the middle while the page around it still grows, until somebody touches it.
  unfold({ on }) {
    const g = tools.one(on); if (!g) return; g.open = true; timers.steady?.(); const all = g.closest(".purchase-provider-settings"), on_ios = root.matches(".native-app.platform-ios"), inputs = ["pointerdown", "wheel", "keydown"];
    const stop = timers.steady = () => { eye.disconnect(); for (const i of inputs) removeEventListener(i, stop, true); }, centre = () => { if (!g.isConnected) return stop(); if (on_ios && all) return (g.previousElementSibling?.matches(".store-settings-group[open]") ? g : all).scrollIntoView({ block: "start" }); g.scrollIntoView({ block: "center" }); g.querySelector("summary")?.scrollIntoView({ block: "nearest" }); }, eye = new ResizeObserver(centre);
    for (const i of inputs) addEventListener(i, stop, { capture: true, passive: true }); eye.observe(g); centre();
  },
  stand({ on, at, row, top }) { const x = tools.one(on); if (!x) return; if (at != null) x.scrollTop = at; const n = row && x.querySelector(row); if (n) x.scrollTop += n.getBoundingClientRect().top - top; },
  // What host.js measures for a menu, but its room ends where the small player or the tabs begin.
  room({ on, full }, answer) {
    const b = box(on), f = tools.one(full), shell = tools.one(".native-shell"); if (!b || !shell) return answer(0, ""); let floor = innerHeight; const p = document.createElement("div"); p.style.cssText = "position:fixed;visibility:hidden;pointer-events:none;height:var(--tabs-h)"; shell.append(p); floor -= p.offsetHeight; p.remove();
    const m = shell.querySelector(":scope > .mini-player")?.getBoundingClientRect(); if (m?.height && m.top > b.top && m.left < b.right && m.right > b.left) floor = Math.min(floor, m.top); answer(1, `${b.left} ${b.top} ${b.width} ${b.height} ${f?.scrollHeight ?? 0} ${floor} ${f?.offsetWidth ?? 0} ${f?.offsetHeight ?? 0} ${innerWidth}`);
  },
  // Turns a page of a book. Answers when the picture of the old one is taken and the page may change, which `placed` ends.
  leaf({ to, stage, held: by }, answer) { const x = tools.one(stage); if (!x) return answer(1, ""); if (by) { if (grip) grip.page = lifting(x, to, () => answer(1, ""), () => grip.back(to)); } else turning(x, to, false, () => comes(() => answer(1, ""))); },
  placed() { placed?.(); placed = undefined; },
  // Fingers over a book's page: "up" with how far, how long and where, "lift" when one goes sideways and may take the page
  // along, and "back" when the page was laid down again. While a page turns, the web view gives its touches to the root.
  fingers({ on, stage }, answer, id) {
    let one, at, stray = false, asked; const zone = () => tools.one(on), wide = () => tools.one(stage)?.getBoundingClientRect().width ?? 0, mine = grip = { back: to => answer(1, `back ${to}`) };
    const down = e => { at = { x: e.clientX, y: e.clientY, t: performance.now() }; asked = undefined; }, off = () => { one = at = undefined; mine.page?.drop(false); mine.page = undefined; };
    const move = e => { const w = wide(); if (!at || w <= 0) return; const dx = e.clientX - at.x; if (!mine.page) { if (Math.abs(dx) <= 12 || Math.abs(dx) < Math.abs(e.clientY - at.y) * 1.15) return; const to = dx < 0 ? "next" : "prev"; if (asked === to) return; asked = to; answer(1, `lift ${to}`); } if (mine.page) mine.page.move((mine.page.to === "next" ? -dx : dx) / w); };
    const up = e => { const from = at, page = mine.page, w = wide(); one = at = mine.page = undefined; if (page) { const far = from ? (page.to === "next" ? from.x - e.clientX : e.clientX - from.x) : 0, ms = from ? performance.now() - from.t : 0; page.drop(w > 0 && ((far >= 18 && far / Math.max(ms, 1) >= 0.35) || far / w >= 0.3)); return; } const b = zone()?.getBoundingClientRect(); if (from && b && w) answer(1, `up ${e.clientX - from.x} ${e.clientY - from.y} ${performance.now() - from.t} ${e.clientX - b.left} ${e.clientY - b.top}`); };
    const within = e => zone()?.contains(e.target), strayed = e => e.pointerId === one && !within(e), gone = () => { stray = false; off(); };
    const all = { pointerdown: e => { if (e.isPrimary && one !== undefined && e.pointerId !== one) gone(); if (within(e)) { one = e.pointerId; down(e); try { zone().setPointerCapture(e.pointerId); } catch { /* it ends where it is lifted */ } return; } const b = zone()?.getBoundingClientRect(); if (e.target !== root || !root.dataset.pageTurn || !b || e.clientX < b.left || e.clientX > b.right || e.clientY < b.top || e.clientY > b.bottom) return; stray = true; one = e.pointerId; down(e); },
      pointermove: e => { if (stray ? within(e) : within(e) || strayed(e)) move(e); }, pointerup: e => { if (!stray && !strayed(e) && !within(e)) return; stray = false; up(e); }, pointercancel: e => { if (stray || strayed(e) || within(e)) gone(); }, visibilitychange: () => { if (document.visibilityState === "hidden") gone(); } };
    for (const k in all) document.addEventListener(k, all[k], true); tools.until(id, () => { for (const k in all) document.removeEventListener(k, all[k], true); if (grip === mine) grip = undefined; if (leaf) { leaf.off = true; leaf.motion.skipTransition(); } });
  },
  // The reader rises over the player, which keeps the bar's room until it is covered.
  arrive() { root.removeAttribute("data-reader-waiting"); root.style.setProperty("--reader-held-tabs-top", getComputedStyle(root).getPropertyValue("--native-tabs-top")); root.setAttribute("data-reader-arriving", ""); setTimeout(() => { root.removeAttribute("data-reader-arriving"); root.style.removeProperty("--reader-held-tabs-top"); }, 300); },
  into({ on }) { tools.one(on)?.scrollIntoView({ behavior: "smooth", block: "start" }); },
  // Hangs a card below the button it belongs to for as long as it is there.
  hang({ card, from, clear }, answer, id) {
    const x = tools.one(card), a = tools.one(from); if (!x || !a) return; const pane = a.closest(".library-pane");
    // The iPad's card grows a little rather than cut through a button beneath it.
    const grow = () => { x.style.removeProperty("--shelf-menu-width"); x.style.removeProperty("min-height"); if (!pane) return; const all = [...pane.querySelectorAll("button, a[href], input, select, .continue-reading-row")].map(n => n.getBoundingClientRect()).filter(r => r.width > 0 && r.height > 0), top = x.offsetTop, right = x.offsetLeft + x.offsetWidth, l0 = x.offsetLeft, b0 = top + x.offsetHeight; let left = l0, bottom = b0;
      for (let k = 0; k < 4; k++) { let moved = false; for (const r of all) { if (r.right <= left || r.left >= right || r.bottom <= top || r.top >= bottom) continue; if (r.bottom > bottom && bottom - r.top > 16 && r.bottom + 8 - b0 <= 80) { bottom = r.bottom + 8; moved = true; } if (r.left < left && l0 - (r.left - 8) <= 80) { left = r.left - 8; moved = true; } } if (!moved) break; } if (left < l0) x.style.setProperty("--shelf-menu-width", `${right - left}px`); if (bottom > b0) x.style.setProperty("min-height", `${bottom - top}px`); };
    const put = () => { const b = a.getBoundingClientRect(); x.style.setProperty("--shelf-menu-top", `${b.bottom + 8}px`); x.style.setProperty("--shelf-menu-end", `${root.clientWidth - b.right}px`); if (clear && x.querySelector(".user-menu-account")) grow(); };
    put(); const eye = new ResizeObserver(put); for (const n of [root, a, pane]) if (n) eye.observe(n); addEventListener("operalibre:viewportchange", put); document.addEventListener("scroll", put, true); tools.until(id, () => { eye.disconnect(); removeEventListener("operalibre:viewportchange", put); document.removeEventListener("scroll", put, true); });
    // The open Duo draws it late, when its entrance is almost over, so that waits until frames come steadily.
    if (root.dataset.foldAxis && root.dataset.foldPosture !== "closed") { const l = x.getAnimations(); if (l.length) { l.forEach(m => m.pause()); const until = performance.now() + 200; let last = performance.now(), n = 0; const go = t => { const gap = t - last; last = t; n++; if ((n >= 2 && gap < 25) || performance.now() >= until) l.forEach(m => m.playState === "paused" && m.play()); else requestAnimationFrame(go); }; requestAnimationFrame(go); } }
  }
};
// Hands a file to whatever the listener shares with. Android's web view has no such thing of its own. Only the newest is kept,
// since what took it may read it later.
export async function give(file, name, title) {
  const fs = (what, how) => tools.cap.nativePromise("Filesystem", what, { directory: "CACHE", recursive: true, ...how }); await fs("rmdir", { path: "shared-clips" }).catch(() => 0);
  const { uri } = await fs("writeFile", { path: `shared-clips/${name}`, data: letters_of(new Uint8Array(await file.arrayBuffer())) });
  try { await tools.cap.nativePromise("Share", "share", { title, files: [uri] }); } catch (x) { if (!/cancel/i.test(x?.message)) throw x; }
}
export default function (d, answer, id, with_) { tools = with_; acts[d.do](d, answer, id); }
