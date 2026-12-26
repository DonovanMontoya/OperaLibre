// What a Worker needs in JavaScript: it carries requests, what a room has stored and answers between Cloudflare and
// broker.wasm. Whatever is decided is decided there.
const reader = new TextDecoder(), writer = new TextEncoder();

const MOST = 180 * 1024;

/** Reads the body of a request, but no more than it may be: `size` then is more than `most`. */
async function read(request, asked, most) {
  asked.body = ""; asked.size = 0; if (!request.body) return;
  const from = request.body.getReader(), parts = [];
  for (;;) {
    const { done, value } = await from.read(); if (done) break;
    asked.size += value.byteLength; if (asked.size > most) { await from.cancel(); return; }
    parts.push(value);
  }
  let all = parts[0]; if (parts.length > 1) { all = new Uint8Array(asked.size); let at = 0; for (const part of parts) { all.set(part, at); at += part.byteLength; } }
  asked.body = reader.decode(all);
}

export function broker(module) {
  let e;
  function ask(whom, asked) {
    if (!e) { e = new WebAssembly.Instance(module, {}).exports; e.__wasm_call_ctors?.(); }
    try {
      asked.now = Date.now();
      const question = writer.encode(JSON.stringify(asked)), q = e.blood_alloc(question.length, 16) >>> 0;
      new Uint8Array(e.memory.buffer).set(question, q);
      const answer = whom(e)(q, question.length); e.blood_free(q, question.length);
      const n = e.broker_size(answer) >>> 0, p = e.blood_alloc(n, 16) >>> 0;
      e.broker_take(answer, p, n);
      const said = new Uint8Array(e.memory.buffer, p, n).slice(), end = said.indexOf(10); e.blood_free(p, n);
      const a = JSON.parse(reader.decode(end < 0 ? said : said.subarray(0, end))); if (end >= 0) a.body = said.subarray(end + 1);
      return a;
    } catch (fault) { e = undefined; throw fault; } // What ran into a fault is not used again.
  }
  const given = a => new Response(a.body ?? null, { status: a.status, headers: a.head });
  const header = (request, name) => request.headers.get(name) ?? undefined;

  /** One room. Cloudflare runs it in one place in the world and keeps its storage. */
  class SecureRoom {
    constructor(state, env) { this.state = state; this.env = env; }
    async fetch(request) {
      const room = e => e.broker_room, said = { method: request.method, path: new URL(request.url).pathname, room: header(request, "x-room"), length: header(request, "content-length"), secret: this.env.SIGNING_SECRET };
      if (said.path === "/recovery-successor") said.random = btoa(String.fromCharCode(...crypto.getRandomValues(new Uint8Array(32)))).replaceAll("+", "-").replaceAll("/", "_").slice(0, 43);
      await read(request, said, MOST);
      let a = ask(room, said);
      if (a.need) a = await this.state.storage.transaction(async kept => {
        said.stored = {}; for (const key of a.need) said.stored[key] = await kept.get(key);
        const b = ask(room, said);
        for (const [key, value] of b.puts ?? []) await kept.put(key, value);
        return b;
      });
      return given(a);
    }
  }

  async function fetch(request, env) {
    const url = new URL(request.url), front = e => e.broker_front, said = {
      enabled: env.EXPERIMENTAL_ENABLED === "true", links: env.GIFT_APP_ASSOCIATIONS, digest: env.OWNER_SECRET_DIGEST_HEX, secret: env.SIGNING_SECRET,
      method: request.method, path: url.pathname, origin: url.origin, extra: !!(url.search || url.username || url.password),
      from: header(request, "origin"), asks: header(request, "access-control-request-method"), auth: header(request, "authorization"), length: header(request, "content-length"),
    };
    for (let a = ask(front, said); ; a = ask(front, said)) {
      if (a.read) { await read(request, said, a.read); continue; }
      if (!a.pass) return given(a);
      const { room, path, named, body, again } = a.pass;
      const answer = await env.ROOMS.get(env.ROOMS.idFromName(room)).fetch(new Request(`https://internal${path}`, { method: "POST", headers: named ? { "x-room": room } : {}, body: body ? said.body : undefined }));
      if (again && answer.status === 204) { said.counted = true; continue; }
      if (!a.head.length) return answer;
      const headers = new Headers(answer.headers); for (const [name, value] of a.head) headers.set(name, value);
      return new Response(answer.body, { status: answer.status, headers });
    }
  }
  return { default: { fetch }, SecureRoom };
}
