// A made-up giver for the scripts that compare how a gift is received: it seals and signs a preview, keeps the broker's
// room, hands the file over through a connection of its own, and stands in for the phone's code that writes it.
import crypto from "node:crypto"; import { zip } from "./reader_books.mjs";
export const BROKER = "https://gifts.example", url64 = b => Buffer.from(b).toString("base64url"), sha = b => crypto.createHash("sha256").update(b).digest("hex");
const mac = (k, t) => crypto.createHmac("sha256", k).update(t).digest(), EMPTY = sha(""), claim = c => { const payload = JSON.stringify(c); return { payload, signature: mac("broker", payload).toString("hex") }; };
// A gift of these files, [name, kind, bytes]. `words` are what is said of it, `file` what stands in its own list, and
// `preview` changes what is signed. Everything is made from `seed`, so that both apps are given the same.
export function gift({ files, words = {}, file, preview = x => x, seed = "gift", lasts = 3600, archive = 150000, ice, link: more = x => x, sealed = x => x, wrong } = {}) {
  const lot = n => crypto.createHash("sha256").update(`${seed} ${n}`).digest(), id = url64(lot("id")).slice(0, 24), room = url64(lot("room")).slice(0, 24), expiresAt = Math.floor(Date.now() / 1000) + lasts;
  const pkcs = Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), lot("signing")]), key = crypto.createPrivateKey({ key: pkcs, format: "der", type: "pkcs8" }), open = crypto.createPublicKey(key).export({ type: "spki", format: "der" }).subarray(-32), secret = lot("preview");
  const list = file ? [...files, ["metadata.json", "metadata", Buffer.from(typeof file === "string" ? file : JSON.stringify(file))]] : files, assets = list.map(([name, kind, b]) => ({ name, kind, size: b.length, sha256: sha(b) })), bytes = crypto.createHash("shake256", { outputLength: archive }).update(seed).digest();
  const signs = (x, context = "") => { const p = Buffer.from(typeof x === "string" ? x : JSON.stringify(x)); return { payload: url64(p), signature: url64(crypto.sign(null, Buffer.concat([Buffer.from(context), p]), wrong === "key" ? crypto.generateKeyPairSync("ed25519").privateKey : key)) }; };
  const body = preview({ version: 1, giftId: id, room, expiresAt, archiveSize: bytes.length, archiveSha256: sha(bytes), sender: "Robin", title: words.title ?? "A Room by the Sea", author: words.author ?? "Ida Marsh", summary: words.description ?? "Two rooms and a tide.", message: "For the long evenings.", assets, metadata: { title: "A Room by the Sea", author: "Ida Marsh", description: "Two rooms and a tide.", ...words }, ...(ice && { connectivity: ice(id, expiresAt) }) });
  const nonce = lot("nonce").subarray(0, 12), c = crypto.createCipheriv("aes-256-gcm", secret, nonce); c.setAAD(Buffer.from("operalibre-gift-preview-v1")); const signed = JSON.stringify(sealed(signs(body))), envelope = { nonce: url64(nonce), ciphertext: url64(Buffer.concat([c.update(signed), c.final(), c.getAuthTag()])) };
  const first = claim({ room, role: "recipient", nonce: url64(lot("first")).slice(0, 22), expiresAt }), token = url64(JSON.stringify(first)), fields = more({ gift: token, broker: BROKER, key: url64(secret), signing: url64(open), id });
  return { id, room, expiresAt, bytes, assets, list, first, secret, envelope, signs, url: `operalibre://gift#${new URLSearchParams(fields)}` };
}
// The broker's room and the giver behind it, for one app. `asked` lists what was asked and `when(route, n)` may answer
// something else: [status, body], "lost" for an answer that never comes back although it was heard, or "drop".
export class Giver {
  constructor(g, o = {}) { Object.assign(this, { g, turn: 0, holds: g.first, heirs: 0, asked: [], count: {}, sent: 0, chunk: 65536 }, o); }
  async route(p) { this.page = p; await p.context().route(`${BROKER}/**`, r => this.answer(r).catch(() => r.abort().catch(() => 0))); }
  async answer(r) {
    const q = r.request(), name = new URL(q.url()).pathname.split("/")[1], body = JSON.parse(q.postData() ?? "null"), n = this.count[name] = (this.count[name] ?? 0) + 1, head = { "access-control-allow-origin": "*", "access-control-allow-headers": "content-type" };
    if (q.method() === "OPTIONS") return r.fulfill({ status: 204, headers: head }); if (process.env.STEPS) console.log(name, n, JSON.stringify(body)?.slice(-160)); this.asked.push([name, body, q.headers().cookie, q.headers().referer, new URL(q.url()).search]);
    const own = this.when?.(name, n, body, this); if (own === "drop") return r.abort(); const [status, x] = own && own !== "lost" ? own : this.does(name, body); if (own === "lost") return r.abort(); r.fulfill({ status, headers: { ...head, "content-type": "application/json" }, body: x === undefined ? "" : typeof x === "string" ? x : JSON.stringify(x) });
  }
  does(name, b) {
    const holds = b.payload === this.holds.payload && b.signature === this.holds.signature, known = !this.secret || b.recoverySecret === this.secret; if (this.taken) return [403, {}];
    switch (name) {
      case "preview-read": return holds && known || (b.payload === this.g.first.payload && !this.secret) ? [200, this.g.envelope] : [403, {}];
      case "recovery-claim": if (b.payload !== this.g.first.payload || (this.secret && this.secret !== b.recoverySecret)) return [403, {}]; this.secret = b.recoverySecret; return [204];
      case "session": return holds && known ? [200, { generation: this.turn }] : [403, {}];
      case "recovery-successor": { if (!holds || !known) return [403, {}]; const { nonce } = JSON.parse(this.holds.payload); return [200, claim({ room: this.g.room, role: "recipient", nonce: url64(crypto.createHash("sha256").update(`${nonce} heir`).digest()).slice(0, 22), previousNonce: nonce, expiresAt: this.g.expiresAt })]; }
      case "resume": if (!holds || !known || b.generation !== this.turn) return [409, {}]; this.holds = { payload: b.nextPayload, signature: b.nextSignature }; this.turn++; this.offer = this.ready = null; return [204];
      case "send": if (!holds || b.generation !== this.turn) return [409, {}]; if (b.kind === "ready") { this.ready = JSON.parse(b.message); this.calls().catch(e => { this.odd = `the giver: ${e.message}`; if (process.env.STEPS) console.log(e); }); } else this.heard(JSON.parse(b.message)); return [204];
      case "poll": return holds ? [200, this.offer ? [{ sequence: 1, kind: "offer", message: JSON.stringify(this.offer) }] : []] : [403, {}];
    } return [404, {}];
  }
  // The giver's machine, a page of its own: it calls, and hands over piece by piece what was not there yet.
  async calls() {
    const { ready, turn, g } = this, { offset, prefixSha256 } = ready.resume; if (prefixSha256 !== sha(g.bytes.subarray(0, offset))) this.odd = "another beginning"; await this.far?.close().catch(() => 0); const far = this.far = await this.page.context().newPage(), at = `${new URL(this.page.url()).origin}/the-giver`; await far.route(at, r => r.fulfill({ body: "<title>x</title>", contentType: "text/html" })); await far.goto(at); /* On a machine without a way out, a browser names its own address only to pages that may use the microphone. */
    await far.exposeFunction("__piece", (from, n) => (this.bends?.(from) ?? g.bytes.subarray(from, from + n)).toString("base64")).catch(() => 0); await far.exposeFunction("__told", (what, n) => { (this.log ??= []).push(what); this.sent = n ?? this.sent; });
    const sdp = await far.evaluate(async ({ offset, size, sha, chunk, odd }) => {
      const c = globalThis.c = new RTCPeerConnection(), x = c.createDataChannel(odd.label ?? "operalibre-share", odd.channel ?? {}), u8 = s => Uint8Array.from(atob(s), y => y.charCodeAt(0)); x.binaryType = "arraybuffer"; let at = offset, wake; const acks = [];
      const crate = (id, from, marker, data, long = data.length) => { const n = new TextEncoder().encode(id), b = new Uint8Array(n.length + 14 + data.length), v = new DataView(b.buffer); b[0] = n.length; b.set(n, 1); v.setBigUint64(n.length + 1, BigInt(from)); b[n.length + 9] = marker; v.setUint32(n.length + 10, long); b.set(data, n.length + 14); return b; };
      x.onmessage = e => { const m = JSON.parse(e.data); __told(e.data, m.offset); if (m.type === "persisted") acks.push(m.offset); else if (m.type === "verified") x.send(JSON.stringify({ type: "receipt-confirmed", size: odd.receipt ?? m.size, sha256: m.sha256 })); wake?.(); };
      x.onopen = async () => { if (odd.first) x.send(odd.first === "text" ? "hello" : new Uint8Array(odd.first)); while (at < size) { if (odd.stop !== undefined && at >= odd.stop) return odd.hangs ? 0 : c.close(); const n = Math.min(chunk, size - at), b = u8(await __piece(at, n)); x.send(crate(odd.id ?? "archive", at + (odd.skip ?? 0), 0, b, odd.long)); if (odd.twice) x.send(crate("archive", at, 0, b)); at += n; while (acks.at(-1) !== at) await new Promise(done => { wake = done; }); } x.send(crate("archive", size, 1, new Uint8Array(0))); if (odd.after) x.send(crate("archive", size, 0, new Uint8Array(8))); };
      await c.setLocalDescription(await c.createOffer()); while (c.iceGatheringState !== "complete") await new Promise(done => setTimeout(done, 20)); return JSON.stringify(c.localDescription);
    }, { offset, size: g.bytes.length, sha: sha(g.bytes), chunk: this.chunk, odd: this.does_odd ?? {} });
    if (turn !== this.turn) return; const b = { version: 1, giftId: g.id, room: g.room, expiresAt: g.expiresAt, archiveSize: g.bytes.length, archiveSha256: sha(g.bytes), generation: turn, offset, prefixSha256, challenge: ready.challenge, offer: sdp }; this.said = { b, sdp }; this.offer = this.calls_as?.(b, g) ?? g.signs(b, "operalibre-gift-peer-offer-v1\0");
  }
  async heard({ descriptionJson, proof }) {
    const { b, sdp } = this.said, text = ["operalibre-peer-proof-v1", b.room, b.giftId, b.expiresAt, b.generation, b.archiveSize, b.archiveSha256, b.offset, b.prefixSha256, b.challenge, sha(sdp), sha(descriptionJson)].join("\n"); if (url64(mac(mac(this.g.secret, "operalibre-peer-proof-key-v1"), text)) !== proof) { this.odd = "a wrong proof"; return; } if (this.silent) return;
    await this.far.evaluate(s => c.setRemoteDescription(JSON.parse(s)), descriptionJson).catch(() => 0);
  }
}
// The phone's own code for gifts, after GiftStagingStore.java and GiftArchiveExtractor.java: what it holds outlives the page.
export class GiftStore {
  constructor(phone, givers) { Object.assign(this, { phone, givers, notes: {}, files: {}, leases: {}, n: 0 }); }
  of(id) { return this.givers.find(x => x.g.id === id)?.g; }
  // The app was closed: what it held is free again.
  closed() { this.leases = {}; }
  async do(what, how) {
    const id = how.giftId, held = () => { if (this.leases[id] !== how.lease) throw Error("no lease"); };
    switch (what) {
      case "loadRecoveryState": return { state: this.notes[id] ?? null };
      case "compareAndSwapRecoveryState": if ((this.notes[id] ?? null) !== how.previous) return { swapped: false }; this.notes[id] = how.next; return { swapped: true };
      case "acquireArchive": { if (this.leases[id]) throw Error("held"); if (how.create && (this.notes[id] || this.files[id]?.length)) throw Error("not fresh"); if (how.create && this.phone.disk.full) throw Error("full"); if (!how.create && !this.files[id]) throw Error("nothing there"); const b = this.files[id] ??= Buffer.alloc(0); if (b.length > how.maximumSize) throw Error("too large"); const lease = this.leases[id] = `${"L".repeat(36)}${String(++this.n).padStart(6, "0")}A`; return { lease, offset: b.length, prefixSha256: sha(b) }; }
      case "appendArchive": { held(); const b = Buffer.from(how.data, "base64"); if (how.offset !== this.files[id].length || !b.length || b.length > 65536) throw Error("no place"); if (this.phone.disk.full) throw Error("full"); this.files[id] = Buffer.concat([this.files[id], b]); return { offset: this.files[id].length }; }
      case "verifyArchive": held(); if (this.files[id].length !== how.size || sha(this.files[id]) !== how.sha256) throw Error("damaged"); return;
      case "releaseArchive": held(); delete this.leases[id]; return;
      case "cleanupArchive": if (this.leases[id]) throw Error("held"); delete this.files[id]; delete this.notes[id]; return;
      case "extract": { const g = this.of(id), dir = `device-library/gift-${id}`; if (this.leases[id] || !g || !this.files[id]) throw Error("nothing to unpack"); if (this.phone.disk.full) throw Error("full"); if (JSON.stringify(how.assets.map(a => [a.name, a.size, a.sha256])) !== JSON.stringify(g.list.map(([n, , b]) => [n, b.length, sha(b)]))) throw Error("other files"); for (const [n, , b] of g.list) this.phone.disk.put({ path: `${dir}/${n}`, directory: "DATA", recursive: true }, Buffer.from(b)); const m = g.list.find(x => x[1] === "metadata"); return { directory: dir, ...(m && { metadataJson: m[2].toString() }) }; }
    }
  }
}
export const book = zip;
