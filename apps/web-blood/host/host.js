// Runs the Blood app in a page. It passes events in and carries out what the app asks for; it decides nothing itself.
// The numbers of the changes match dom/page.blood.
const read = new TextDecoder(), write = new TextEncoder(), SVG = "http://www.w3.org/2000/svg";
const SVG_TAGS = new Set(["svg", "path", "circle", "rect", "line", "polyline", "polygon", "ellipse", "g", "defs", "linearGradient", "stop", "use", "clipPath", "mask", "text"]);

export async function open(bytes, root) {
  const e = (await WebAssembly.instantiateStreaming(bytes, {})).instance.exports;
  e.__wasm_call_ctors?.();
  const nodes = [root], names = [], said = [];
  let room = 0, at = 0, waiting = false;
  // Changing the page can itself cause events. They wait until the change is done, but for the keyboard's place: an element
  // that goes takes it along, and the app, which let it go, has nothing to learn from that.
  let busy = false; const held = [];
  // A fault inside the app ends it for good, so the page is loaded again; twice within a minute, it is left standing.
  // A book that was open may be the reason, so none opens by itself then.
  function broken(x) {
    console.error(x); let last = 0; try { for (const k of Object.keys(localStorage)) if (/^operalibre\.reader\..*\.open$/.test(k)) localStorage.setItem(k, "0"); } catch { /* a private window */ } try { last = +sessionStorage.getItem("operalibre.crashed"); sessionStorage.setItem("operalibre.crashed", Date.now()); } catch { return; }
    if (Date.now() - last > 60000) location.reload();
  }
  // Hands bytes to one of the app's functions.
  const give = (said, call) => { const b = typeof said === "string" ? write.encode(said) : said, p = e.blood_alloc(b.length || 1, 16) >>> 0; new Uint8Array(e.memory.buffer).set(b, p); try { return call(p, b.length); } catch (x) { broken(x); throw x; } finally { e.blood_free(p, b.length || 1); } };

  // Before every message the app hears how the sound stands, and what another tab wrote under the keys it minds, so that it
  // never judges by a clock or a journal of a moment ago.
  const minded = new Map(), kept = (k, v) => { try { give(`${k}\n${v ?? ""}`, (p, n) => e.page_stored(app, v === null ? 0 : 1, p, n)); } catch { /* told above */ } };
  function fresh() {
    const m = document.querySelector(".shell > audio"); if (m) e.page_sound(app, m.currentTime, m.duration, m.currentSrc && m.currentSrc === m.src ? m.readyState : 0, m.paused ? 1 : 0, m.error?.code ?? 0);
    for (const [k, last] of minded) { let v = last; try { v = localStorage.getItem(k); } catch { /* a private window */ } if (v !== last) { minded.set(k, v); kept(k, v); } }
  }
  addEventListener("storage", x => { if (x.key && !minded.has(x.key)) kept(x.key, x.newValue); });
  // What an element's event comes with: where the pointer was, or for sound where it is, how long, how ready and how fast.
  const place = (event, node) => {
    const m = event.target;
    if (m instanceof HTMLMediaElement) return [m.currentTime, m.duration || 0, m.readyState, m.playbackRate];
    if (event.type === "scroll") return [node.scrollLeft, node.scrollTop, node.clientWidth, node.clientHeight];
    // While a finger is held on it, an element counts as standing where it stood when that began.
    // Measuring makes the browser lay out the page, so only the events of a pointer or a finger say where it is.
    if (!/^(pointer|touch)/.test(event.type)) return [0, 0, 0, 0];
    const box = /^(pointer|touch)move$/.test(event.type) && node.$box || node.getBoundingClientRect(); const t = event.touches?.[0] ?? event; return [(t.clientX ?? 0) - box.left, (t.clientY ?? 0) - box.top, box.width, box.height];
  };
  // With 16 when the event began on the element itself; for the keyboard's place, 32 when it was or goes further down the
  // page and 64 when it stays within the element.
  const mods = (event, node) => { const o = event.relatedTarget; return event.shiftKey | event.ctrlKey << 1 | event.altKey << 2 | event.metaKey << 3 | (event.target === node) << 4
    | (o instanceof Node && (node.compareDocumentPosition(o) & 4) > 0) << 5 | (o instanceof Node && node.contains(o)) << 6; };
  // "keydown.stop=Escape End" is only about those keys, with .free not together with a key for commands, and with .plain not when any other key is held or somebody took it. With .own only what began on the element itself counts.
  const meant = (how, event) => { const at = how.indexOf("="); return (at < 0 || how.slice(at + 1).split(" ").includes(event.key === " " ? "Space" : event.key)) && !(how.includes(".free") && (event.ctrlKey || event.altKey || event.metaKey)) && !(how.includes(".plain") && (event.defaultPrevented || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey)); };
  function heard(event) {
    const node = event.currentTarget, t = event.target, how = node.$on.get(event.type);
    // One that is gone has given up its number, and what it still says would be taken for the words of its successor.
    if (nodes[node.$id] !== node) return;
    if (!meant(how, event)) return;
    if (how.includes(".pressed") && !event.buttons || how.includes(".main") && event.button) return;
    // Only on the element itself, and only when a key pressed it.
    if (how.includes(".own") && t !== node || how.includes(".key") && event.detail) return;
    if (event.type === "touchstart") node.$box = node.getBoundingClientRect();
    if (how.includes(".hold")) { node.$box = node.getBoundingClientRect(); node.setPointerCapture(event.pointerId); }
    if (how.includes(".prevent")) event.preventDefault();
    if (how.includes(".stop")) event.stopPropagation();
    if (how.includes(".select")) t.select();
    const said = how.includes(".file-") ? took(how, t) : event.type === "toggle" ? (t.open ? "1" : "") : event.type.startsWith("key") ? event.key : t.type === "checkbox" ? (t.checked ? "1" : "") : t.error?.code ?? t.value ?? "";
    const more = [...place(event, node), mods(event, node)], tell = () => { fresh(); give(`${how}\n${said}`, (p, n) => e.page_event(app, node.$id, Date.now(), ...more, p, n)); apply(); };
    if (!busy) tell(); else if (!event.type.startsWith("focus")) held.push(tell);
  }
  // Two events of our own. "near|ROOT|MARGIN": the element comes near or leaves what ROOT shows; x is 1 or 0 and
  // h its height. "size": its content's size and how much there is to
  // scroll; "size.now" also at once, which makes the browser lay out the page twice.
  const tell = (node, how, ...more) => { if (nodes[node.$id] === node) { fresh(); give(`${how}\n`, (p, n) => e.page_event(app, node.$id, Date.now(), ...more, p, n)); return true; } };
  // Many at once, drawn once: 256 says that more follow.
  const tell_all = l => { l = l.filter(([node]) => nodes[node.$id] === node); l.forEach((x, i) => tell(...x, i < l.length - 1 ? 256 : 0)); if (l.length) apply(); };
  // What comes near waits until what is there has been shown.
  const eyes = new Map(), sized = new Set();
  const near = (node, how) => { const [, on, rootMargin] = how.split("|"), root = on ? node.closest(on) : null; let eye = eyes.get(how); if (eye?.at !== root) { eye?.see.disconnect(); eye = { at: root, see: new IntersectionObserver(all => { const l = [...new Map(all.map(x => [x.target, x])).values()].map(x => [x.target, how, x.isIntersecting ? 1 : 0, 0, x.boundingClientRect.width, x.boundingClientRect.height]); setTimeout(() => tell_all(l)); }, { root, rootMargin }) }; eyes.set(how, eye); } eye.see.observe(node); };
  const sizes = new ResizeObserver(all => requestAnimationFrame(() => tell_all(all.filter(x => x.target.isConnected).map(x => [x.target, x.target.$size, x.target.scrollWidth, x.target.scrollHeight, x.contentRect.width, x.contentRect.height]))));
  // A removal lists the root followed by every descendant, including nodes mounted elsewhere.
  function releaseNode(id, root) {
    const node = nodes[id];
    if (sized.delete(node)) sizes.unobserve(node);
    if (node.$mark) node.$mark.remove();
    if (root || node.$mark) node.remove();
    nodes[id] = undefined;
  }
  // Letters that arrive late change how much fits without changing the size of what they are in.
  document.fonts?.addEventListener("loadingdone", () => { for (const x of sized) if (x.isConnected) { sizes.unobserve(x); sizes.observe(x); } else { sizes.unobserve(x); sized.delete(x); } });
  // Files somebody chose stay here under the name in "change.file-NAME"; the app learns their names, sizes and types, and
  // only this script ever reads them. With .clear the same file can be chosen again.
  const files = {}, took = (how, t) => { const l = files[/file-(\w+)/.exec(how)[1]] = [...t.files]; if (how.includes(".clear")) t.value = ""; return JSON.stringify(l.map(({ name, size, type }) => ({ name, size, type }))); };
  // What only the browser can word, such as a date as people here write it, stands in a text as JSON between two marks.
  const word = ({ kind, x, unit, or, ...how }) => kind === "date" ? new Date(x).toLocaleString(undefined, how) : kind === "number" ? x.toLocaleString() : kind === "ago" ? new Intl.RelativeTimeFormat(undefined, { numeric: "auto" }).format(x, unit) : new Intl.DisplayNames(undefined, { type: "language" }).of(x) ?? or;
  const worded = s => s.includes("\x01") ? s.replace(/\x01(.*?)\x02/gs, (_, j) => { let d = {}; try { d = JSON.parse(j); return word(d); } catch { return d.or ?? ""; } }) : s;
  const firsts = {
    focus: x => x.focus(),
    // Dragging is only for fingers, and has a script of its own.
    drag: x => { if (navigator.maxTouchPoints) import("./drag.js").then(m => m.default(x), () => 0); },
    // A picture shows itself on the element around it once it is there: at once when that took no longer than `v` ms.
    // Until then the smaller one at `soon` stands behind it, if there is one.
    cover: (x, how) => {
      const [v, soon] = how.split(" "), from = performance.now(), f = x.parentElement; let there = false;
      const show = i => { if (!f) return; f.style.setProperty("--cover-art-ratio", i.naturalWidth / i.naturalHeight || 1); f.classList.add("is-loaded"); if (performance.now() - from < +v) f.classList.add("is-instant"); };
      const came = () => { if (there) return; there = true; show(x); setTimeout(() => f?.style.removeProperty("background"), 200); };
      if (x.complete && x.naturalWidth > 0) return came();
      x.addEventListener("load", came);
      if (soon) { const s = new Image(); s.onload = () => { if (there || !x.isConnected) return; f.style.background = `center / 100% 100% no-repeat url(${JSON.stringify(soon)})`; show(s); }; s.src = soon; }
    }
  };
  // Things that can be stopped, by the number of what asked for them.
  const running = new Map(), one = s => document.querySelector(s), held_bytes = {}, traps = [], homes = {}, parts = {}, hand = {}; let stage, reader, mixer, popped;
  // 1 while the page can be seen, and 2 while there is a network.
  const seen = () => (document.hidden ? 0 : 1) | (navigator.onLine === false ? 0 : 2);
  let base; const db = async (how, act) => {
    base ??= new Promise((good, bad) => { const r = indexedDB.open("operalibre-offline", 1); r.onupgradeneeded = () => { r.result.createObjectStore("media", { keyPath: "key" }); r.result.createObjectStore("data"); }; r.onsuccess = () => { r.result.onversionchange = () => { r.result.close(); base = undefined; }; good(r.result); }; r.onerror = () => { base = undefined; bad(r.error); }; });
    const t = (await base).transaction("data", how), r = act(t.objectStore("data")); return new Promise((good, bad) => { t.oncomplete = () => good(r.result); t.onerror = t.onabort = () => bad(t.error); });
  };
  const until = (id, end) => { running.set(id, end); return () => running.delete(id); };
  // Answers that outlive the page, as `{ etag, value }` like the React app has them. `marks` is the ETag of each record as far
  // as this page knows, null for none. A slow store holds a request up for a second at most.
  let cleared = 0; const marks = {}, KEPT = 4 << 20, recall = async key => {
    const r = await Promise.race([db("readonly", s => s.get(key)).then(x => x ?? null, () => undefined), new Promise(go => setTimeout(go, 1000))]), etag = typeof r?.etag === "string" && r.value !== undefined ? r.etag.trim() : "";
    if (r !== undefined) marks[key] = etag || null; return etag ? { etag, value: r.value } : undefined;
  }, retain = async (key, etag, bytes) => {
    if (etag && etag === marks[key]) return; const text = etag ? new TextDecoder().decode(bytes) : "";
    try { if (etag && text.length <= KEPT) { const value = JSON.parse(text); await db("readwrite", s => s.put({ etag, value }, key)); marks[key] = etag; } else if (marks[key] !== null) { await db("readwrite", s => s.delete(key)); marks[key] = null; } } catch { delete marks[key]; }
  };
  const asks = {
    // `hold` keeps the answer's bytes at hand under that name, for `put`. `parts` makes a form of texts and chosen files and
    // `file` sends one as it is; the browser reads them while sending. A good answer to `keep` stays here as a file, one to
    // `stream` is not read yet: `tag` then says what it is. With `idle` the time counts from the last piece that came.
    // `keepalive` lets it outlive the page, and with `range` only the status is of interest. A `strict` one
    // goes nowhere else: its answer comes from where it was sent. `kept` names the record that has the last good answer for
    // the next start: without an `etag` that one's is sent, and when nothing changed since, it is the answer.
    async fetch({ method, url, token, body, parts, file, timeout, credentials, etag, kept, hold, keep, stream, idle, keepalive, range, strict, cached, auth }, answer, id) {
      let ended = false, late; const stop = new AbortController(), over = until(id, () => { ended = true; stop.abort(); }), wait_on = () => { clearTimeout(late); late = setTimeout(() => stop.abort(new DOMException("signal timed out", "TimeoutError")), timeout); };
      const say = (...x) => { if (!ended) { over(); answer(...x); } }; wait_on();
      try {
        let send = body ?? undefined; if (file) send = files[file][0];
        if (parts) { send = new FormData(); for (const x of parts) { const f = x.file && files[x.file][x.at]; f ? send.append(x.name, f, f.name) : send.append(x.name, x.text); } }
        const before = cleared, had = kept && !etag ? await recall(kept) : undefined; etag ||= had?.etag;
        const r = await fetch(url, { method, body: send, cache: cached ? "default" : "no-store", credentials, signal: stop.signal, keepalive, redirect: strict ? "error" : "follow", headers: { ...(range && { Range: range }), ...((auth || token) && { Authorization: auth ?? `Bearer ${token}` }), ...((body != null || file) && { "Content-Type": "application/json" }), ...(etag && { "If-None-Match": etag }) } });
        if (range) { r.body?.cancel().catch(() => 0); return say(r.status, ""); }
        const h = x => r.headers.get(x), wait = h("Retry-After");
        if (stream && r.ok && r.body) { files[stream] = r; return say(r.status, "", JSON.stringify({ type: h("Content-Type") ?? "", size: h("Content-Encoding") ? 0 : Number(h("Content-Length")) })); }
        const read = idle && r.body ? new Response(r.body.pipeThrough(new TransformStream({ transform(x, to) { wait_on(); to.enqueue(x); } })), { headers: r.headers }) : r;
        if (keep && r.ok) { files[keep] = [await read.blob()]; return say(r.status, "", h("Content-Disposition") ?? ""); }
        if (had && r.status === 304) return say(200, JSON.stringify(had.value), had.etag);
        const b = new Uint8Array(await read.arrayBuffer()); if (hold && r.ok) held_bytes[hold] = b; const stays = kept && r.status === 200 && !ended && before === cleared;
        say(r.status, b, h("ETag") ?? "", wait === null ? -1 : Number(wait.trim())); if (stays) retain(kept, (h("ETag") ?? "").trim(), b);
      } catch (x) { say(0, x.message); } finally { clearTimeout(late); }
    },
    // Files by the name they are held under: a picture's address, saving one where downloads go, and letting go.
    url({ file }, answer) { const f = files[file]; URL.revokeObjectURL(f.url); answer(1, f.url = URL.createObjectURL(f[0])); },
    save({ file, name }) { const a = document.createElement("a"), u = URL.createObjectURL(files[file][0]); a.href = u; a.download = name; document.body.append(a); a.click(); a.remove(); delete files[file]; setTimeout(() => URL.revokeObjectURL(u), 60000); },
    drop({ file }) { if (files[file]?.url) URL.revokeObjectURL(files[file].url); delete files[file]; },
    // Asks where to save, and then lets an answer that was kept as a stream run there. Nothing is replaced unless all of it
    // came: `size` bytes, or any when that is 0. Meanwhile it says how many hundredths there are, or -1.
    async pick({ to, ...how }, answer) { try { files[to] = await showSaveFilePicker(how); answer(1, ""); } catch (x) { answer(0, `${x.name}\n${x.message}`); } },
    async pour({ from, to, size }, answer, id) {
      const stop = new AbortController(); let n = 0, told, ended = false; until(id, () => { ended = true; stop.abort(); }); const r = files[from], f = files[to]; delete files[from]; delete files[to];
      try {
        await r.body.pipeThrough(new TransformStream({ transform(x, on) { n += x.byteLength; const k = size ? Math.min(99, Math.floor(100 * n / size)) : -1; if (k !== told) { told = k; if (!ended) answer(2, `${k}`); } on.enqueue(x); }, flush() { if (!n || (size && n !== size)) throw Error("short"); } })).pipeTo(await f.createWritable(), { signal: stop.signal });
        if (!ended) answer(1, "");
      } catch (x) { if (!ended) answer(0, x.message); } running.delete(id);
    },
    confirm({ text }, answer) { answer(globalThis.confirm(text) ? 1 : 0, ""); },
    prompt({ text }, answer) { const x = globalThis.prompt(text); answer(x === null ? 0 : 1, x ?? ""); },
    alert({ text }, answer) { globalThis.alert(text); answer(1, ""); },
    reload() { location.reload(); },
    // Another part of the program, as split/ made it. With `idle` it waits until the browser has nothing better to do, unless
    // it is wanted before. Answers 1 once it is there, 2 when it belongs to another build and 0 when it did not come.
    // `after` are the parts it calls, which have to be there too.
    async part({ name, after, idle }, answer) {
      const load = name => parts[name] ??= WebAssembly.instantiateStreaming(fetch(new URL(`app-${name}.wasm`, import.meta.url), { priority: idle ? "low" : "high" }).then(r => { if (r.status === 404) throw new WebAssembly.LinkError("The server has another build"); return r; }), { m: e }).then(() => 1, x => { parts[name] = undefined; return x instanceof WebAssembly.LinkError ? 2 : 0; });
      if (idle && !parts[name]) await new Promise(done => globalThis.requestIdleCallback ? requestIdleCallback(done, { timeout: 5000 }) : setTimeout(done, 2000));
      const all = [...after, name].map(load); let good = 1; for (const x of all) { const n = await x; if (n !== 1 && good === 1) good = n; } answer(good, "");
    },
    click({ on }) { one(on)?.click(); },
    // Moves what `on` scrolls so far that the field with the keyboard in it can be seen, with some room around it.
    reveal({ on, room }) { const n = one(on), x = document.activeElement; if (!n?.contains(x) || !x.matches("input, textarea")) return; const a = n.getBoundingClientRect(), b = x.getBoundingClientRect(); if (b.bottom > a.bottom - room) n.scrollTop += b.bottom - a.bottom + room; else if (b.top < a.top + room) n.scrollTop -= a.top + room - b.top; },
    // Whether a form is filled in well; if not, the browser says what is wrong.
    valid({ on }, answer) { answer(one(on)?.reportValidity() ? 1 : 0, ""); },
    // The moment a clock here shows this date and time, in milliseconds.
    moment({ text }, answer) { answer(1, `${new Date(text).getTime()}`); },
    // Puts what `to` finds in the middle of a strip that is wider than its room.
    centre({ on, to }) { const n = one(on), x = n?.querySelector(to); if (x && n.scrollWidth > n.clientWidth) n.scrollLeft += x.getBoundingClientRect().left - n.getBoundingClientRect().left - (n.clientWidth - x.offsetWidth) / 2; },
    // `painted` waits until the page has been shown as it is now, or `ms` when it is hidden.
    after({ ms, painted }, answer, id) { const end = () => { over(); cancelAnimationFrame(f); clearTimeout(t); answer(seen(), ""); }, t = setTimeout(end, ms), over = until(id, () => { clearTimeout(t); cancelAnimationFrame(f); }); const f = painted ? requestAnimationFrame(() => setTimeout(() => running.has(id) && end())) : 0; },
    // Something that happens to the page as a whole, or only outside the elements `outside` finds.
    window({ event, on, outside }, answer, id) {
      const to = on === "document" ? document : on === "popout" ? popped?.document : window, [kind] = event.split(/[.=]/), tell = x => { if (meant(event, x) && !(outside && x.target?.closest?.(outside))) { if (event.includes(".prevent")) x.preventDefault(); answer(seen(), x.key ?? x.data ?? ""); } }; if (!to) return;
      const early = event.includes(".capture"); to.addEventListener(kind, tell, early); until(id, () => to.removeEventListener(kind, tell, early));
    },
    // Store the same catalogue as React. Earlier builds kept the server's answer as bytes.
    async get({ key }, answer) {
      try { const r = await db("readonly", s => s.get(key)), books = r?.books ?? (Array.isArray(r) ? r : null); answer(r ? 1 : 0, r?.bytes ? new Uint8Array(r.bytes) : books ? JSON.stringify(books) : "", r?.etag ?? ""); } catch { answer(0, ""); }
    },
    // Look up and move a legacy checkpoint in one transaction. Another tab's scoped write must win.
    async record({ key, or, book }, answer) {
      let value;
      try {
        await db("readwrite", s => {
          const scoped = s.get(key);
          scoped.onsuccess = () => {
            value = scoped.result;
            if (value !== undefined) return;
            const legacy = s.get(or);
            legacy.onsuccess = () => {
              if (!legacy.result || legacy.result.bookId !== book) return;
              value = legacy.result;
              s.put(value, key);
              s.delete(or);
            };
          };
          return scoped;
        });
      } catch (x) {
        // Even if the move rolled back, the legacy copy is still usable.
        if (value) console.warn("Could not migrate cached progress", x);
      }
      if (value) answer(1, JSON.stringify(value)); else answer(0, "");
    },
    async records({ from }, answer) { try { const all = []; for (const k of from) all.push(...await db("readonly", s => s.getAll(IDBKeyRange.bound(k, k.slice(0, -1) + ";", false, true)))); answer(1, JSON.stringify(all)); } catch { answer(0, "[]"); } },
    async note({ key, value }, answer) {
      try { await db("readwrite", s => s.put(value, key)); }
      catch (x) { console.warn("Could not cache listening progress", x); return answer(0, ""); }
      answer(1, "");
    },
    async put({ key, hold, etag, at }, answer) {
      const bytes = held_bytes[hold]; delete held_bytes[hold];
      try { const books = JSON.parse(read.decode(bytes)); if (!Array.isArray(books)) return answer(0, ""); await db("readwrite", s => s.put({ cachedAt: at, etag, books }, key)); answer(1, ""); }
      catch { answer(0, ""); }
    },
    async clear({ from }) { cleared++; for (const k in marks) if (k.startsWith(from)) delete marks[k]; try { await db("readwrite", s => s.delete(IDBKeyRange.bound(from, from.slice(0, -1) + ";", false, true))); } catch { /* they stay */ } },
    // The place of each text in the order people of this language expect; equal ones share theirs.
    rank({ texts, ...how }, answer) {
      const c = new Intl.Collator(undefined, how), all = texts.map((_, i) => i).sort((a, b) => c.compare(texts[a], texts[b])), out = new Array(all.length); let n = 0;
      all.forEach((k, i) => { if (i && c.compare(texts[all[i - 1]], texts[k])) n++; out[k] = n; }); answer(1, out.join(" "));
    },
    date({ ms, ...how }, answer) { answer(1, [ms].flat().map(x => new Date(x).toLocaleDateString(undefined, how)).join("\n")); },
    // Whether a media query holds, now and whenever that changes.
    media({ query }, answer, id) { const m = matchMedia(query), tell = () => answer(m.matches ? 1 : 0, ""); m.addEventListener("change", tell); until(id, () => m.removeEventListener("change", tell)); tell(); },
    stop(id) { running.get(id)?.(); running.delete(id); },
    keep({ key, value }, answer) { try { localStorage.setItem(key, value); if (minded.has(key)) minded.set(key, value); answer(1, ""); } catch { answer(0, ""); /* a private window */ } },
    forget({ key }) { try { localStorage.removeItem(key); if (minded.has(key)) minded.set(key, null); } catch { /* a private window */ } },
    // These keys are looked at before every message.
    mind({ keys }) { minded.clear(); for (const k of keys) { let v = null; try { v = localStorage.getItem(k); } catch { /* a private window */ } minded.set(k, v); kept(k, v); } },
    // Gives back what it was given, as if it had come from a server.
    say({ status, text }, answer) { queueMicrotask(() => answer(status, text)); },
    // Answers at once, when the page is as the app last drew it.
    // Nothing to do here: the app answers this one itself.
    wait() {},
    now(_, answer) { answer(seen(), ""); },
    // With `lost` only when the keyboard is nowhere, or on something that is not shown any more.
    focus({ on, select, move, lost }) { const x = one(on), now = document.activeElement; if (lost && now && now !== document.body && now.offsetParent) return; x?.focus({ preventScroll: !move }); if (select) x?.select?.(); },
    // Keeps the keyboard inside an element until stopped, then gives it back to where it was. Answers when Escape is pressed.
    hold({ on }, answer, id) {
      const box = one(on), from = document.activeElement; if (!box) return; traps.push(box);
      const top = () => traps[traps.length - 1] === box, all = () => [...box.querySelectorAll('button, [href], input, select, textarea, [tabindex], [contenteditable="true"]')].filter(x => x.tabIndex >= 0 && !x.matches(":disabled, [hidden]") && !x.closest("[inert]") && x.getClientRects().length && getComputedStyle(x).visibility !== "hidden");
      const first = () => { const l = all(); (l.find(x => x.hasAttribute("data-modal-initial-focus")) ?? l[0] ?? box).focus({ preventScroll: box.hasAttribute("data-modal-keep-scroll") }); };
      const focus = x => { if (top() && !box.contains(x.target)) first(); }, key = x => {
        if (!top()) return;
        if (x.key === "Escape") { if (box.contains(x.target) && x.target.matches?.('[role="combobox"][aria-expanded="true"]')) return; x.preventDefault(); x.stopImmediatePropagation(); answer(1, ""); }
        else if (x.key === "Tab") { const l = all(), i = l.indexOf(document.activeElement); if (!l.length) { x.preventDefault(); box.focus(); } else if (i < 0 || (x.shiftKey ? i === 0 : i === l.length - 1)) { x.preventDefault(); l[x.shiftKey ? l.length - 1 : 0].focus(); } }
      };
      document.addEventListener("keydown", key, true); document.addEventListener("focusin", focus); if (!box.contains(from)) first();
      until(id, () => { const was = top(); traps.splice(traps.indexOf(box), 1); document.removeEventListener("keydown", key, true); document.removeEventListener("focusin", focus); if (was && from?.isConnected) from.focus(); });
    },
    // Stays at the end of what `on` shows while `inside` grows, for as long as that is where it stands.
    follow({ on, inside }, answer, id) {
      const box = one(on), x = one(inside); if (!box || !x) return; let end = 0;
      const see = new ResizeObserver(() => { const next = box.scrollHeight - box.clientHeight; if (next > end && end > 0 && box.scrollTop >= end - 1) box.scrollTop = next; end = next; }); see.observe(x); see.observe(box); until(id, () => see.disconnect());
    },
    // Turns the page from what it is to what the answer makes of it, as one motion. With `mark` the root says so while it
    // lasts, `wide` measures an element before and after, and the pictures `named` finds travel to their new places.
    turn({ mark, wide, named, name, wait }, answer) {
      const root = document.documentElement, width = () => `${one(wide)?.getBoundingClientRect().width ?? 0}px`, high = innerHeight; let moving = [];
      const shown = () => [...document.querySelectorAll(named)].filter(x => { const b = x.getBoundingClientRect(); return b.bottom > 0 && b.top < high && b.width; }), clear = () => { for (const x of moving) x.style.viewTransitionName = ""; };
      const label = among => { clear(); moving = shown().filter(x => !among || among.has(x.parentElement.getAttribute(name))); for (const x of moving) x.style.viewTransitionName = `shelf-cover-${x.parentElement.getAttribute(name)}`; return new Set(moving.map(x => x.parentElement.getAttribute(name))); };
      const before = mark && label(); if (mark) { root.dataset.webShelfResize = mark; root.style.setProperty("--web-shelf-from", width()); }
      const t = document.startViewTransition(async () => {
        answer(1, ""); if (mark) { label(before); root.style.setProperty("--web-shelf-to", width()); }
        const l = [...document.querySelectorAll(wait)]; if (l.length) await Promise.race([Promise.all(l.map(x => x.decode().catch(() => 0))), new Promise(d => setTimeout(d, 200))]);
      });
      // One that another cuts short is no fault.
      t.ready.catch(() => 0);
      if (mark) { const end = () => { delete root.dataset.webShelfResize; root.style.removeProperty("--web-shelf-from"); root.style.removeProperty("--web-shelf-to"); clear(); }; t.finished.then(end, end); }
    },
    scroll({ on, to, painted, middle, ...how }) { const go = () => { const x = one(on), y = middle && x?.querySelector(to); if (y) x.scrollTop += y.getBoundingClientRect().top - x.getBoundingClientRect().top - (x.clientHeight - y.offsetHeight) / 2; else if (to) x?.querySelector(to)?.scrollIntoView(how); else x?.scrollTo(how); }; if (painted) requestAnimationFrame(go); else go(); },
    // With the whole height of what `full` finds, also what it does not show, and the window's.
    measure({ on, full }, answer) { const b = one(on)?.getBoundingClientRect(); answer(b ? 1 : 0, b ? `${b.left} ${b.top} ${b.width} ${b.height} ${(full && one(full)?.scrollHeight) || 0} ${innerHeight} ${(full && one(full)?.offsetWidth) || 0} ${(full && one(full)?.offsetHeight) || 0} ${innerWidth}` : ""); },
    // The same for several elements, a line each, and then what some of its own properties say for the element `of`.
    boxes({ on, of, names }, answer) { const s = one(of) && getComputedStyle(one(of)); answer(1, [...on.map(q => { const b = one(q)?.getBoundingClientRect(); return b ? `${b.left} ${b.top} ${b.width} ${b.height}` : ""; }), ...names.map(n => s?.getPropertyValue(n).trim() ?? "")].join("\n")); },
    // Attributes of the page itself, such as its theme, and with a dot before the name one of its classes.
    root({ name, value }) { if (name[0] === ".") document.documentElement.classList.toggle(name.slice(1), value != null); else value == null ? document.documentElement.removeAttribute(name) : document.documentElement.setAttribute(name, value); },
    // Something the phone's own shell does.
    async plugin({ name, method, with: how }, answer) { try { answer(1, JSON.stringify(await cap.nativePromise(name, method, how ?? {}) ?? null)); } catch (x) { answer(0, x?.message ?? "", x?.code ?? ""); } },
    // What only the phone apps need has a script of its own too.
    phone(d, answer, id) { const go = () => hand.now(d, answer, id, { until, one, cap, db, base: () => base, bytes: held_bytes }); if (hand.now) return go(); hand.phone ??= import("./phone.js").then(m => { hand.now = m.default; hand.give = m.give; }); hand.phone.then(go); },
    // Drawing and sound have a script of their own, which most never need.
    stage(d, answer, id) { let over = false; const go = () => stage(d, answer, id, { until, give: () => hand.give }); if (stage) return go(); until(id, () => { over = true; }); import("./stage.js").then(m => { stage = m.default; if (!over) { running.delete(id); go(); } }, () => answer(0, "")); },
    // So have a book's pages. What it hears before the script is here waits in order.
    book(d, answer, id) { const go = () => reader(d, answer, id, { until, files, held_bytes }); if (typeof reader === "function") return go(); reader ??= import("./reader.js").then(m => { reader = m.default; }); reader.then(go, () => { reader = undefined; answer(0, ""); }); },
    gift(d, answer, id) { const go = () => hand.gift(d, answer, id, { until, cap }); if (hand.gift) return go(); import("./gift.js").then(m => { hand.gift = m.default; go(); }, () => answer(0, "")); },
    // A stylesheet that only some pages need. Answers once it holds.
    sheet({ href }, answer) { let x = one(`link[href="${href}"]`); if (x?.sheet) return answer(1, ""); if (!x) { x = document.createElement("link"); x.rel = "stylesheet"; x.href = href; document.head.append(x); } x.addEventListener("load", () => answer(1, ""), { once: true }); x.addEventListener("error", () => { x.remove(); answer(0, ""); }, { once: true }); },
    uuid(_, answer) { answer(1, crypto.randomUUID()); },
    title({ to, popout }) { (popout ? popped?.document ?? {} : document).title = to; },
    front() { focus(); },
    // A window of the app's own with the page's stylesheets, for elements whose home is "popout". Answers 1 once it can be
    // shown and 2 when it is closed there.
    async popout({ floats, width, height }, answer, id) {
      let w; try { w = floats ? await documentPictureInPicture.requestWindow({ width, height }) : globalThis.open("", "operalibre-player", `popup,width=${width},height=${height},left=${Math.max(0, screenX + outerWidth - width - 48)},top=${Math.max(0, screenY + 96)}`); } catch { /* refused */ } if (!w) return answer(0, "");
      const d = w.document, root = document.documentElement, gone = () => w.close(); popped = w; d.documentElement.className = `${root.className} popout-document`.trim(); for (const x of root.attributes) if (/^(data-|lang$)/.test(x.name)) d.documentElement.setAttribute(x.name, x.value);
      const all = [...document.head.querySelectorAll("link[rel=stylesheet], style")].map(x => { const y = d.importNode(x, true); if (x.href) y.href = x.href; return y; }), own = d.createElement("link"); own.rel = "stylesheet"; own.href = new URL("popout.css", import.meta.url); d.head.replaceChildren(...all, own);
      d.body.style.background = getComputedStyle(root).getPropertyValue("--spine-deep") || "#0e0a07"; d.body.style.margin = "0"; const box = homes.popout = d.createElement("div"); box.className = "popout-mount"; d.body.replaceChildren(box);
      addEventListener("pagehide", gone); w.addEventListener("pagehide", () => { removeEventListener("pagehide", gone); if (popped === w) popped = undefined; if (running.has(id)) answer(2, ""); }, { once: true }); until(id, gone);
      await Promise.race([Promise.all([...all, own].filter(x => x.href).map(x => new Promise(done => { x.onload = x.onerror = done; }))), new Promise(done => setTimeout(done, 1500))]); if (running.has(id)) answer(1, "");
    },
    open({ url }) { globalThis.open(url, "_blank", "noopener"); },
    // Fetches a file and hands it to whatever the listener shares with, or saves it where there is no such thing.
    async share({ url, token, name, title, type }, answer) {
      try {
        const r = await fetch(url, { cache: "no-store", credentials: "include", signal: AbortSignal.timeout(120000), headers: token ? { Authorization: `Bearer ${token}` } : {} }); if (!r.ok) return answer(r.status, await r.text());
        const file = new File([await r.blob()], name, { type });
        if (hand.give) { await hand.give(file, name, title); return answer(200, ""); }
        if (navigator.canShare?.({ files: [file] })) try { await navigator.share({ title, files: [file] }); return answer(200, ""); } catch (x) { if (x.name === "AbortError" || /cancel/i.test(x.message)) return answer(200, ""); }
        const a = document.createElement("a"); a.href = URL.createObjectURL(file); a.download = name; document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(a.href), 60000); answer(200, "");
      } catch (x) { answer(0, x.message); }
    },
    async copy({ text }, answer) { try { await navigator.clipboard.writeText(text); answer(1, ""); } catch (x) { answer(0, x.message); } },
    // The lock screen and the keys of a keyboard: what they show, where it stands, and what is pressed there.
    session({ meta, at, on }, answer, id) {
      const s = navigator.mediaSession; if (!s) return;
      if (meta) s.metadata = new MediaMetadata(meta);
      if (at) try { s.setPositionState(at); } catch { /* some know only the title */ }
      const set = (a, f) => { try { s.setActionHandler(a, f); } catch { /* unknown here */ } };
      if (on) { for (const a of on) set(a, x => answer(1, `${a} ${x.seekTime ?? ""}`)); until(id, () => on.forEach(a => set(a, null))); }
    },
    // Sends an element's sound through the browser's mixer, for good, and makes it louder there. A limiter keeps the loudest
    // passages whole while it is. The mixer rests with the element: some browsers repeat the last word otherwise.
    lift({ on, gain }, answer) {
      const m = one(on), C = globalThis.AudioContext ?? globalThis.webkitAudioContext; if (!m || !C) return answer(0, "");
      const wake = () => { if (mixer.state !== "running" && mixer.state !== "closed") mixer.resume().catch(() => 0); };
      try {
        mixer ??= new C();
        if (!m.$gain) {
          const g = m.$gain = mixer.createGain(), l = m.$limit = mixer.createDynamicsCompressor(); l.threshold.value = -2; l.knee.value = 0; l.ratio.value = 20; l.attack.value = 0.003; l.release.value = 0.25; l.connect(mixer.destination);
          mixer.createMediaElementSource(m).connect(g); g.connect(mixer.destination); g.gain.value = gain;
          const rest = () => { if (m.isConnected && m.paused && mixer.state === "running") mixer.suspend().then(() => { const now = one(on); if (now?.$gain && !now.paused) wake(); }).catch(() => 0); };
          m.addEventListener("pause", rest); m.addEventListener("ended", rest); m.addEventListener("play", wake);
        }
        m.$gain.gain.setTargetAtTime(gain, mixer.currentTime, 0.05); if (gain > 1 !== !!m.$limits) { m.$limits = gain > 1; m.$gain.disconnect(); m.$gain.connect(m.$limits ? m.$limit : mixer.destination); }
        wake(); answer(1, "");
      } catch { answer(0, ""); }
    },
    // Sound is an element of the page; its events come like any other's.
    async sound({ on, act, at, rate, volume }, answer) {
      const m = one(on); if (!m) return answer(0, "");
      if (at != null) m.currentTime = at; if (rate != null) { m.defaultPlaybackRate = m.playbackRate = rate; m.preservesPitch = true; } if (volume != null) m.volume = volume;
      try { if (act === "play") await m.play(); else if (act === "pause") m.pause(); else if (act === "load") m.load(); answer(1, ""); } catch (x) { answer(0, x.name); }
    }
  };
  // `tag` is an answer's ETag and `wait` the seconds it says to wait, or -1. With -2 the answer is bytes and no text.
  function answer(id, status, said, tag = "", wait = -1) {
    const tell = () => { fresh(); const t = write.encode(tag), b = typeof said === "string" ? write.encode(said) : said; let all = b; if (t.length) { all = new Uint8Array(t.length + b.length); all.set(t); all.set(b, t.length); } give(all, (p, n) => e.page_answer(app, id, Date.now(), status, t.length, wait, p, n)); apply(); };
    if (busy) held.push(tell); else tell();
  }

  function apply() {
    let n = e.page_take(app, at, room) >>> 0;
    if (n > room) { if (at) e.blood_free(at, room); room = Math.max(n, 65536, room * 2); at = e.blood_alloc(room, 16) >>> 0; n = e.page_take(app, at, room) >>> 0; }
    const b = new Uint8Array(e.memory.buffer, at, n);
    let i = 0;
    const num = () => { let c = b[i++]; if (c < 128) return c; let x = c & 127, s = 128; do { c = b[i++]; x += (c & 127) * s; s *= 128; } while (c > 127); return x; };
    const text = () => { const l = num(); i += l; return l ? read.decode(b.subarray(i - l, i)) : ""; };
    // Names, and short values, come again and again. Knowing one again is much quicker than having it decoded.
    const name_ = () => {
      const l = b[i]; if (l > 32) return text(); const from = ++i; let h = l; i += l;
      for (let k = from; k < i; k++) h = h * 31 + b[k] | 0;
      const at = h & 1023, old = names[at];
      if (old?.length === l) { let k = 0; while (k < l && old[k] === b[from + k]) k++; if (k === l) return said[at]; }
      names[at] = b.slice(from, i); return said[at] = read.decode(names[at]);
    };
    const later = [];
    busy = true;
    while (i < n) switch (b[i++]) {
      case 1: { const id = num(), tag = name_(); (nodes[id] = SVG_TAGS.has(tag) ? document.createElementNS(SVG, tag) : document.createElement(tag)).$id = id; break; }
      case 2: { const id = num(); nodes[id] = document.createTextNode(worded(text())); break; }
      case 3: nodes[num()].data = worded(text()); break;
      case 4: { const x = nodes[num()], name = name_(), v = worded(name_()); if (name === "style") x.style.cssText = v; else x.setAttribute(name, v); break; }
      case 5: nodes[num()].removeAttribute(name_()); break;
      case 6: { const x = nodes[num()], name = name_(), v = name_(); if (name === "checked") x.checked = v !== ""; else if (name === "beside") x.$mark = document.createComment(""); else if (name === "home") x.$home = homes[v]; else if (name in firsts) later.push(() => firsts[name](x, v)); else if (x.tagName === "SELECT") later.push(() => { if (x.value !== v) x.value = v; }); else if (x[name] !== v) x[name] = v; break; }
      case 7: { const x = nodes[num()], name = name_(); if (name.startsWith("near|")) { later.push(() => near(x, name)); break; } if (name.startsWith("size")) { x.$size = name; sized.add(x); later.push(() => { if (!sized.has(x)) return; if (name === "size.now") { const b = x.getBoundingClientRect(); if (tell(x, name, x.scrollWidth, x.scrollHeight, b.width, b.height, 0)) apply(); } if (sized.has(x)) sizes.observe(x); }); break; } const [kind] = name.split(/[.=]/); x.$on ??= new Map(); if (!x.$on.has(kind)) x.addEventListener(kind, heard); x.$on.set(kind, name); break; }
      // Something that belongs over everything stands at the end of the page, and a mark keeps its place among the others.
      case 8: { const p = nodes[num()], x = nodes[num()], k = num(), n = k ? nodes[k] : undefined, next = n?.$mark ?? n, to = x.$home ?? p; if (x.$mark && !x.parentNode) document.body.append(x); // An element that moves takes the keyboard along, which browsers let go.
        const held = x.isConnected && x.contains(document.activeElement) ? document.activeElement : null; to.insertBefore(x.$mark ?? x, next?.parentNode === to ? next : null); held?.focus({ preventScroll: true }); break; }
      case 9: { const gone = num(), all = num(); releaseNode(gone, true); for (let k = 1; k < all; k++) releaseNode(num(), false); break; }
      case 10: { const id = num(), what = text(), d = JSON.parse(text()); later.push(() => asks[what](d, (...x) => id && answer(id, ...x), id)); break; }
      // Bytes for something asked for after them.
      case 11: { const name = text(), l = num(); held_bytes[name] = b.slice(i, i + l); i += l; break; }
      default: throw Error("Unknown change");
    }
    busy = false;
    for (const f of later) f();
    while (held.length) held.shift()();
  }
  const store = {}, cap = globalThis.Capacitor;
  try { for (let k = 0; k < localStorage.length; k++) { const key = localStorage.key(k); if (key.includes("operalibre")) store[key] = localStorage.getItem(key); } } catch { /* a private window */ }
  const app = give(JSON.stringify({
    platform: cap?.getPlatform?.() ?? "web", macShell: globalThis.__OPERALIBRE_NATIVE_SHELL__ === true,
    origin: location.origin, files: new URL(".", import.meta.url).href, hostname: location.hostname, protocol: location.protocol, port: location.port,
    tzOffsetMinutes: -new Date().getTimezoneOffset(), zone: Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC", picker: !!globalThis.showSaveFilePicker, version: "dev", online: navigator.onLine, turns: !!document.startViewTransition,
    seed: [...crypto.getRandomValues(new Uint32Array(8))].join(" "), saves: !!navigator.connection?.saveData, floats: !!globalThis.documentPictureInPicture, finePointer: matchMedia("(pointer: fine)").matches, tunes: !!(globalThis.AudioContext ?? globalThis.webkitAudioContext),
    webkit: /AppleWebKit/i.test(navigator.userAgent) && !/(?:Chrome|Chromium)\//i.test(navigator.userAgent), store,
    ipad: /\biPad\b/i.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1), plugins: (cap?.PluginHeaders ?? []).map(x => x.name)
  }), (p, n) => e.page_open(Date.now(), p, n));
  apply();
  return { app, exports: e };
}
