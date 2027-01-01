// Runs both brokers as Workers in Cloudflare's own runtime, with storage on disk, and compares what they answer. Then each
// goes on with the rooms the other one left. Usage: node worker.mjs OUT WORKERD, where OUT is what build.sh made and WORKERD
// the program of the npm package @cloudflare/workerd-*.
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, copyFileSync, rmSync } from "node:fs";
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
const [out, workerd] = process.argv.slice(2), there = mkdtempSync(join(tmpdir(), "worker-")), running = new Set();
process.on("exit", () => { for (const p of running) p.kill("SIGKILL"); rmSync(there, { recursive: true, force: true }); });
const compiled = JSON.parse(readFileSync(join(import.meta.dirname, "../../apps/server/src/share_broker_worker.json")));
const code = { today: Object.entries(compiled.modules), blood: ["index.js", "broker.js", "broker.wasm"].map(name => [name, readFileSync(join(out, name))]) };
const free = () => new Promise(done => { const s = createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => done(port)); }); });

/** Starts one of the brokers on the rooms in a folder. */
async function start(which, rooms) {
  const dir = mkdtempSync(join(there, `${which}-`)), port = await free(); mkdirSync(join(there, rooms), { recursive: true });
  for (const [name, text] of code[which]) writeFileSync(join(dir, name), text);
  const names = code[which].map(([name]) => name).sort((a, b) => (b === "index.js") - (a === "index.js"));
  const digest = createHash("sha256").update("owner").digest("hex");
  writeFileSync(join(dir, "config.capnp"), `using Workerd = import "/workerd/workerd.capnp";
const config :Workerd.Config = (services = [(name = "main", worker = .broker), (name = "rooms", disk = (path = "${join(there, rooms)}", writable = true))], sockets = [(name = "http", address = "127.0.0.1:${port}", http = (), service = "main")]);
const broker :Workerd.Worker = (modules = [${names.map(n => `(name = "${n}", ${n.endsWith(".wasm") ? "wasm" : "esModule"} = embed "${n}")`).join(", ")}], compatibilityDate = "${compiled.compatibilityDate}",
  bindings = [(name = "ROOMS", durableObjectNamespace = "SecureRoom"), (name = "EXPERIMENTAL_ENABLED", text = "true"), (name = "OWNER_SECRET_DIGEST_HEX", text = "${digest}"), (name = "SIGNING_SECRET", text = "${"s".repeat(32)}")],
  durableObjectNamespaces = [(className = "SecureRoom", uniqueKey = "rooms", enableSql = true)], durableObjectStorage = (localDisk = "rooms"));
`);
  const p = spawn(workerd, ["serve", join(dir, "config.capnp")], { stdio: ["ignore", "inherit", "inherit"] }); running.add(p);
  for (let i = 0; ; i++) { try { await fetch(`http://127.0.0.1:${port}/`); break; } catch (x) { if (i > 100) throw x; await new Promise(r => setTimeout(r, 50)); } }
  return { at: `http://127.0.0.1:${port}`, stop: () => new Promise(done => { p.once("exit", () => { running.delete(p); done(); }); p.kill("SIGTERM"); }) };
}

let two = [await start("today", "a"), await start("blood", "b")], count = 0;
async function both(path, body, { owner, method = "POST", origin = "https://localhost", loose } = {}) {
  const answers = [];
  for (const [i, w] of two.entries()) {
    const said = typeof body === "function" ? body(i) : body;
    const r = await fetch(`${w.at}/${path}`, { method, headers: { origin, ...(owner ? { authorization: "Bearer owner" } : {}) }, body: method === "POST" ? typeof said === "string" ? said : JSON.stringify(said ?? {}) : undefined });
    // Whether the connection is closed after a body that was too long depends on how much of it had arrived.
    const headers = [...r.headers].filter(([name]) => !["date", "content-length", "transfer-encoding", "connection"].includes(name)), text = await r.text();
    answers.push({ status: r.status, headers, text });
  }
  count++;
  const shown = answers.map(a => JSON.stringify(loose ? [a.status, a.headers] : a));
  if (shown[0] !== shown[1]) { console.log(`${path} differs:\n today ${shown[0].slice(0, 800)}\n Blood ${shown[1].slice(0, 800)}`); process.exit(1); }
  return answers;
}
const until = Math.floor(Date.now() / 1000) + 3000, room = "room____________", own = Buffer.alloc(32, 7).toString("base64url"), checks = [];
const expect = (what, answers, status) => { if (answers[0].status !== status) { console.log(`${what}: ${answers[0].status} instead of ${status}`); process.exit(1); } checks.push(what); return answers; };
const claim = async (role, nonce, previousNonce, to = room) => JSON.parse(expect("issue", await both("issue", { room: to, role, nonce, expiresAt: until, previousNonce }, { owner: true }), 200)[0].text);

expect("the gift page", await both("gift", undefined, { method: "GET", origin: "https://localhost" }), 200);
expect("a stranger's page", await both("issue", {}, { origin: "https://attacker.example" }), 403);
expect("not the owner", await both("issue", {}), 401);
expect("set aside", await both(`reserve/${room}`, { reservationId: own, expiresAt: until }, { owner: true }), 204);
const p = await claim("producer", "producer_nonce_1"), r = await claim("recipient", "recipient_nonce1");
expect("leave the preview", await both(`preview-put/${room}`, { nonce: "A".repeat(16), ciphertext: "B".repeat(174784), expiresAt: until }, { owner: true }), 204);
expect("a preview too long", await both(`preview-put/${room}`, "x".repeat(184321), { owner: true }), 413);
expect("read the preview", await both(`preview-read/${room}`, r), 200);
expect("enter", await both(`claim/${room}`, p), 204);
expect("enter twice", await both(`claim/${room}`, p), 403);
expect("enter with a secret", await both(`recovery-claim/${room}`, { ...r, recoverySecret: own }), 204);
expect("read without the secret", await both(`preview-read/${room}`, r), 403);
expect("send", await both(`send/${room}`, { ...p, sequence: 1, kind: "offer", message: "v=0\r\né😀 \"" }), 204);
expect("poll", await both(`poll/${room}`, { ...r, recoverySecret: own, after: 0 }), 200);
const [a, b] = expect("who follows", await both(`recovery-successor/${room}`, { ...r, recoverySecret: own }, { loose: true }), 200).map(x => JSON.parse(x.text));
if (Object.keys(a).join() !== Object.keys(b).join() || JSON.parse(a.payload).nonce.length !== JSON.parse(b.payload).nonce.length || a.payload === b.payload) throw new Error("The successors are not alike.");
const following = [a, b];
expect("resume", await both(`resume/${room}`, i => ({ ...r, recoverySecret: own, nextPayload: following[i].payload, nextSignature: following[i].signature, generation: 0 })), 204);
// Many at once: one of them wins, whoever it is.
const racers = await Promise.all(two.map(w => Promise.all(Array.from({ length: 12 }, () => fetch(`${w.at}/send/${room}`, { method: "POST", body: JSON.stringify({ ...p, sequence: 1, kind: "offer", message: "x", generation: 1 }) }).then(x => x.status)))));
for (const all of racers) if (all.filter(s => s === 204).length !== 1 || all.filter(s => s === 409).length !== 11) throw new Error(`Racing: ${all}`);
checks.push("twelve at once");

// Each goes on with the other's rooms.
for (const w of two) await w.stop();
two = [await start("today", "b"), await start("blood", "a")]; following.reverse();
expect("poll after the change", await both(`poll/${room}`, i => ({ ...following[i], recoverySecret: own, after: 0, generation: 1 })), 200);
expect("session after the change", await both(`session/${room}`, p), 200);
expect("the old claim", await both(`session/${room}`, { ...r, recoverySecret: own }), 403);
const next = await claim("producer", "producer_nonce_2", "producer_nonce_1");
expect("resume after the change", await both(`resume/${room}`, { ...p, nextPayload: next.payload, nextSignature: next.signature, generation: 1 }), 204);
expect("send after the change", await both(`send/${room}`, i => ({ ...following[i], recoverySecret: own, sequence: 1, kind: "ready", message: "", generation: 2 })), 204);
expect("the preview after the change", await both(`preview-read/${room}`, i => ({ ...following[i], recoverySecret: own })), 200);
expect("give up", await both(`cleanup/${room}`, { reservationId: own, expiresAt: until }, { owner: true }), 204);
expect("give up again", await both(`cleanup/${room}`, { reservationId: own, expiresAt: until }, { owner: true }), 204);
expect("nobody is left", await both(`session/${room}`, next), 403);
let limited = 0; for (let i = 0; i < 40; i++) if ((await both("issue", { room, role: "producer", nonce: "producer_nonce_3", expiresAt: until }, { owner: true }))[0].status === 429) limited++;
if (!limited) throw new Error("Nobody was told to slow down."); checks.push("too many claims");

// How long a request takes from outside, storage on disk included.
for (const w of two) {
  const to = "speed_room______", ask = (path, body) => fetch(`${w.at}/${path}/${to}`, { method: "POST", body: JSON.stringify(body) });
  const { signature } = { signature: "0".repeat(64) }; const times = [];
  for (let i = 0; i < 1500; i++) { const from = performance.now(); await (await ask("session", { payload: "{}", signature })).arrayBuffer(); times.push(performance.now() - from); }
  w.time = times.sort((x, y) => x - y)[750];
}
for (const w of two) await w.stop();
console.log(`${count} requests and ${checks.length} checks in workerd, all the same. A refused request takes ${two[0].time.toFixed(2)} ms (today's) and ${two[1].time.toFixed(2)} ms (Blood's).`);
process.exit(0);
