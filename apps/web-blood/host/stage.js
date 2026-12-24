// Pictures and sound for the year in review, loaded when it opens. Like host.js it only carries out what the app works
// out: which shader with which numbers, which strokes on a canvas, which tones when. Names that begin with * are canvases
// of our own that nobody sees; others are looked up in the page.
const own = {}, images = {}, contexts = new Map(), files = {}, parts = {};
const canvas = on => on[0] === "*" ? own[on] ??= document.createElement("canvas") : document.querySelector(on);
const loaded = src => new Promise((good, bad) => { const x = new Image(); x.onload = () => good(x); x.onerror = () => bad(Error("Cover did not load")); x.src = src; });
const size = (c, w, h) => { if (c.width !== w) c.width = w; if (c.height !== h) c.height = h; };
let sound, noises, ending;

// A shader program per pair of texts, and one triangle that covers everything.
function build(gl, texts) {
  const program = (...pair) => {
    const p = gl.createProgram(); pair.forEach((text, i) => { const s = gl.createShader(i ? gl.FRAGMENT_SHADER : gl.VERTEX_SHADER); gl.shaderSource(s, text); gl.compileShader(s); gl.attachShader(p, s); gl.deleteShader(s); });
    gl.bindAttribLocation(p, 0, "aPos"); gl.linkProgram(p); if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) throw Error(gl.getProgramInfoLog(p) || "no program"); return { p, at: {} };
  };
  const programs = []; for (let i = 0; i < texts.length; i += 2) programs.push(program(texts[i], texts[i + 1]));
  const full = gl.createVertexArray(); gl.bindVertexArray(full); gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer()); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW); gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
  const blank = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, blank); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0, 0, 0, 255]));
  return { programs, full, none: gl.createVertexArray(), textures: { "": blank } };
}
function texture(gl, s, name) {
  if (s.textures[name] || !images[name]) return s.textures[name] ?? s.textures[""];
  const t = s.textures[name] = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, t); gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, images[name]); gl.generateMipmap(gl.TEXTURE_2D);
  for (const [k, v] of [["MIN_FILTER", "LINEAR_MIPMAP_LINEAR"], ["MAG_FILTER", "LINEAR"], ["WRAP_S", "MIRRORED_REPEAT"], ["WRAP_T", "MIRRORED_REPEAT"]]) gl.texParameteri(gl.TEXTURE_2D, gl[`TEXTURE_${k}`], gl[v]); return t;
}
// A colour, or one that runs along a line or between two circles.
const value = (c, v) => { if (!v?.g) return v?.i ? images[v.i] ?? own[v.i] : v; const g = v.g.length > 4 ? c.createRadialGradient(...v.g) : c.createLinearGradient(...v.g); for (const s of v.s) g.addColorStop(...s); return g; };
const param = (p, v) => { if (Array.isArray(v)) for (const [how, x, t] of v) p[how === "e" ? "exponentialRampToValueAtTime" : "setValueAtTime"](x, t); else p.value = v.about ? (Math.random() * 2 - 1) * v.about : v; };
// White noise, and noise that dies away for the hall.
const noise = (c, channels, seconds, fall) => { const n = Math.floor(c.sampleRate * seconds), b = c.createBuffer(channels, n, c.sampleRate); for (let k = 0; k < channels; k++) { const d = b.getChannelData(k); for (let i = 0; i < n; i++) d[i] = (Math.random() * 2 - 1) * (1 - i / n) ** fall; } return b; };
const fade = (level, seconds) => { const g = parts.master.gain, t = sound.currentTime; g.cancelScheduledValues(t); g.setValueAtTime(g.value, t); g.linearRampToValueAtTime(level, t + seconds); };
const context = () => { if (!sound || sound.state === "closed") { const C = globalThis.AudioContext ?? globalThis.webkitAudioContext; try { sound = C ? new C({ latencyHint: "interactive" }) : undefined; } catch { sound = undefined; } } return sound; };
function score(ops, nodes = {}) {
  const at = k => typeof k === "number" ? nodes[k] : parts[k];
  for (const [what, id, ...x] of ops) {
    if (what === "n") { const [kind, shape, how] = x, n = nodes[id] = sound[`create${kind}`](); if (kind === "BufferSource") { n.buffer = noises.noise; n.$hit = shape === "noise"; } else if (shape) n.type = shape; for (const k in how) param(n[k], how[k]); }
    else if (what === "c") { let a = at(id); for (const k of x) if (k !== "") a = a.connect(at(k)); }
    else if (what === "p") { const n = nodes[id]; if (n.$hit) n.start(x[0], Math.random() * 1.5); else n.start(x[0]); n.stop(x[1]); }
    else if (what === "echo") parts.echoes.delayTime.value = id;
  }
}

const acts = {
  // A square copy of a book's cover, as an image of this page's own that shaders and canvases may read. Answers its address.
  async picture({ name, url, most, quality, timeout }, answer) {
    try {
      const r = await fetch(url, { signal: AbortSignal.timeout(timeout) }); if (!r.ok) throw Error(r.status); const from = URL.createObjectURL(await r.blob()); let x; try { x = await loaded(from); } finally { URL.revokeObjectURL(from); }
      const { naturalWidth: w, naturalHeight: h } = x, side = Math.min(w, h), n = Math.min(side, most), c = document.createElement("canvas"); size(c, n, n);
      const d = c.getContext("2d"); d.imageSmoothingQuality = "high"; d.drawImage(x, (w - side) / 2, (h - side) / 2, side, side, 0, 0, n, n);
      const b = await new Promise(done => c.toBlob(done, "image/jpeg", quality)), to = URL.createObjectURL(b); images[name] = await loaded(to); answer(1, to);
    } catch { answer(0, ""); }
  },
  // The same as an address that holds the picture itself. With `sample` also its dots, made that small.
  async square({ url, most, sample, quality, timeout }, answer) {
    try {
      const r = await fetch(url, { signal: AbortSignal.timeout(timeout) }); if (!r.ok) throw Error(r.status); const from = URL.createObjectURL(await r.blob()); let x; try { x = await loaded(from); } finally { URL.revokeObjectURL(from); }
      const draw = (from, x, y, side, n) => { const c = document.createElement("canvas"); size(c, n, n); const d = c.getContext("2d"); if (!sample || from.src) d.imageSmoothingQuality = "high"; d.drawImage(from, x, y, side, side, 0, 0, n, n); return c; };
      const { naturalWidth: w, naturalHeight: h } = x, side = Math.min(w, h), c = draw(x, (w - side) / 2, (h - side) / 2, side, Math.min(side, most));
      answer(1, sample ? draw(c, 0, 0, c.width, sample).getContext("2d").getImageData(0, 0, sample, sample).data.join(" ") : "", c.toDataURL("image/jpeg", quality));
    } catch { answer(0, ""); }
  },
  data({ on, quality }, answer) { answer(1, canvas(on).toDataURL("image/jpeg", quality)); },
  // Every time the browser is about to show the page: the moment and the size of a canvas.
  frames({ on }, answer, id, { until }) { let f = 0, stopped = false; const next = () => { f = requestAnimationFrame(t => { const c = on && canvas(on); answer(1, `${t} ${c?.clientWidth ?? 0} ${c?.clientHeight ?? 0} ${devicePixelRatio || 1}`); if (!stopped) next(); }); }; until(id, () => { stopped = true; cancelAnimationFrame(f); }); next(); },
  scene({ on, texts }, answer) {
    const c = canvas(on), gl = c?.getContext("webgl2", { antialias: false, alpha: false, depth: false, stencil: false, powerPreference: "high-performance", preserveDrawingBuffer: false }); if (!gl) return answer(0, "");
    try { const s = { gl, ...build(gl, texts) }; contexts.set(c, s); answer(1, "");
      c.addEventListener("webglcontextlost", x => { x.preventDefault(); s.lost = true; }); c.addEventListener("webglcontextrestored", () => { try { Object.assign(s, build(gl, texts), { lost: false }); } catch { /* it stays still */ } });
    } catch (x) { console.warn("Wrapped backdrop unavailable", x); answer(0, ""); }
  },
  passes({ on, w, h, passes }) {
    const c = canvas(on), s = contexts.get(c); if (!s || s.lost || s.gl.isContextLost()) return; const { gl } = s; size(c, w, h); gl.viewport(0, 0, w, h);
    for (const { n, count, points, add, set, pictures = [] } of passes) {
      const { p, at } = s.programs[n]; gl.useProgram(p); gl.bindVertexArray(points ? s.none : s.full); if (add) { gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE); } else gl.disable(gl.BLEND);
      for (const k in set) { const [how, ...x] = set[k], l = at[k] ??= gl.getUniformLocation(p, k); if (how.endsWith("v")) gl[`uniform${how}`](l, x); else gl[`uniform${how}`](l, ...x); }
      pictures.map(x => texture(gl, s, x)).forEach((t, i) => { gl.activeTexture(gl.TEXTURE0 + i); gl.bindTexture(gl.TEXTURE_2D, t); });
      gl.drawArrays(points ? gl.POINTS : gl.TRIANGLES, 0, count);
    }
    gl.bindVertexArray(null);
  },
  paint({ on, w, h, ops }) { const c = canvas(on); if (!c) return; size(c, w, h); const d = c.getContext("2d"); for (const [k, ...x] of ops) if (typeof d[k] === "function") d[k](...x.map(v => value(d, v))); else d[k] = value(d, x[0]); },
  widths({ texts }, answer) { const d = canvas("*measure").getContext("2d"); answer(1, texts.map(([font, text]) => { d.font = font; return d.measureText(text).width; }).join(" ")); },
  async fonts({ all }, answer) { try { await Promise.all(all.map(f => document.fonts.load(f).catch(() => 0))); } catch { /* the usual ones will do */ } answer(1, ""); },
// Drops a canvas of our own, and gives back what those that left the page were drawn with.
  gone({ on }) { delete own[on]; for (const [c, s] of contexts) if (!c.isConnected && !Object.values(own).includes(c)) { contexts.delete(c); s.gl.getExtension("WEBGL_lose_context")?.loseContext(); } },
  forget({ pictures }) { for (const k in images) { URL.revokeObjectURL(images[k].src); delete images[k]; } for (const k in files) delete files[k]; for (const p of pictures ?? []) URL.revokeObjectURL(p); },

  // Browsers let sound begin only within a tap. A silent moment there counts.
  unlock() { const c = context(); if (!c) return; try { const b = c.createBufferSource(); b.buffer = c.createBuffer(1, 1, c.sampleRate); b.connect(c.destination); b.start(); c.resume(); } catch { /* the next tap may do */ } },
  // Puts together what all tones go through: loudness, two limiters, a hall and an echo. Answers the clock, or 0 without sound.
  start({ echo, level, muted }, answer) {
    const c = context(); if (!c) return answer(0, ""); if (parts.master) acts.quiet(); clearTimeout(ending);
    noises ??= { noise: noise(c, 1, 2, 0), hall: noise(c, 2, 2.6, 3) };
    const make = (kind, set) => { const n = c[`create${kind}`](...(kind === "Delay" ? [2] : [])); for (const k in set) if (n[k] instanceof AudioParam) n[k].value = set[k]; else n[k] = set[k]; return n; };
    const s = navigator.audioSession; if (s) { parts.session = s.type; try { s.type = "playback"; } catch { /* the ringer switch wins */ } }
    parts.master = make("Gain", { gain: 0 }); parts.output = make("DynamicsCompressor", { threshold: -4, knee: 0, ratio: 20, attack: 0.001, release: 0.08 }); parts.master.connect(make("DynamicsCompressor", { threshold: -14, ratio: 4 })).connect(parts.output).connect(c.destination);
    parts.hall = make("Gain", { gain: 0.32 }); parts.hall.connect(make("Convolver", { buffer: noises.hall })).connect(parts.master);
    parts.echoes = make("Delay", { delayTime: echo }); parts.echo = make("Gain", { gain: 0.22 }); parts.echo.connect(parts.echoes); const dark = make("BiquadFilter", { type: "lowpass", frequency: 2600 }); parts.echoes.connect(dark).connect(make("Gain", { gain: 0.34 })).connect(parts.echoes); dark.connect(parts.master);
    if (muted) c.suspend(); else fade(level, 1.2); answer(1, `${c.currentTime}`);
  },
  // The clock of the sound every `ms`, 1 while it runs.
  ticks({ ms }, answer, id, { until }) { const t = setInterval(() => sound && answer(sound.state === "running" ? 1 : 0, `${sound.currentTime} ${performance.now()}`), ms); until(id, () => clearInterval(t)); },
  score({ ops }) { if (sound && parts.master) score(ops); },
  fade({ level, seconds, resume, rest }) { if (!sound || !parts.master) return; if (resume) sound.resume().then(() => parts.master && fade(level, seconds)); else { fade(level, seconds); if (rest) { clearTimeout(ending); ending = setTimeout(() => sound.suspend(), rest); } } },
  suspend({ on }) { if (on) sound?.suspend(); else sound?.resume(); },
  // Lets go of all that `start` made. The next showing begins clean.
  quiet() { const { master, output, session } = parts; if (master) { fade(0, 0.5); setTimeout(() => { master.disconnect(); output.disconnect(); }, 600); if (session !== undefined && navigator.audioSession) try { navigator.audioSession.type = session; } catch { /* nothing to put back */ } } for (const k in parts) delete parts[k]; clearTimeout(ending); ending = setTimeout(() => sound?.suspend().catch(() => 0), 650); },

  // The first kind of film in each list that this browser can record.
  records({ lists }, answer) { const can = typeof MediaRecorder !== "undefined" && typeof HTMLCanvasElement.prototype.captureStream === "function"; answer(1, lists.map(l => can && l.find(t => MediaRecorder.isTypeSupported(t)) || "").join("\n")); },
  // Films a canvas, with the sound or without, until stopped. Answers how large it became, or 0.
  record({ on, name, type, bits, heard }, answer, id, { until }) {
    try {
      const film = canvas(on).captureStream(30); if (heard && sound && parts.output) { parts.film ??= sound.createMediaStreamDestination(); parts.output.connect(parts.film); for (const t of parts.film.stream.getAudioTracks()) film.addTrack(t); }
      const r = new MediaRecorder(film, { mimeType: type, videoBitsPerSecond: bits }), all = [], end = () => { for (const t of film.getVideoTracks()) t.stop(); }; let told = false; const say = (...x) => { if (!told) { told = true; end(); answer(...x); } };
      r.ondataavailable = x => { if (x.data.size) all.push(x.data); }; r.onerror = () => say(0, "The recording stopped early."); r.onstop = () => { files[name] = new Blob(all, { type: type.split(";")[0] }); say(1, `${files[name].size}`); }; acts.film = r; r.start(250);
      until(id, () => { told = true; end(); if (r.state === "recording") r.stop(); });
    } catch (x) { answer(0, x.message); }
  },
  cut() { if (acts.film?.state === "recording") acts.film.stop(); },
  // Hands a drawn canvas or a film to whatever the listener shares with, or saves it where there is no such thing.
  async send({ from, name, file, title, type }, answer, id, tools) {
    try {
      const b = files[from] ?? await new Promise((good, bad) => canvas(from).toBlob(x => x ? good(x) : bad(Error("Could not draw the card.")), type)); delete files[from]; const f = new File([b], file, { type });
      if (tools.give()) { await tools.give()(f, file, title); return answer(1, ""); }
      if (typeof navigator.share === "function" && navigator.canShare?.({ files: [f] })) try { await navigator.share({ title, files: [f] }); return answer(1, ""); } catch (x) { if (x.name === "AbortError" || /cancel/i.test(x.message)) return answer(1, ""); }
      const a = document.createElement("a"), u = URL.createObjectURL(f); a.href = u; a.download = file; document.body.append(a); a.click(); a.remove(); setTimeout(() => URL.revokeObjectURL(u), 60000); answer(1, "");
    } catch (x) { answer(0, x.message); }
  }
};
export default ({ act, ...d }, answer, id, tools) => acts[act](d, (...x) => queueMicrotask(() => answer(...x)), id, tools);
