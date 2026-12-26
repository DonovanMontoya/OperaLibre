// Puts the same requests to today's broker (TypeScript, the copy the server installs) and to the one in Blood, and compares
// status, headers, body and everything the rooms have stored after each. Usage: node both.mjs OUT [STEPS] [SEED]
// OUT is what build.sh made. The clock stands still during a request, and random numbers are the same for both.
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { createHash, createHmac } from "node:crypto";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const [out, steps = "40000", seed = "1"] = process.argv.slice(2), here = import.meta.dirname, there = mkdtempSync(join(tmpdir(), "broker-"));
process.on("exit", () => rmSync(there, { recursive: true }));
writeFileSync(join(there, "package.json"), '{"type":"module"}');
for (const [name, text] of Object.entries(JSON.parse(readFileSync(join(here, "../../apps/server/src/share_broker_worker.json"))).modules)) writeFileSync(join(there, name), text);
const load = path => import(pathToFileURL(path).href);
const today = await load(join(there, "index.js")), blood = (await load(resolve(out, "broker.js"))).broker(new WebAssembly.Module(readFileSync(join(out, "broker.wasm"))));

let state = +seed; // xorshift32
const next = () => { state ^= state << 13; state ^= state >>> 17; state ^= state << 5; return state >>> 0; };
const below = n => next() % n, one = list => list[below(list.length)], maybe = n => below(100) < n;
let now = 1_800_000_000_000, luck = 1;
Date.now = () => now;
crypto.getRandomValues = to => { for (let i = 0; i < to.length; i++) to[i] = luck * (i + 7) >>> (i % 5); return to; };

const OWNER = "the-owner", SECRET = "s".repeat(31) + "é";
const settings = { EXPERIMENTAL_ENABLED: "true", OWNER_SECRET_DIGEST_HEX: createHash("sha256").update(OWNER).digest("hex"), SIGNING_SECRET: SECRET };
function world({ default: front, SecureRoom }) {
  const rooms = new Map(), env = { ...settings, ROOMS: { idFromName: name => name, get(name) {
    if (!rooms.has(name)) {
      const values = new Map();
      const kept = on => ({ async get(key) { return structuredClone(on.get(key)); }, async put(key, value) { on.set(key, structuredClone(value)); } });
      rooms.set(name, { values, room: new SecureRoom({ storage: { ...kept(values), async transaction(f) { const staged = new Map(values); const r = await f(kept(staged)); values.clear(); for (const [k, v] of staged) values.set(k, v); return r; } } }, env) });
    }
    return rooms.get(name).room;
  } } };
  return { env, front, rooms, all: () => JSON.stringify([...rooms].map(([name, { values }]) => [name, [...values].sort(([a], [b]) => a < b ? -1 : 1)])) };
}
let worlds = [world(today), world(blood)];
const seen = new Map(); let count = 0;

/** What a request is made of: [address, options, room to ask directly, other settings]. */
async function put(address, options, direct, other) {
  luck = next() | 1; count++;
  const said = [];
  for (const w of worlds) {
    const request = new Request(address, options), env = other ? { ...w.env, ...other } : w.env;
    try {
      const r = await (direct ? w.env.ROOMS.get(direct).fetch(request) : w.front.fetch(request, env));
      said.push(JSON.stringify([r.status, [...r.headers].sort(), r.body && Buffer.from(await r.arrayBuffer()).toString("latin1"), w.all()]));
    } catch (fault) { said.push(`${w === worlds[0] ? "today's" : "Blood's"} broker threw ${fault?.message}`); }
  }
  const status = said[0].startsWith("[") ? JSON.parse(said[0])[0] : "thrown", path = new URL(address).pathname.split("/")[1], key = `${direct ? "room " : ""}${path} ${status}`;
  seen.set(key, (seen.get(key) ?? 0) + 1);
  // Today's broker throws at some bodies that are JSON but no object, which Cloudflare turns into an error 500.
  if (said[0] !== said[1]) { console.log(`Step ${count} differs:`, address, JSON.stringify(options)?.slice(0, 1500), direct ?? "", other ?? "", "\n today", said[0].slice(0, 1500), "\n Blood", said[1].slice(0, 1500)); process.exit(1); }
  return said[0].startsWith("[") ? JSON.parse(said[0]) : [500];
}

const ODD = ["null", "true", "false", "0", "-0", "1", "2", "-1", '""', '"x"', "1e3", "1.5", "1.0", "0.1e1", "9007199254740991", "9007199254740992", "1e400", "-1e400", "1e-400", "[]", "{}", '[1,{"a":[]}]', '"\\ud800"', '"\\udc00"', '"\\ud800\\ud800\\udc00"', '"\\ud83d\\ude00"', '"AAAAAAAAAAAAAAAAAAAA\\n"', '"AAAAAAAAAAAAAAAA"', '"producer"', '"recipient"', "\"" + "B".repeat(129) + "\"", '" "'];
const BROKEN = ["", " ", "null", "[]", "1", '"x"', "true", "{", "}", "{}", "{}x", '{"a":1,}', "{'a':1}", '{"a":01}', '{"a":1.}', '{"a":.5}', '{"a":+1}', '{"a":1e}', '{"a":"\t"}', '{"a":"\\x"}', '{"a":"\\u12g4"}', '{"a"}', '{"a":}', "{,}", "[1,]", "[1 2]", "nul", "NaN", "\ufeff{}", "\u00a0{}", "01", "-", "-01", "1.", ".5", "+1", "1e", "1e+", "1E+5", "1e5.5", "0x1", "Infinity", "- 1", "\"\u007f\"", "\"\u2028\"", "[1,2,[3],{}]", "{\"a\":{\"b\":[]},\"a\":2}", "[,]", "{\"a\":1,,\"b\":2}", "[1]]", "\"a\"\"b\"", "\"a", "\"\\", "tru", "truex", "null1", "[".repeat(3000) + "]".repeat(3000), "[".repeat(3000), '{"a":'.repeat(900) + "1" + "}".repeat(900), "[}", '{"a":1]', '{"a":tru}', "// x\n{}"];

/** What might be JSON. Where the rest of a request is right, the answer tells whether a broker took it for that. */
const garbage = () => Array.from({ length: 1 + below(9) }, () => one(['"', '"', "{", "}", "[", "]", ",", ":", "0", "1", "9", ".", "e", "E", "+", "-", "\\", "u", "b", "t", "true", "null", "false", " ", "\t", "\n", "\u0001", "\u007f", "é", "/", '"a"', '"a":', "\\u0041", "\\ud800"])).join("");

/** An object as text, now and then with something odd in it: a value, blanks, the same name twice, an unknown name. */
function text(o, odd = 12, values = ODD) {
  let all = Object.entries(o).filter(([, v]) => v !== undefined).map(([k, v]) => [JSON.stringify(k), JSON.stringify(v)]);
  if (all.length && maybe(odd)) {
    const i = below(all.length);
    switch (below(6)) {
      case 0: all.splice(i, 1); break;
      case 1: all.push([all[i][0], one(values)]); break;
      case 2: all.unshift([all[i][0], one(values)]); break;
      case 3: all[i] = [`"\\u${all[i][0].charCodeAt(1).toString(16).padStart(4, "0")}${all[i][0].slice(2)}`, all[i][1]]; break;
      default: all[i][1] = one(values);
    }
  }
  if (maybe(8)) all.push(['"more"', one([one(values), one(BROKEN), garbage()])]);
  const s = maybe(5) ? one([" ", "\n", "\t\r "]) : "";
  return `${s}{${all.map(([k, v]) => `${s}${k}${s}:${s}${v}${s}`).join(",")}}${s}`;
}
/** The bytes of a body, now and then broken, not UTF-8 or too long. */
function bytes(t, most) {
  if (maybe(2)) t = one(BROKEN);
  if (maybe(1)) return Buffer.concat([Buffer.from(t.slice(0, 5)), Buffer.from([0xff, 0xc3, 0x28]), Buffer.from(t.slice(5))]);
  if (maybe(1)) return Buffer.from("\ufeff" + t);
  if (maybe(2)) return Buffer.from(t + " ".repeat(Math.max(0, most + below(3) - 1 - Buffer.byteLength(t))));
  return Buffer.from(t);
}

const ROOMS = ["room____________", "other-room-12345", "third_room______", "R".repeat(128)], URL_TEXT = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const word = n => Array.from({ length: n }, () => URL_TEXT[below(64)]).join("");
const names = { producer: Array.from({ length: 7 }, (_, i) => `producer_nonce_${i}`), recipient: Array.from({ length: 7 }, (_, i) => `recipient_nonce${i}`) };
const secrets = [Buffer.alloc(32, 1).toString("base64url"), Buffer.alloc(32, 2).toString("base64url"), "B".repeat(43), "short"], reservations = [word(43), word(43)], ORIGINS = ["capacitor://localhost", "http://localhost", "https://localhost", "http://127.0.0.1:49201", "https://attacker.example", "null"];
let claims = [], until = 0;
function fresh() { worlds = [world(today), world(blood)]; claims = []; until = Math.floor(now / 1000) + one([300, 300, 3000, 86400, 40]); }
/** What a room holds, as today's broker left it. */
const holds = (room, key) => worlds[0].rooms.get(room)?.values.get(key);
const sign = payload => ({ payload, signature: createHmac("sha256", SECRET).update(payload).digest("hex") });

function headers(owner) {
  const h = {};
  if (owner ? !maybe(4) : maybe(3)) h.authorization = maybe(4) ? one(["Bearer ", "Bearer", "bearer the-owner", "the-owner", "Bearer the-owner2", "Basic x"]) : `Bearer ${OWNER}`;
  if (maybe(25)) h.origin = one(ORIGINS.slice(0, maybe(80) ? 4 : 6));
  if (maybe(2)) h["content-length"] = one(["0", "10", "4096", "4097", "8192", "8193", "184320", "184321", "1e3", "-1", "x", " ", "99999999999999999999999", "007"]);
  if (maybe(2)) h["access-control-request-method"] = "POST";
  return h;
}
const post = (path, t, owner, most = 8192) => put(`https://broker.example/${path}`, { method: maybe(1) ? one(["GET", "OPTIONS", "PUT", "HEAD", "DELETE"]) : "POST", headers: headers(owner), body: bytes(t, most) });
/** GET and HEAD have no body. */
async function send(path, t, owner, most) { try { return await post(path, t, owner, most); } catch (x) { if (x instanceof TypeError) return [0]; throw x; } }

async function issue(room, role) {
  const nonce = one(names[role]), previousNonce = maybe(60) ? holds(room, `claim:${role}`)?.nonce ?? one(names[role]) : undefined;
  // A claim that carries the right signature but was never made this way. Half a surrogate pair as its number is left out:
  // Blood's texts cannot hold one, and nobody without the signing secret could write such a claim.
  if (maybe(12)) {
    const s = sign(maybe(10) ? one(BROKEN) : text({ room, role, nonce, previousNonce, expiresAt: until }, 70, ODD.filter(v => !/\\ud[8c]/.test(v)))); claims.push({ room, role, nonce, previousNonce, ...s }); return;
  }
  if (maybe(40)) { claims.push({ room, role, nonce, previousNonce, ...sign(JSON.stringify({ room, role, nonce, expiresAt: until, previousNonce })) }); return; }
  const r = await send("issue", text({ room, role, nonce, expiresAt: until + (maybe(4) ? one([1, -100000, 100000]) : 0), previousNonce }), true, 4096);
  if (r[0] === 200) claims.push({ room, role, nonce, previousNonce, ...JSON.parse(r[2]) });
}

/** A claim that the room would let in now, if there is one, or any. */
function claim(room, role) {
  const mine = claims.filter(c => c.room === room && c.role === role), now = holds(room, `claim:${role}`)?.nonce;
  return maybe(88) && mine.findLast(c => c.nonce === now) || one(mine.length ? mine : claims);
}
async function step() {
  if (maybe(30)) now += below(maybe(5) ? 200000 : 3000);
  if (maybe(1) && maybe(60)) return fresh();
  const room = one(maybe(80) ? ROOMS.slice(0, 2) : ROOMS), role = one(["producer", "recipient"]), way = below(100);
  if (!claims.length || way < 14) return issue(room, role);
  const c = claim(room, role), said = { payload: c.payload, signature: maybe(2) ? one(["0".repeat(64), c.signature.toUpperCase(), "", c.signature.slice(1)]) : c.signature };
  const recovery = holds(room, "recovery:recipient"), own = maybe(90) && recovery ? secrets.find(s => createHash("sha256").update(s).digest().equals(Buffer.from(recovery.digest))) : one(secrets);
  if (c.role === "recipient" ? !maybe(10) : maybe(5)) said.recoverySecret = own;
  const generation = maybe(95) ? holds(room, "generation") ?? (maybe(50) ? 0 : undefined) : one([0, 1, 2, 3]);
  const to = maybe(97) ? c.room : one([room, "short", "R".repeat(129), "room____________/more", "room%20__________", ""]);
  const go = (action, more = {}, odd) => send(`${action}/${to}`, text({ ...said, ...more }, odd), action === "preview-put", action === "preview-put" ? 184320 : 8192);
  if (way < 24) return go("claim");
  if (way < 32) return go("recovery-claim");
  if (way < 38) return go("recovery-successor");
  if (way < 50) {
    const promised = recovery?.successor, following = c.role === "recipient" && promised && maybe(85) ? promised : claims.findLast(x => x.room === c.room && x.role === c.role && x.previousNonce === c.nonce) ?? one(claims);
    return go("resume", { nextPayload: following.payload, nextSignature: following.signature, generation: generation ?? 0 });
  }
  if (way < 55) return go("session", maybe(20) ? { generation } : {});
  if (way < 72) {
    const sender = c.role === "producer", there = holds(room, sender ? "queue:producer" : "queue:recipient")?.length ?? 0, sequence = maybe(92) ? there + 1 : below(35);
    const kind = maybe(94) ? sequence === 1 ? sender ? "offer" : "ready" : sequence === 2 && !sender ? "answer" : "ice" : one(["offer", "ready", "answer", "ice", "x"]);
    const message = maybe(4) ? one(["a", "é", "😀"]).repeat(one([1792, 3584, 7168, 7169, 1793])) : one(["", "sdp", "é\u0000\n\"\\", "\ud800", "😀", "</script>"]);
    return go("send", { generation, sequence, kind, message }, 5);
  }
  if (way < 80) return go("poll", { generation, after: maybe(90) ? below(4) : one([32, 33, -1, 31]) });
  if (way < 84) return go("preview-put", { nonce: word(maybe(95) ? 16 : 15), ciphertext: word(maybe(95) ? 30 : one([21, 22, 174784, 174785])), expiresAt: until });
  if (way < 90) return go("preview-read");
  if (way < 94) return send(`${one(["reserve", "cleanup"])}/${maybe(97) ? room : one(["short", `${room}/x`, "", "issuance-rate"])}`, text({ reservationId: maybe(95) ? one(reservations) : word(42), expiresAt: until }), true, 4096);
  if (way < 95 && maybe(5)) { for (let i = 0; i < 32; i++) await issue(room, role); return; }
  if (way < 95) return maybe(50) ? send(`revoke/${maybe(90) ? room : one(["short", `${room}/x`, ""])}`, "", true) : undefined;
  if (way < 97) return put(`https://internal/${one(["claim", "session", "poll", "rate", "revoke", "reserve", "nothing", "", "send/x"])}`, { method: maybe(90) ? "POST" : "GET", ...(maybe(50) ? { headers: { "x-room": room } } : {}) }, room);
  if (way < 98) return put("https://internal/" + one(["session", "poll", "claim", "preview-read", "reserve", "cleanup"]), { method: "POST", body: bytes(text({ ...said, after: 0, room: c.room, generation, reservationId: one(reservations), expiresAt: until }), one([4096, 8192])), headers: maybe(30) ? { "x-room": room } : {} }, room);
  if (way < 99) return put(`https://broker.example/${one(["", "gift", "gift/", "gift?x=1", "issue/", "claim", "claim/", "Claim/room____________", "nothing/room____________", "favicon.ico"])}`, { method: one(["GET", "POST", "OPTIONS", "HEAD"]), headers: headers(false) });
  return put("https://broker.example/issue", { method: "POST", headers: headers(true), body: text({ room, role, nonce: names[role][0], expiresAt: until }) }, undefined, one([{ EXPERIMENTAL_ENABLED: "false" }, { EXPERIMENTAL_ENABLED: undefined }, { SIGNING_SECRET: "s".repeat(31) }, { SIGNING_SECRET: undefined }, { OWNER_SECRET_DIGEST_HEX: undefined }, { OWNER_SECRET_DIGEST_HEX: settings.OWNER_SECRET_DIGEST_HEX.toUpperCase() }, { OWNER_SECRET_DIGEST_HEX: "xy" }]));
}

const print = Array(32).fill("A1").join(":"), good = { origin: "https://gifts.owner.example", matchingAppBuildAcknowledged: true, appleAppIds: ["ABC1234567.com.example.reader"], androidApps: [{ packageName: "com.example.reader", sha256Fingerprints: [print] }] };
async function links() {
  const HOSTS = ["gifts.owner.example", "a.b", "a..b", ".a.b", "a.b.", "localhost", "1.2.3.4", "1.2.3", "a.1", "a.0x1f", "a.0xg", "a.0x", "a.1a", "xn--bcher-kva.example", "a_b.c", "a-.b", "-a.b", "a!$&'()+,;=~`{}\".b", "a*b.c", "A.b", "ä.b", "a%41.b", "a b.c", "a^b.c", "a|b.c", "a<b.c", "[::1]", "a.b:443", "a.b:8443", "u@a.b", "a.b/", "a.b?x", "a.b#x", "a[b.c", "a]b.c", "a\\b.c", "a\u007fb.c", "Z.b", "z.b", "aZb.c", "a.0xa", "a.0xf", "a.0x0", "a.0", "a.9", `${"a".repeat(502)}.b`, `${"a".repeat(503)}.b`, "a".repeat(64) + ".b", "a.".repeat(130) + "b", "09.08", "a.09", "", "."];
  const IDS = ["ABC1234567.com.example.reader", "ABC1234567.com", "ABC1234567.a.b", "abc1234567.a.b", "ABC123456.a.b.c", "ABC1234567.a..b", "ABC1234567.a.b.", "ABC1234567.a.b_", "ABC1234567.a.b\n", "ABC1234567.A-9.-", "ZAZ1234560.zaZ.az09", "ABC123456[.a.b", "ABC1234567.a", "ABC1234567..b", "ABC1234567." + "a.".repeat(122) + "bc", "ABC1234567." + "a.".repeat(122) + "b", "ABC1234567." + "a.".repeat(123) + "b", "", 5, null];
  const PACKAGES = ["com.example.reader", "com", "a.b", "a.1b", "a.b_1", "a._b", ".a.b", "1a.b", "_a.b", "azAZ.zZ09_", "a..b", "a.b.", "a.b\n", "a-b.c", "a.".repeat(127) + "bc", "a.".repeat(128) + "b", "", 5, null];
  const PRINTS = [print, print.toLowerCase(), print.slice(1), print + ":A1", print.replace(":", "A"), "0".repeat(95), print.replace("A", "G"), print.replace("A", "F"), print.replace("1", "9"), print.replace("1", "0"), print.replace("1", ":"), "", 1];
  const ask = (config, path, method = "GET", address = good.origin) => put(address + path, { method, ...(maybe(10) ? { headers: { origin: one(ORIGINS) } } : {}) }, undefined, { GIFT_APP_ASSOCIATIONS: typeof config === "string" ? config : JSON.stringify(config) });
  for (const path of ["/.well-known/apple-app-site-association", "/.well-known/assetlinks.json"]) {
    for (const host of HOSTS) { await ask({ ...good, origin: `https://${host}` }, path); let same; try { same = new URL(`https://${host}`); } catch { continue; } if (!same.username) await ask({ ...good, origin: `https://${host}` }, path, "GET", same.origin); }
    for (const origin of ["http://gifts.owner.example", "HTTPS://gifts.owner.example", "https:gifts.owner.example", "https:/gifts.owner.example", " https://gifts.owner.example", 5, null, undefined]) await ask({ ...good, origin }, path);
    for (const id of IDS) { await ask({ ...good, appleAppIds: [id] }, path); await ask({ ...good, appleAppIds: [IDS[0], id] }, path); }
    for (const packageName of PACKAGES) { await ask({ ...good, androidApps: [{ packageName, sha256Fingerprints: [print] }] }, path); await ask({ ...good, androidApps: [...good.androidApps, { packageName, sha256Fingerprints: [print] }] }, path); }
    for (const p of PRINTS) { await ask({ ...good, androidApps: [{ packageName: "a.b", sha256Fingerprints: [p] }] }, path); await ask({ ...good, androidApps: [{ packageName: "a.b", sha256Fingerprints: [print, p] }] }, path); }
    for (const n of [0, 4, 5]) { await ask({ ...good, appleAppIds: Array.from({ length: n }, (_, i) => `ABC1234567.a.b${i}`) }, path); await ask({ ...good, androidApps: Array.from({ length: n }, (_, i) => ({ packageName: `a.b${i}`, sha256Fingerprints: Array.from({ length: n }, (_, k) => print.replace("A1", `B${k}`)) })) }, path); }
    for (const n of [4, 5]) await ask({ ...good, androidApps: Array.from({ length: n }, (_, i) => ({ packageName: `a.b${i}`, sha256Fingerprints: [print] })) }, path);
    for (const change of [{ appleAppIds: [], androidApps: [] }, { appleAppIds: {} }, { androidApps: "x" }, { androidApps: [null] }, { androidApps: [[]] }, { androidApps: [{}] }, { androidApps: [{ ...good.androidApps[0], more: 1 }] }, { androidApps: [{ packageName: "a.b", sha256Fingerprints: {} }] }, { matchingAppBuildAcknowledged: 1 }, { matchingAppBuildAcknowledged: "true" }, { matchingAppBuildAcknowledged: undefined }, { __proto__x: 1 }]) await ask({ ...good, ...change }, path);
    for (const raw of [...BROKEN, JSON.stringify(good) + " ".repeat(8192 - JSON.stringify(good).length), JSON.stringify(good) + " ".repeat(8193 - JSON.stringify(good).length), ...['{"__proto__":1,', '{"origin":5,'].map(first => first + JSON.stringify(good).slice(1)), JSON.stringify(good).slice(0, -1) + ',"origin":5}']) await ask(raw, path);
    for (const method of ["HEAD", "POST", "OPTIONS", "PUT"]) await ask(good, path, method);
    for (const address of ["http://gifts.owner.example", "https://gifts.owner.example:8443", "https://GIFTS.owner.example", "https://other.example"]) await ask(good, path, "GET", address);
    for (const more of ["?x=1", "?", "#x", "/", "/x"]) await ask(good, path + more);
  }
  for (const [a, b] of [["https://broker.example/gift", "GET"], ["https://broker.example/gift?token=PRIVATE", "GET"], ["https://broker.example/gift", "HEAD"]]) await put(a, { method: b });
  for (const origin of [...ORIGINS, ""]) for (const asks of ["POST", "GET", "post", undefined]) await put("https://broker.example/issue", { method: "OPTIONS", headers: { origin, ...(asks ? { "access-control-request-method": asks } : {}) } });
}

/** Every limit from both sides, which chance seldom meets. */
async function limits() {
  const go = (path, body, owner) => put(`https://broker.example/${path}`, { method: "POST", headers: owner ? { authorization: `Bearer ${OWNER}` } : {}, body: typeof body === "string" ? body : JSON.stringify(body) });
  const room = ROOMS[0], made = (role, nonce, previousNonce, expiresAt = until, to = room) => sign(JSON.stringify({ room: to, role, nonce, expiresAt, previousNonce })), own = { recoverySecret: secrets[0] };
  const world = () => { now = Math.ceil(now / 60000) * 60000; fresh(); until = now / 1000 + 300; };
  world(); for (let i = 0; i < 33; i++) await go("issue", { room, role: "producer", nonce: names.producer[0], expiresAt: until }, true);
  now += 60000; await go("issue", { room, role: "producer", nonce: names.producer[0], expiresAt: until }, true);
  for (const role of ["producer", "recipient"]) {
    world(); let c = made(role, `${role}_____________`), before = `${role}_____________`; await go(`claim/${room}`, c);
    for (let i = 0; i < 18; i++) { const nonce = `${role}_next_______${String.fromCharCode(97 + i)}`, n = made(role, nonce, before); const r = await go(`resume/${room}`, { ...c, nextPayload: n.payload, nextSignature: n.signature, generation: i }); if (r[0] !== 204) break; c = n; before = nonce; }
    for (const kind of ["offer", "ready", "answer", "ice"]) await go(`send/${room}`, { ...c, generation: 16, sequence: 1, kind, message: "" });
    for (let i = 2; i < 36; i++) for (const kind of ["answer", "ice"]) await go(`send/${room}`, { ...c, generation: 16, sequence: i, kind, message: "é".repeat(3584) + (i === 5 ? "x" : "") });
  }
  // Whoever goes on stays the same one, in the same room, for as long, and comes from the present claim.
  for (const other of [["producer", names.producer[1], names.producer[0], 301], ["producer", names.producer[1], names.producer[0], 299], ["recipient", names.producer[1], names.producer[0]], ["producer", names.producer[1], names.producer[2]], ["producer", names.producer[1]], ["producer", names.producer[0], names.producer[0]], ["producer", names.producer[1], names.producer[0], 300, ROOMS[1]], ["producer", names.producer[1], names.producer[0]]]) {
    world(); const p = made("producer", names.producer[0]), n = made(other[0], other[1], other[2], now / 1000 + (other[3] ?? 300), other[4]); await go(`claim/${room}`, p); await go(`resume/${room}`, { ...p, nextPayload: n.payload, nextSignature: n.signature, generation: 0 });
  }
  // The same recipient's claim, but for longer than the one the secret was left with.
  world(); await go(`recovery-claim/${room}`, { ...made("recipient", names.recipient[0]), ...own }); await go(`preview-put/${room}`, { nonce: word(16), ciphertext: word(22), expiresAt: until + 60 }, true); for (const more of [own, {}]) for (const at of [until, until + 60]) await go(`preview-read/${room}`, { ...made("recipient", names.recipient[0], undefined, at), ...more });
  // The recipient's own way on, until it ends.
  world(); let c = made("recipient", names.recipient[0]); await go(`recovery-claim/${room}`, { ...c, ...own });
  for (let i = 0; i < 18; i++) { const s = await go(`recovery-successor/${room}`, { ...c, ...own }), other = made("recipient", `another_________${i}`, JSON.parse(c.payload).nonce); await go(`resume/${room}`, { ...c, ...own, nextPayload: other.payload, nextSignature: other.signature, generation: i }); if (s[0] !== 200) break; const n = JSON.parse(s[2]); await go(`resume/${room}`, { ...c, ...own, nextPayload: n.payload, nextSignature: n.signature, generation: i }); c = n; }
  // The last moment, and the longest time ahead.
  for (const ahead of [-1, 0, 1, 86399, 86400, 86401]) for (const part of [0, 999]) {
    world(); now += part; const at = Math.floor(now / 1000) + ahead, preview = { nonce: word(16), ciphertext: word(22), expiresAt: at }, reservation = { reservationId: reservations[0], expiresAt: at };
    await go("issue", { room, role: "producer", nonce: names.producer[0], expiresAt: at }, true); await go(`reserve/${room}`, reservation, true); await go(`preview-put/${room}`, preview, true);
    await go(`claim/${room}`, made("producer", names.producer[0], undefined, at)); await go(`recovery-claim/${room}`, { ...made("recipient", names.recipient[0], undefined, at), ...own }); await go(`preview-read/${room}`, { ...made("recipient", names.recipient[0], undefined, at), ...own });
  }
  for (const later of [299, 300, 301]) {
    world(); const p = made("producer", names.producer[0]), r = made("recipient", names.recipient[0]), n = made("producer", names.producer[1], names.producer[0]), reservation = { reservationId: reservations[0], expiresAt: until };
    await go(`reserve/${room}`, reservation, true); await go(`claim/${room}`, p); await go(`recovery-claim/${room}`, { ...r, ...own }); await go(`preview-put/${room}`, { nonce: word(16), ciphertext: word(22), expiresAt: until }, true); now += later * 1000;
    await go(`session/${room}`, p); await go(`poll/${room}`, { ...r, ...own, after: 0 }); await go(`preview-read/${room}`, { ...r, ...own }); await go(`recovery-successor/${room}`, { ...r, ...own }); await go(`resume/${room}`, { ...p, nextPayload: n.payload, nextSignature: n.signature, generation: 0 }); await go(`reserve/${room}`, reservation, true); await go(`cleanup/${room}`, reservation, true); await go(`cleanup/${room}`, reservation, true);
  }
  // Every way to write a letter down, in the number of a claim, which a room then stores, and in a message.
  const WAYS = ['\\"\\\\\\/\\b\\f\\n\\r\\t', "\\u0041\\u00e9\\u20AC\\u0000\\u001f\\u007F", "\\ud83d\\ude00", "\\ud800\\udc00", "\\uDBFF\\uDFFF", "\\ud7ff\\ue000", "\\ud7ffx\\ue000", "😀\u{10000}\u{10ffff}é\u007f\u2028", "a\\/b"];
  for (const way of WAYS) {
    world(); const c = sign(`{"room":"${room}","role":"producer","nonce":"${way}","expiresAt":${until}}`), n = sign(`{"room":"${room}","role":"producer","nonce":"${way}+","previousNonce":"${way}","expiresAt":${until}}`);
    await go(`claim/${room}`, c); await go(`send/${room}`, `{"payload":${JSON.stringify(c.payload)},"signature":"${c.signature}","sequence":1,"kind":"offer","message":"${way}"}`); await go(`resume/${room}`, { ...c, nextPayload: n.payload, nextSignature: n.signature, generation: 0 }); await go(`session/${room}`, n);
    await go(`session/${room}`, `{"${way}":1,"payload":${JSON.stringify(n.payload)},"signature":"${n.signature}"}`);
  }
  for (const half of ["\\ud800", "\\udbff", "\\udc00", "\\udfff", "\\ud800\\ud800\\udc00", "\\udc00\\ud800", "\\ud800\\n", "\\ud800x\\udc00", "\\ud800\\\\udc00", "\\ud800\\ue000"]) for (const n of [0, 7165, 7166, 7162, 7163]) {
    world(); const c = made("producer", names.producer[0]); await go(`claim/${room}`, c); await go(`send/${room}`, `{"payload":${JSON.stringify(c.payload)},"signature":"${c.signature}","sequence":1,"kind":"offer","message":"${"x".repeat(n)}${half}"}`);
  }
  // Numbers at their ends, and a preview's lengths.
  for (const generation of [-1, 0, 1, 0.5, Number.MAX_SAFE_INTEGER - 1, Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER + 1]) { world(); const p = made("producer", names.producer[0]), n = made("producer", names.producer[1], names.producer[0]); await go(`claim/${room}`, p); for (const action of ["poll", "session", "resume"]) await go(`${action}/${room}`, { ...p, nextPayload: n.payload, nextSignature: n.signature, after: 0, generation }); }
  for (const [nonce, ciphertext] of [[16, 21], [16, 22], [16, 174784], [16, 174785], [15, 22], [17, 22]]) for (const bad of ["", "+"]) { world(); await go(`preview-put/${room}`, { nonce: word(nonce), ciphertext: bad + word(ciphertext - bad.length), expiresAt: until }, true); }
  for (const more of [8191, 8192, 8193]) await put(`https://internal/session`, { method: "POST", body: "{}" + " ".repeat(more - 2), headers: { "x-room": room } }, room);
  for (const address of [`//${room}`, `/claim//${room}`, "/c", "/c/", "//", "/revoke/"]) await go(address.slice(1), {}, true);
  await put("https://broker.example/issue", { method: "POST", headers: { authorization: "Bearer x" }, body: "{}" }, undefined, { OWNER_SECRET_DIGEST_HEX: createHash("sha256").update("x").digest("hex") });
  // The mark on a claim is written in small letters, every one of them.
  world(); { const c = made("producer", names.producer[0]); await go(`claim/${room}`, c); for (const letter of new Set(c.signature.match(/[a-f]/g))) await go(`session/${room}`, { ...c, signature: c.signature.replaceAll(letter, letter.toUpperCase()) }); await go(`session/${room}`, { ...c, signature: `${c.signature}0` }); await go(`session/${room}`, { ...c, signature: `g${c.signature.slice(1)}` }); }
  // An owner whose secret is nothing is nobody.
  for (const authorization of ["Bearer ", "", "Bearer"]) await put("https://broker.example/issue", { method: "POST", headers: { authorization }, body: "{}" }, undefined, { OWNER_SECRET_DIGEST_HEX: createHash("sha256").digest("hex") });
  // The signing secret needs 32 of JavaScript's units, of which some letters take two.
  for (const secret of ["\u{10000}".repeat(16), "😀".repeat(16), `${"😀".repeat(15)}x`, "é".repeat(32), "é".repeat(31)]) { world(); await put("https://broker.example/issue", { method: "POST", headers: { authorization: `Bearer ${OWNER}` }, body: JSON.stringify({ room, role: "producer", nonce: names.producer[0], expiresAt: until }) }, undefined, { SIGNING_SECRET: secret }); }
  // Lengths: of what is signed in JavaScript's units, of a name, of a body to the byte, of its announced length.
  world(); await go(`claim/${room}`, made("producer", names.producer[0]));
  for (const extra of ["x", "é", "😀", "\u{10000}"]) for (let n = 3930; n <= 4110; n += extra === "x" ? 1 : 7) { const s = sign(JSON.stringify({ room, role: "producer", nonce: names.producer[0], expiresAt: until, more: extra.repeat(extra.length === 2 ? n >> 1 : n) })); await go(`session/${room}`, s); }
  for (const n of [15, 16, 128, 129]) { await go(`session/${"a".repeat(n)}`, made("producer", "x", undefined, until, "a".repeat(n))); await go("issue", { room: "a".repeat(n), role: "producer", nonce: "b".repeat(n), previousNonce: "c".repeat(n), expiresAt: until }, true); await go("issue", { room, role: "producer", nonce: "b".repeat(n), previousNonce: "b".repeat(n), expiresAt: until }, true); }
  for (const [path, most] of [["issue", 4096], [`reserve/${room}`, 4096], [`session/${room}`, 8192], [`preview-put/${room}`, 184320]]) for (const more of [-1, 0, 1]) await go(path, "{}" + " ".repeat(most - 2 + more), true);
}
await links();
await limits();
fresh();
while (count < +steps) await step();
console.log(`${count} requests, all the same`); for (const [key, n] of [...seen].sort()) console.log(` ${key}: ${n}`);
