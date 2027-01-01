// What the app needs of the browser to receive a gift: to open what is sealed, to verify who sent it, to ask the sender's
// broker, and to connect to the sender. host.js loads it when such a link opens the app. What may happen when, and whether
// what comes is what was agreed on, the app decides; nothing of a gift is kept or written down here.
const write = new TextEncoder(), strict = new TextDecoder("utf-8", { fatal: true }), bytes = s => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat((4 - s.length % 4) % 4)), c => c.charCodeAt(0)), plain = b => { let s = ""; for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000)); return btoa(s); }, letters = b => plain(b).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""), hex = b => Array.from(new Uint8Array(b), x => x.toString(16).padStart(2, "0")).join(""), sha = async b => hex(await crypto.subtle.digest("SHA-256", b));
let link, crates = [];
// No more than `most` bytes, whatever the answer says of its length.
async function within(r, most) { const from = r.body?.getReader(), parts = []; let n = 0; if (from) try { for (;;) { const { done, value } = await from.read(); if (done) break; if ((n += value.length) > most) throw Error("too much"); parts.push(value); } } finally { from.cancel().catch(() => 0); } const all = new Uint8Array(n); let at = 0; for (const x of parts) { all.set(x, at); at += x.length; } return all; }

const acts = {
  // A request that carries nothing of this phone but what the app put into it.
  async post({ url, body, most, ms }, answer) { const stop = new AbortController(), t = ms && setTimeout(() => stop.abort(), ms); try { const r = await fetch(url, { method: "POST", headers: { "content-type": "application/json" }, body, credentials: "omit", redirect: "error", cache: "no-store", referrerPolicy: "no-referrer", signal: stop.signal }); answer(r.status, strict.decode(await within(r, most))); } catch { answer(0, ""); } finally { clearTimeout(t); stop.abort(); } },
  async open({ key, nonce, data, most }, answer) { const k = await crypto.subtle.importKey("raw", bytes(key), "AES-GCM", false, ["decrypt"]), b = await crypto.subtle.decrypt({ name: "AES-GCM", iv: bytes(nonce), additionalData: write.encode("operalibre-gift-preview-v1") }, k, bytes(data)); if (b.byteLength > most) throw 0; answer(1, strict.decode(b)); },
  async signed({ key, payload, signature, context }, answer) { const k = await crypto.subtle.importKey("raw", bytes(key), "Ed25519", false, ["verify"]), c = write.encode(context), p = bytes(payload), all = new Uint8Array(c.length + p.length); all.set(c); all.set(p, c.length); if (!await crypto.subtle.verify("Ed25519", k, bytes(signature), all)) throw 0; answer(1, strict.decode(p)); },
  dice(_, answer) { answer(1, letters(crypto.getRandomValues(new Uint8Array(32)))); },
  async hash({ texts }, answer) { answer(1, (await Promise.all(texts.map(t => sha(write.encode(t))))).join("\n")); },
  // Proves that this side knows `key`, with a key made from it for this one purpose.
  async mac({ key, label, text }, answer) { const sign = async (k, t) => new Uint8Array(await crypto.subtle.sign("HMAC", await crypto.subtle.importKey("raw", k, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]), write.encode(t))); answer(1, letters(await sign(await sign(bytes(key), label), text))); },
  // A file of a gift that is on the phone: only when it is as long as it should be and holds what was signed for.
  async file({ path, size, sha: is }, answer, id, { cap }) { const ask = what => cap.nativePromise("Filesystem", what, { path, directory: "DATA" }), s = await ask("stat"); if (s.type !== "file" || s.size !== size) throw 0; const { uri } = await ask("getUri"); if (!uri.startsWith("file://")) throw 0; const u = new URL(cap.convertFileSrc(uri), location.href); if (u.origin !== location.origin || !u.pathname.startsWith("/_capacitor_file_/")) throw 0; const r = await fetch(u.href, { credentials: "omit", redirect: "error", cache: "no-store" }); if (!r.ok) throw 0; const b = await within(r, size); if (b.length !== size || await sha(b) !== is) throw 0; answer(1, strict.decode(b)); },
  // The connection. It says "open", "failed", "crate LENGTH HEAD" for each piece, "said" with a text, and "over" for all that should not be.
  peer({ with: how }, answer, id, { until }) {
    crates = []; const c = new RTCPeerConnection(how), me = link = { c }; let over = false; const say = (what, more = "") => { if (!over) answer(1, what, more); };
    c.addEventListener("connectionstatechange", () => { if (c.connectionState === "failed") say("failed"); else if (c.connectionState === "closed") say("over"); }); c.addEventListener("iceconnectionstatechange", () => { if (c.iceConnectionState === "failed") say("failed"); });
    c.addEventListener("datachannel", ({ channel: x }) => {
      if (me.x || x.label !== "operalibre-share" || !x.ordered || x.maxRetransmits !== null || x.maxPacketLifeTime !== null || x.negotiated || x.protocol) { x.close(); return say("over"); } me.x = x; x.binaryType = "arraybuffer";
      if (x.readyState === "open") say("open"); else x.addEventListener("open", () => say("open"), { once: true }); for (const e of ["error", "close"]) x.addEventListener(e, () => say("over"), { once: true });
      x.addEventListener("message", ({ data }) => { if (over) return; if (typeof data === "string") return say("said", data.length > 512 ? "" : data); if (!(data instanceof ArrayBuffer) || crates.length >= 32) return say("over"); const b = new Uint8Array(data); if (b.length <= 65557) crates.push(b); say(`crate ${b.length} ${hex(b.subarray(0, 21))}`); });
    });
    until(id, () => { over = true; crates = []; me.x?.close(); c.close(); if (link === me) link = undefined; });
  },
  async remote({ sdp }, answer) { const { c } = link; await c.setRemoteDescription(JSON.parse(sdp)); await c.setLocalDescription(await c.createAnswer()); acts.local({}, answer); },
  local(_, answer) { answer(1, JSON.stringify(link.c.localDescription), link.c.iceGatheringState); },
  say({ text }, answer) { link.x.send(text); answer(1, ""); },
  // Hands the piece that came first to the phone's code, which writes it and says where the next one belongs.
  async stow({ with: how }, answer, id, { cap }) { const b = crates.shift(); answer(1, JSON.stringify(await cap.nativePromise("GiftImport", "appendArchive", { ...how, data: plain(b.subarray(21)) }))); }
};
export default async ({ act, ...how }, answer, id, tools) => { try { await acts[act](how, answer, id, tools); } catch { answer(0, ""); } };
