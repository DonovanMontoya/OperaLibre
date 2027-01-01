// The receiving side in Chromium: `node chromium.mjs [ICE_SERVERS_JSON]`, with the same lines in and out as `rustpeer recv`.
// It accepts a channel only as apps/web/src/giftRecoveryPeer.ts does. Chromium runs as a person's would: it hides this
// machine's addresses behind .local names. PLAYWRIGHT names a playwright-core folder
// and CHROMIUM the browser itself.
import { createRequire } from "node:module";
import { createInterface } from "node:readline";
const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT);
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM, args: ["--disable-gpu"] });
const page = await browser.newPage();
const say = value => process.stdout.write(JSON.stringify(value) + "\n");
await page.goto("about:blank");
await page.evaluate(({ servers, relay, stop }) => {
  const K = new Uint32Array(64), H0 = new Uint32Array(8); let n = 0;
  for (let c = 2; n < 64; c++) { let p = true; for (let d = 2; d * d <= c; d++) if (c % d === 0) { p = false; break; } if (p) { if (n < 8) H0[n] = (Math.sqrt(c) % 1) * 2 ** 32; K[n++] = (Math.cbrt(c) % 1) * 2 ** 32; } }
  const h = H0.slice(), w = new Uint32Array(64), left = new Uint8Array(64); let used = 0, total = 0;
  function block(d, o) {
    for (let i = 0; i < 16; i++) w[i] = d[o + 4 * i] << 24 | d[o + 4 * i + 1] << 16 | d[o + 4 * i + 2] << 8 | d[o + 4 * i + 3];
    for (let i = 16; i < 64; i++) { const a = w[i - 15], b = w[i - 2]; w[i] = w[i - 16] + w[i - 7] + ((a >>> 7 | a << 25) ^ (a >>> 18 | a << 14) ^ a >>> 3) + ((b >>> 17 | b << 15) ^ (b >>> 19 | b << 13) ^ b >>> 10) | 0; }
    let [a, b, c, e, f, g, i, j] = h;
    for (let t = 0; t < 64; t++) { const x = j + ((f >>> 6 | f << 26) ^ (f >>> 11 | f << 21) ^ (f >>> 25 | f << 7)) + (f & g ^ ~f & i) + K[t] + w[t] | 0, y = ((a >>> 2 | a << 30) ^ (a >>> 13 | a << 19) ^ (a >>> 22 | a << 10)) + (a & b ^ a & c ^ b & c) | 0; j = i; i = g; g = f; f = e + x | 0; e = c; c = b; b = a; a = x + y | 0; }
    h[0] += a; h[1] += b; h[2] += c; h[3] += e; h[4] += f; h[5] += g; h[6] += i; h[7] += j;
  }
  function update(d) { total += d.length; let o = 0; if (used) { const k = Math.min(64 - used, d.length); left.set(d.subarray(0, k), used); used += k; o = k; if (used < 64) return; block(left, 0); used = 0; } for (; o + 64 <= d.length; o += 64) block(d, o); if (o < d.length) { left.set(d.subarray(o)); used = d.length - o; } }
  function digest() { const bits = total * 8, k = used < 56 ? 56 : 120, d = new Uint8Array(k + 8); d.set(left.subarray(0, used)); d[used] = 128; const v = new DataView(d.buffer); v.setUint32(k, Math.floor(bits / 2 ** 32)); v.setUint32(k + 4, bits >>> 0); for (let o = 0; o < d.length; o += 64) block(d, o); return [...h].map(x => x.toString(16).padStart(8, "0")).join(""); }
  const peer = window.peer = new RTCPeerConnection({ iceServers: servers, iceTransportPolicy: relay ? "relay" : "all" });
  window.done = new Promise((resolve, reject) => {
    peer.addEventListener("connectionstatechange", () => { if (peer.connectionState === "failed") reject(new Error("connection failed")); });
    peer.addEventListener("datachannel", ({ channel }) => {
      if (channel.label !== "operalibre-share" || !channel.ordered || channel.maxRetransmits !== null || channel.maxPacketLifeTime !== null || channel.negotiated || channel.protocol) { reject(new Error("not the channel that was expected")); return; }
      channel.binaryType = "arraybuffer";
      let at = 0, first = true, began = 0, sha, seconds, messages = 0;
      channel.addEventListener("close", () => reject(new Error("closed")));
      channel.addEventListener("message", ({ data }) => {
        if (first) began = performance.now();
        messages++;
        if (typeof data === "string") {
          const c = JSON.parse(data);
          if (c.type !== "receipt-confirmed" || c.sha256 !== sha) { reject(new Error("bad confirmation")); return; }
          peer.getStats().then(all => { let dtls; for (const s of all.values()) if (s.type === "transport") dtls = [s.tlsVersion, s.dtlsCipher, s.dtlsRole, s.srtpCipher]; resolve({ received: at, sha256: sha, seconds, messages, dtls, id: channel.id, label: channel.label }); channel.close(); peer.close(); });
          return;
        }
        const v = new DataView(data), offset = Number(v.getBigUint64(8)), size = v.getUint32(17), d = new Uint8Array(data, 21);
        if (v.getUint8(0) !== 7 || size !== d.length || (!first && offset !== at)) { reject(new Error("frame out of place")); return; }
        if (first) at = offset;
        first = false;
        if (v.getUint8(16) === 1) { seconds = (performance.now() - began) / 1000; sha = digest(); channel.send(JSON.stringify({ type: "verified", size: at, sha256: sha })); return; }
        update(d); at = offset + size;
        if (stop && at >= stop) { resolve({ vanished: at }); return; }
        channel.send(JSON.stringify({ type: "persisted", offset: at }));
      });
    });
  });
  window.done.catch(() => {});
}, { servers: JSON.parse(process.argv[2] ?? "[]"), relay: !!process.env.RELAY_ONLY, stop: Number(process.env.STOP_AFTER ?? 0) });
const lines = createInterface({ input: process.stdin });
const offer = JSON.parse((await lines[Symbol.asyncIterator]().next()).value);
let code = 0;
try {
  say(await page.evaluate(async offer => {
    await peer.setRemoteDescription(offer);
    await peer.setLocalDescription(await peer.createAnswer());
    const until = Date.now() + 5000;
    while (peer.iceGatheringState !== "complete" && Date.now() < until) await new Promise(r => setTimeout(r, 20));
    return peer.localDescription.toJSON();
  }, offer));
  say(await page.evaluate(() => window.done));
} catch (error) { code = 1; say({ error: String(error.message).split("\n")[0] }); }
await browser.close();
process.exit(code);
