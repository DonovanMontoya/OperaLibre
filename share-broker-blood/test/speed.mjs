// How long both brokers take for the same requests, in microseconds of processor time each. Usage: node speed.mjs OUT
// The storage is a Map, so this is the broker's own work without Cloudflare's.
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { createHash } from "node:crypto";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
const out = process.argv[2], there = mkdtempSync(join(tmpdir(), "broker-")); process.on("exit", () => rmSync(there, { recursive: true }));
writeFileSync(join(there, "package.json"), '{"type":"module"}');
for (const [name, text] of Object.entries(JSON.parse(readFileSync(join(import.meta.dirname, "../../apps/server/src/share_broker_worker.json"))).modules)) writeFileSync(join(there, name), text);
const load = path => import(pathToFileURL(path).href), bytes = readFileSync(join(out, "broker.wasm")), program = new WebAssembly.Module(bytes);
const makers = { "today's": await load(join(there, "index.js")), "Blood's": (await load(resolve(out, "broker.js"))).broker(program) };
const until = Math.floor(Date.now() / 1000) + 3000, room = "room____________", word = n => "A".repeat(n), message = "v=0\r\n" + "a=candidate:1 1 udp 2122260223 192.0.2.1 54321 typ host\r\n".repeat(100);
const rows = {};
for (let round = 0; round < 3; round++) for (const [who, { default: front, SecureRoom }] of Object.entries(makers)) {
  const rooms = new Map(), env = { EXPERIMENTAL_ENABLED: "true", OWNER_SECRET_DIGEST_HEX: createHash("sha256").update("owner").digest("hex"), SIGNING_SECRET: "s".repeat(32) };
  env.ROOMS = { idFromName: name => name, get(name) { if (!rooms.has(name)) { const m = new Map(), kept = { async get(k) { return structuredClone(m.get(k)); }, async put(k, v) { m.set(k, structuredClone(v)); }, transaction(f) { return f(kept); } }; rooms.set(name, Object.assign(new SecureRoom({ storage: kept }, env), { m })); } return rooms.get(name); } };
  const put = (path, body, owner) => front.fetch(new Request(`https://b.example/${path}`, { method: "POST", headers: { origin: "https://localhost", ...(owner ? { authorization: "Bearer owner" } : {}) }, body: JSON.stringify(body) }), env);
  const claim = async (role, nonce) => (await put("issue", { room, role, nonce, expiresAt: until }, true)).json();
  const p = await claim("producer", "producer_nonce_1"), r = await claim("recipient", "recipient_nonce1");
  await put(`claim/${room}`, p); await put(`claim/${room}`, r); await put(`preview-put/${room}`, { nonce: word(16), ciphertext: word(120000), expiresAt: until }, true);
  await put(`send/${room}`, { ...p, sequence: 1, kind: "offer", message }); for (let i = 2; i < 9; i++) await put(`send/${room}`, { ...p, sequence: i, kind: "ice", message: "candidate" });
  const m = rooms.get(room).m, times = async (n, f) => { for (let i = 0; i < n / 5; i++) await f(); const from = process.cpuUsage(); for (let i = 0; i < n; i++) await f(); const { user, system } = process.cpuUsage(from); return (user + system) / n; };
  const all = {
    "issue a claim": () => { rooms.get("issuance-rate").m.clear(); return put("issue", { room, role: "producer", nonce: "producer_nonce_1", expiresAt: until }, true); },
    "poll, nothing new": () => put(`poll/${room}`, { ...r, after: 8 }), "poll, 9 KB waiting": () => put(`poll/${room}`, { ...r, after: 0 }),
    "send": () => { const q = m.get("queue:producer"); if (q.length > 8) m.set("queue:producer", q.slice(0, 8)); return put(`send/${room}`, { ...p, sequence: 9, kind: "ice", message: "candidate" }); },
    "read the preview, 120 KB": () => put(`preview-read/${room}`, r), "the gift page": () => front.fetch(new Request("https://b.example/gift"), env), "a forged claim": () => put(`poll/${room}`, { ...r, signature: "0".repeat(64), after: 0 }),
  };
  for (const [name, f] of Object.entries(all)) { const a = await f(); if (a.status > 299 && name !== "a forged claim") throw new Error(`${who} ${name}: ${a.status}`); const t = await times(name.includes("KB") ? 500 : 2000, f); (rows[name] ??= {})[who] = Math.min(rows[name][who] ?? Infinity, t); }
}
for (const [name, row] of Object.entries(rows)) console.log(name.padEnd(28), Object.entries(row).map(([who, t]) => `${who} ${t.toFixed(0)}`.padEnd(16)).join(""));
const from = performance.now(); new WebAssembly.Instance(new WebAssembly.Module(bytes), {}); console.log(`compiling and starting the program: ${(performance.now() - from).toFixed(1)} ms`);
