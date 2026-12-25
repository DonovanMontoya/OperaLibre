// The real gift broker's code on this machine: `node broker.mjs share_broker_worker.json`, with rooms kept in memory.
// After share-broker/test/node-fixture-server.mjs, but from the compiled modules a server installs. Prints its address.
// With the folder that share-broker-blood/build.sh makes instead of that file, it is the broker in Blood.
import { createServer } from "node:http";
import { createServer as createSecure } from "node:https";
import { mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
const given = resolve(process.argv[2]), folder = mkdtempSync(join(tmpdir(), "opl-broker-"));
writeFileSync(join(folder, "package.json"), '{"type":"module"}');
let made;
if (statSync(given).isDirectory()) {
  writeFileSync(join(folder, "broker.js"), readFileSync(join(given, "broker.js")));
  made = (await import(join(folder, "broker.js"))).broker(new WebAssembly.Module(readFileSync(join(given, "broker.wasm"))));
} else {
  for (const [name, text] of Object.entries(JSON.parse(readFileSync(given, "utf8")).modules)) writeFileSync(join(folder, name), text);
  made = await import(join(folder, "index.js"));
}
const { default: broker, SecureRoom } = made;
const hex = async text => Buffer.from(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text))).toString("hex");
const env = { EXPERIMENTAL_ENABLED: "true", OWNER_SECRET_DIGEST_HEX: await hex(process.env.OWNER_SECRET), SIGNING_SECRET: "5".repeat(64) };
const rooms = new Map();
env.ROOMS = { idFromName: name => name, get(name) {
  if (!rooms.has(name)) {
    const values = new Map(); let tail = Promise.resolve();
    rooms.set(name, new SecureRoom({ storage: {
      async get(key) { return structuredClone(values.get(key)); },
      async put(key, value) { values.set(key, structuredClone(value)); },
      transaction(work) {
        const result = tail.then(async () => {
          const staged = new Map(structuredClone([...values]));
          const back = await work({ async get(key) { return structuredClone(staged.get(key)); }, async put(key, value) { staged.set(key, structuredClone(value)); } });
          values.clear(); for (const [key, value] of staged) values.set(key, value);
          return back;
        });
        tail = result.catch(() => {}); return result;
      },
    } }, env));
  }
  return rooms.get(name);
} };
const asked = new Map(); let down = false;
const answer = async (incoming, outgoing) => {
  const parts = []; for await (const part of incoming) parts.push(part);
  if (incoming.url === "/test/asked") { outgoing.end(JSON.stringify(Object.fromEntries(asked))); asked.clear(); return; }
  if (incoming.url.startsWith("/test/down")) { down = incoming.url.endsWith("1"); outgoing.end("{}"); return; }
  // It allows thirty claims a minute, which is about right for people and too few for tests.
  if (incoming.url === "/test/calm") { rooms.delete("issuance-rate"); outgoing.end("{}"); return; }
  if (down) { incoming.socket.destroy(); return; }
  const action = incoming.url.split("/")[1]; asked.set(action, (asked.get(action) ?? 0) + 1);
  try {
    const method = incoming.method, back = await broker.fetch(new Request(new URL(incoming.url, "https://fixture.invalid"), { method, headers: incoming.headers, ...(method === "GET" || method === "HEAD" ? {} : { body: Buffer.concat(parts) }) }), env);
    outgoing.writeHead(back.status, Object.fromEntries(back.headers)); outgoing.end(Buffer.from(await back.arrayBuffer()));
  } catch (error) { outgoing.writeHead(500); outgoing.end(); }
};
// The same rooms over HTTPS too, when TLS names a certificate and its key.
const server = createServer(answer), secure = process.env.TLS ? createSecure({ cert: readFileSync(process.env.TLS + ".pem"), key: readFileSync(process.env.TLS + ".key") }, answer) : null;
const ports = [];
for (const s of [server, secure]) if (s) ports.push(await new Promise(done => s.listen(0, "127.0.0.1", () => done(s.address().port))));
process.stdout.write(`http://127.0.0.1:${ports[0]}${ports[1] ? ` https://localhost:${ports[1]}` : ""}\n`);
