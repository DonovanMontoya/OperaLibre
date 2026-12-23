// Runs the Blood app in a page. It passes events in and carries out what the app asks for; it decides nothing itself.
// The numbers of the changes match dom/page.blood.
const read = new TextDecoder(), write = new TextEncoder(), SVG = "http://www.w3.org/2000/svg";
const SVG_TAGS = new Set(["svg", "path", "circle", "rect", "line", "polyline", "polygon", "ellipse", "g", "defs", "linearGradient", "stop", "use", "clipPath", "mask"]);

export async function open(bytes, root) {
  const e = (await WebAssembly.instantiateStreaming(bytes, {})).instance.exports;
  e.__wasm_call_ctors?.();
  const nodes = [root];
  let room = 0, at = 0, waiting = false;
  // Changing the page can itself cause events, such as losing the keyboard's place. They wait until the change is done.
  let busy = false; const held = [];
  // A fault inside the app ends it for good, so the page is loaded again; twice within a minute, it is left standing.
  function broken(x) {
    console.error(x); let last = 0; try { last = +sessionStorage.getItem("operalibre.crashed"); sessionStorage.setItem("operalibre.crashed", Date.now()); } catch { return; }
    if (Date.now() - last > 60000) location.reload();
  }
  // Hands bytes to one of the app's functions.
  const give = (text, call) => { const b = write.encode(text), p = e.blood_alloc(b.length || 1, 16) >>> 0; new Uint8Array(e.memory.buffer).set(b, p); try { return call(p, b.length); } catch (x) { broken(x); throw x; } finally { e.blood_free(p, b.length || 1); } };

  // What an element's event comes with: where the pointer was, or for sound where it is, how long, how ready and how fast.
  const place = (event, node) => {
    const m = event.target;
    if (m instanceof HTMLMediaElement) return [m.currentTime, m.duration || 0, m.readyState, m.playbackRate];
    if (event.type === "scroll") return [node.scrollLeft, node.scrollTop, node.clientWidth, node.clientHeight];
    const box = node.getBoundingClientRect(); return [(event.clientX ?? 0) - box.left, (event.clientY ?? 0) - box.top, box.width, box.height];
  };
  const mods = (event, node) => event.shiftKey | event.ctrlKey << 1 | event.altKey << 2 | event.metaKey << 3 | (event.target === node) << 4;
  function heard(event) {
    const node = event.currentTarget, t = event.target, how = node.$on.get(event.type);
    if (how.includes(".prevent")) event.preventDefault();
    if (how.includes(".stop")) event.stopPropagation();
    const said = event.type.startsWith("key") ? event.key : t.type === "checkbox" ? (t.checked ? "1" : "") : t.error?.code ?? t.value ?? "";
    const more = [...place(event, node), mods(event, node)], tell = () => { give(`${how}\n${said}`, (p, n) => e.page_event(app, node.$id, Date.now(), ...more, p, n)); apply(); };
    if (busy) held.push(tell); else tell();
  }
  // Things that can be stopped, by the number of what asked for them.
  const running = new Map(), one = s => document.querySelector(s);
  const until = (id, end) => { running.set(id, end); return () => running.delete(id); };
  const asks = {
    async fetch({ method, url, token, body, timeout, credentials }, answer, id) {
      const stop = new AbortController(), over = until(id, () => stop.abort()), late = setTimeout(() => stop.abort(new DOMException("signal timed out", "TimeoutError")), timeout);
      try {
        const r = await fetch(url, { method, body: body ?? undefined, cache: "no-store", credentials, signal: stop.signal, headers: { ...(token && { Authorization: `Bearer ${token}` }), ...(body != null && { "Content-Type": "application/json" }) } });
        answer(r.status, await r.text());
      } catch (x) { answer(0, x.message); } finally { clearTimeout(late); over(); }
    },
    after({ ms }, answer, id) { const t = setTimeout(() => { over(); answer(0, ""); }, ms), over = until(id, () => clearTimeout(t)); },
    // Something that happens to the page as a whole. The answer's status is 1 while it can be seen.
    window({ event, on }, answer, id) {
      const to = on === "document" ? document : window, tell = x => answer(document.hidden ? 0 : 1, x.key ?? x.data ?? "");
      to.addEventListener(event, tell); until(id, () => to.removeEventListener(event, tell));
    },
    // Whether a media query holds, now and whenever that changes.
    media({ query }, answer, id) { const m = matchMedia(query), tell = () => answer(m.matches ? 1 : 0, ""); m.addEventListener("change", tell); until(id, () => m.removeEventListener("change", tell)); tell(); },
    stop(id) { running.get(id)?.(); running.delete(id); },
    keep({ key, value }) { try { localStorage.setItem(key, value); } catch { /* a private window */ } },
    forget({ key }) { try { localStorage.removeItem(key); } catch { /* a private window */ } },
    focus({ on, select }) { const x = one(on); x?.focus({ preventScroll: true }); if (select) x?.select?.(); },
    scroll({ on, to, ...how }) { const x = one(on); if (to) x?.querySelector(to)?.scrollIntoView(how); else x?.scrollTo(how); },
    measure({ on }, answer) { const b = one(on)?.getBoundingClientRect(); answer(b ? 1 : 0, b ? `${b.left} ${b.top} ${b.width} ${b.height}` : ""); },
    // Attributes of the page itself, such as its theme.
    root({ name, value }) { value == null ? document.documentElement.removeAttribute(name) : document.documentElement.setAttribute(name, value); },
    title({ to }) { document.title = to; },
    open({ url }) { globalThis.open(url, "_blank", "noopener"); },
    async copy({ text }, answer) { try { await navigator.clipboard.writeText(text); answer(1, ""); } catch (x) { answer(0, x.message); } },
    // Sound is an element of the page; its events come like any other's.
    async sound({ on, act, at, rate, volume }, answer) {
      const m = one(on); if (!m) return answer(0, "");
      if (at != null) m.currentTime = at; if (rate != null) { m.defaultPlaybackRate = m.playbackRate = rate; m.preservesPitch = true; } if (volume != null) m.volume = volume;
      try { if (act === "play") await m.play(); else if (act === "pause") m.pause(); else if (act === "load") m.load(); answer(1, ""); } catch (x) { answer(0, x.name); }
    }
  };
  function answer(id, status, text) { const tell = () => { give(text, (p, n) => e.page_answer(app, id, Date.now(), status, p, n)); apply(); }; if (busy) held.push(tell); else tell(); }

  function apply() {
    let n = e.page_take(app, at, room) >>> 0;
    if (n > room) { if (at) e.blood_free(at, room); room = Math.max(n, 65536, room * 2); at = e.blood_alloc(room, 16) >>> 0; n = e.page_take(app, at, room) >>> 0; }
    const b = new Uint8Array(e.memory.buffer, at, n);
    let i = 0;
    const num = () => { let x = 0, s = 0, c; do { c = b[i++]; x += (c & 127) * 2 ** s; s += 7; } while (c > 127); return x; };
    const text = () => { const l = num(); i += l; return read.decode(b.subarray(i - l, i)); };
    const later = [];
    busy = true;
    while (i < n) switch (b[i++]) {
      case 1: { const id = num(), tag = text(); (nodes[id] = SVG_TAGS.has(tag) ? document.createElementNS(SVG, tag) : document.createElement(tag)).$id = id; break; }
      case 2: { const id = num(); nodes[id] = document.createTextNode(text()); break; }
      case 3: nodes[num()].data = text(); break;
      case 4: { const x = nodes[num()], name = text(); x.setAttribute(name, text()); break; }
      case 5: nodes[num()].removeAttribute(text()); break;
      case 6: { const x = nodes[num()], name = text(), v = text(); if (name === "focus") later.push(() => x.focus()); else if (name === "checked") x.checked = v !== ""; else if (x[name] !== v) x[name] = v; break; }
      case 7: { const x = nodes[num()], name = text(); const [kind] = name.split("."); x.$on ??= new Map(); if (!x.$on.has(kind)) x.addEventListener(kind, heard); x.$on.set(kind, name); break; }
      case 8: { const p = nodes[num()], x = nodes[num()], next = num(); p.insertBefore(x, next ? nodes[next] : null); break; }
      case 9: { const id = num(), all = num(); nodes[id].remove(); nodes[id] = undefined; for (let k = 1; k < all; k++) nodes[num()] = undefined; break; }
      case 10: { const id = num(), what = text(), d = JSON.parse(text()); later.push(() => asks[what](d, (s, t) => id && answer(id, s, t), id)); break; }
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
    origin: location.origin, hostname: location.hostname, protocol: location.protocol, port: location.port,
    tzOffsetMinutes: -new Date().getTimezoneOffset(), online: navigator.onLine, store
  }), (p, n) => e.page_open(Date.now(), p, n));
  apply();
  return { app, exports: e };
}
