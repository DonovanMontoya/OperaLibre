import { MAX_TTL_SECONDS } from "./limits.js";
const MAX_PREVIEW_MESSAGE_BYTES = 180 * 1024;
const encoder = new TextEncoder();
import { issue, consume, ownerAuthorized, readBounded, verifyClaim, signClaim } from "./experimental.js";
import { rotateRole, claimRecipientRecovery, recipientRecoverySuccessor, recipientRecoveryAuthorized, type Transaction, type TransactionalStorage } from "./claims.js";
import { cleanupRoom, reserveRoom, validReservation } from "./reservations.js";
import { giftLandingResponse } from "./gift-landing.js";
import { giftAssociationResponse } from "./app-associations.js";

type DurableObject = { fetch(request: Request): Promise<Response> };
type DurableObjectState = { storage: { get<T>(key: string): Promise<T | undefined>; put(key: string, value: unknown): Promise<void>; transaction<T>(fn: (txn: Transaction) => Promise<T>): Promise<T> } };
type DurableObjectNamespace = { idFromName(name: string): unknown; get(id: unknown): DurableObject };

type Env = { ROOMS: DurableObjectNamespace; OWNER_SECRET_DIGEST_HEX: string; SIGNING_SECRET: string; EXPERIMENTAL_ENABLED?: string; GIFT_APP_ASSOCIATIONS?: string };

function json(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store" } });
}

/** Separate object class: authorization and counters share transactional storage. */
export class SecureRoom implements DurableObject {
  constructor(private state: DurableObjectState, private env: Env) {}
  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (request.method !== "POST") return new Response(null, { status: 405 });
    if (url.pathname === "/rate") {
      const now = Math.floor(Date.now() / 60_000);
      const allowed = await this.state.storage.transaction(async txn => {
        const previous = await txn.get<{ minute: number; count: number }>("rate");
        const count = previous?.minute === now ? previous.count + 1 : 1;
        if (count > 30) return false;
        await txn.put("rate", { minute: now, count });
        return true;
      });
      return new Response(null, { status: allowed ? 204 : 429 });
    }
    if (url.pathname === "/revoke") {
      await this.state.storage.transaction(async txn => {
        await txn.put("revoked", true);
        await txn.put("queue:producer", []);
        await txn.put("queue:recipient", []);
        await txn.put("preview", null);
        await txn.put("recovery:recipient", null);
      });
      return new Response(null, { status: 204 });
    }
    if (url.pathname === "/reserve" || url.pathname === "/cleanup") {
      const text = await readBounded(request, 4096);
      if (text === null) return new Response(null, { status: 413 });
      let body: unknown;
      try { body = JSON.parse(text); } catch { return new Response(null, { status: 400 }); }
      // The owner's connection check sends an empty cleanup. Report the
      // supported lifetime on that response without reserving a room.
      if (!validReservation(body)) return new Response(null, { status: 400, headers: { "x-operalibre-max-gift-seconds": String(MAX_TTL_SECONDS) } });
      const clock = () => Math.floor(Date.now() / 1000);
      const ok = url.pathname === "/reserve" ? await reserveRoom(this.state.storage, body, clock) : await cleanupRoom(this.state.storage, body, clock);
      return new Response(null, { status: ok ? 204 : url.pathname === "/reserve" ? 409 : 403, headers: { "cache-control": "no-store" } });
    }
    if (!["/claim", "/recovery-claim", "/recovery-successor", "/resume", "/session", "/send", "/poll", "/preview-put", "/preview-read"].includes(url.pathname)) return new Response(null, { status: 404 });
    const text = await readBounded(request, url.pathname === "/preview-put" ? MAX_PREVIEW_MESSAGE_BYTES : 8192);
    if (text === null) return new Response(null, { status: 413 });
    let body: { room?: string; payload: string; signature: string; recoverySecret?: string; nextPayload?: string; nextSignature?: string; generation?: number; sequence?: number; kind?: string; message?: string; after?: number; nonce?: string; ciphertext?: string; expiresAt?: number };
    try { body = JSON.parse(text); } catch { return new Response(null, { status: 400 }); }
    const room = request.headers.get("x-room") ?? body?.room;
    if (!body || typeof body !== "object" || Array.isArray(body) || typeof room !== "string") return new Response(null, { status: 400 });
    const now = Math.floor(Date.now() / 1000);
    if (url.pathname === "/preview-put") {
      if (typeof body.nonce !== "string" || !/^[A-Za-z0-9_-]{16}$/.test(body.nonce) || typeof body.ciphertext !== "string" || !/^[A-Za-z0-9_-]{22,174784}$/.test(body.ciphertext) || !Number.isSafeInteger(body.expiresAt) || body.expiresAt! <= now || body.expiresAt! > now + MAX_TTL_SECONDS) return new Response(null, { status: 400 });
      return this.state.storage.transaction(async txn => {
        const [revoked, existing] = await Promise.all([txn.get("revoked"), txn.get("preview")]);
        if (revoked || existing) return new Response(null, { status: 409 });
        await txn.put("preview", { nonce: body.nonce, ciphertext: body.ciphertext, expiresAt: body.expiresAt });
        return new Response(null, { status: 204 });
      });
    }
    if (typeof body.payload !== "string" || typeof body.signature !== "string") return new Response(null, { status: 400 });
    if (url.pathname === "/claim") {
      const ok = await consume(this.state.storage as TransactionalStorage, room, body.payload, body.signature, this.env.SIGNING_SECRET, now);
      return new Response(null, { status: ok ? 204 : 403 });
    }
    const claim = await verifyClaim(room, body.payload, body.signature, this.env.SIGNING_SECRET, now);
    if (!claim) return new Response(null, { status: 403 });
    if (url.pathname === "/recovery-claim" || url.pathname === "/recovery-successor") {
      const clock = () => Math.floor(Date.now() / 1000);
      if (url.pathname === "/recovery-claim") {
        const ok = await claimRecipientRecovery(this.state.storage, room, claim, body.recoverySecret!, clock);
        return new Response(null, { status: ok ? 204 : 403, headers: { "cache-control": "no-store" } });
      }
      const next = await recipientRecoverySuccessor(this.state.storage, room, claim, body.recoverySecret!, next => signClaim(next, this.env.SIGNING_SECRET), clock);
      return next ? json(next) : new Response(null, { status: 403 });
    }
    if (url.pathname === "/resume") {
      if (typeof body.nextPayload !== "string" || typeof body.nextSignature !== "string" || !Number.isSafeInteger(body.generation) || body.generation! < 0 || body.generation! >= Number.MAX_SAFE_INTEGER) return new Response(null, { status: 400 });
      const next = await verifyClaim(room, body.nextPayload, body.nextSignature, this.env.SIGNING_SECRET, now);
      if (!next) return new Response(null, { status: 403 });
      const ok = await rotateRole(this.state.storage, room, claim, next, body.generation!, () => Math.floor(Date.now() / 1000), body.recoverySecret);
      return new Response(null, { status: ok ? 204 : 403, headers: { "cache-control": "no-store", ...(ok ? { "x-signaling-generation": String(body.generation! + 1) } : {}) } });
    }
    if (url.pathname === "/preview-read") {
      if (claim.role !== "recipient") return new Response(null, { status: 403 });
      return this.state.storage.transaction(async txn => {
        const [revoked, recoveryAuthorized, preview, member] = await Promise.all([
          txn.get("revoked"),
          recipientRecoveryAuthorized(txn, claim, body.recoverySecret, () => Math.floor(Date.now() / 1000)),
          txn.get<{ nonce: string; ciphertext: string; expiresAt: number }>("preview"),
          txn.get<{ nonce: string }>("claim:recipient"),
        ]);
        if (revoked || !recoveryAuthorized) return new Response(null, { status: 403 });
        if (!preview || preview.expiresAt !== claim.expiresAt || preview.expiresAt <= now) return new Response(null, { status: 404 });
        if (member && member.nonce !== claim.nonce) return new Response(null, { status: 403 });
        return Response.json({ nonce: preview.nonce, ciphertext: preview.ciphertext }, { headers: { "cache-control": "no-store" } });
      });
    }
    if (body.generation !== undefined && (!Number.isSafeInteger(body.generation) || body.generation < 0)) return new Response(null, { status: 400 });
    if (url.pathname === "/send" && (!Number.isSafeInteger(body.sequence) || body.sequence! < 1 || body.sequence! > 32 || typeof body.message !== "string" || encoder.encode(body.message).length > 7168 || !["ready", "offer", "answer", "ice"].includes(body.kind ?? "") || (body.kind === "offer" && (claim.role !== "producer" || body.sequence !== 1)) || (body.kind === "ready" && (claim.role !== "recipient" || body.sequence !== 1)) || (body.kind === "answer" && (claim.role !== "recipient" || body.sequence !== 2)) || (body.kind === "ice" && body.sequence! < (claim.role === "producer" ? 2 : 3)))) return new Response(null, { status: 400 });
    if (url.pathname === "/poll" && (!Number.isSafeInteger(body.after) || body.after! < 0 || body.after! > 32)) return new Response(null, { status: 400 });
    return this.state.storage.transaction(async txn => {
      const queueKey = url.pathname === "/send"
        ? `queue:${claim.role}`
        : url.pathname === "/poll"
          ? `queue:${claim.role === "producer" ? "recipient" : "producer"}`
          : null;
      const [revoked, recoveryAuthorized, member, generation, queue] = await Promise.all([
        txn.get("revoked"),
        recipientRecoveryAuthorized(txn, claim, body.recoverySecret, () => Math.floor(Date.now() / 1000)),
        txn.get<{ nonce: string; expiresAt: number }>(`claim:${claim.role}`),
        txn.get<number>("generation"),
        queueKey ? txn.get<Array<{ sequence: number; kind: string; message: string }>>(queueKey) : Promise.resolve(undefined),
      ]);
      if (revoked || !recoveryAuthorized) return new Response(null, { status: 403 });
      if (!member || member.nonce !== claim.nonce || member.expiresAt !== claim.expiresAt || member.expiresAt <= Math.floor(Date.now() / 1000)) return new Response(null, { status: 403 });
      const currentGeneration = generation ?? 0;
      if (url.pathname === "/session") {
        return Response.json({ generation: currentGeneration }, { headers: { "cache-control": "no-store" } });
      }
      if (currentGeneration !== (body.generation ?? 0)) return new Response(null, { status: 409 });
      if (url.pathname === "/send") {
        const items = queue ?? [];
        if (body.sequence !== items.length + 1 || items.length >= 32) return new Response(null, { status: 409 });
        items.push({ sequence: body.sequence!, kind: body.kind!, message: body.message! });
        await txn.put(queueKey!, items);
        return new Response(null, { status: 204 });
      }
      const items = queue ?? [];
      return Response.json(items.filter(item => item.sequence > body.after!), { headers: { "cache-control": "no-store" } });
    });
  }
}

async function experimentalRoute(request: Request, env: Env, url: URL): Promise<Response> {
    if (request.method !== "POST") return new Response(null, { status: 405 });
    if (url.pathname === "/issue") return issue(request, env);
    if (url.pathname.startsWith("/revoke/")) {
      if (!await ownerAuthorized(request, env)) return new Response(null, { status: 401 });
      const room = url.pathname.slice("/revoke/".length);
      if (!/^[A-Za-z0-9_-]{16,128}$/.test(room)) return new Response(null, { status: 400 });
      return env.ROOMS.get(env.ROOMS.idFromName(room)).fetch(new Request("https://internal/revoke", { method: "POST" }));
    }
    if (/^\/(reserve|cleanup)\//.test(url.pathname)) {
      if (!await ownerAuthorized(request, env)) return new Response(null, { status: 401 });
      const match = /^\/(reserve|cleanup)\/([A-Za-z0-9_-]{16,128})$/.exec(url.pathname);
      if (!match || match[2] === "issuance-rate") return new Response(null, { status: 400 });
      const text = await readBounded(request, 4096);
      if (text === null) return new Response(null, { status: 413 });
      return env.ROOMS.get(env.ROOMS.idFromName(match[2])).fetch(new Request(`https://internal/${match[1]}`, { method: "POST", body: text }));
    }
    if (/^\/(claim|recovery-claim|recovery-successor|resume|session|send|poll|preview-put|preview-read)\//.test(url.pathname)) {
      const [, action, room] = url.pathname.split("/");
      if (!/^[A-Za-z0-9_-]{16,128}$/.test(room)) return new Response(null, { status: 400 });
      if (action === "preview-put" && !await ownerAuthorized(request, env)) return new Response(null, { status: 401 });
      const text = await readBounded(request, action === "preview-put" ? MAX_PREVIEW_MESSAGE_BYTES : 8192);
      if (text === null) return new Response(null, { status: 413 });
      return env.ROOMS.get(env.ROOMS.idFromName(room)).fetch(new Request(`https://internal/${action}`, { method: "POST", headers: { "x-room": room }, body: text }));
    }
    return new Response(null, { status: 404 });
}

const APP_ORIGINS = new Set(["capacitor://localhost", "http://localhost", "https://localhost", "http://127.0.0.1:49201"]);
export default {
  async fetch(request: Request, env: Env) {
    // This gate stays closed until independent security and native review.
    if (env.EXPERIMENTAL_ENABLED !== "true") return json({ error: "Book sharing broker is not enabled." }, 503);
    const url = new URL(request.url);
    const association = giftAssociationResponse(request, env.GIFT_APP_ASSOCIATIONS, url);
    if (association) return association;
    if (request.method === "GET" && url.pathname === "/gift") return giftLandingResponse();
    const origin = request.headers.get("origin");
    if (origin && !APP_ORIGINS.has(origin)) return new Response(null, { status: 403 });
    if (request.method === "OPTIONS") {
      if (!origin || request.headers.get("access-control-request-method") !== "POST") return new Response(null, { status: 403 });
      return new Response(null, { status: 204, headers: { "access-control-allow-origin": origin, "access-control-allow-methods": "POST", "access-control-allow-headers": "content-type", "vary": "Origin" } });
    }
    const response = await experimentalRoute(request, env, url);
    if (!origin) return response;
    const headers = new Headers(response.headers);
    headers.set("access-control-allow-origin", origin);
    headers.set("access-control-expose-headers", "x-signaling-generation");
    headers.set("vary", "Origin");
    return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
  }
};
