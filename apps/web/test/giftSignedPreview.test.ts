import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { verifyEncryptedGiftPreview } from "../src/giftSignedPreview.ts";

function b64(bytes: ArrayBuffer | Uint8Array) { return Buffer.from(bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes)).toString("base64url"); }
const record = { version: 1, giftId: "gift____________", room: "room____________", expiresAt: 200, archiveSize: 22, archiveSha256: "a".repeat(64), sender: "Alex", title: "A book", author: "A writer", summary: "A summary", message: "Private note", assets: [{ name: "book.epub", kind: "ebook", size: 12, sha256: "b".repeat(64) }] };
async function envelope(value: unknown, badSignature = false) {
  const signing = await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
  const encryption = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, true, ["encrypt", "decrypt"]);
  const payload = new TextEncoder().encode(JSON.stringify(value));
  const signature = new Uint8Array(await crypto.subtle.sign("Ed25519", signing.privateKey, payload));
  if (badSignature) signature[0] ^= 1;
  const plain = new TextEncoder().encode(JSON.stringify({ payload: b64(payload), signature: b64(signature) }));
  const nonce = crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await crypto.subtle.encrypt({ name: "AES-GCM", iv: nonce, additionalData: new TextEncoder().encode("operalibre-gift-preview-v1") }, encryption, plain);
  return { envelope: { nonce: b64(nonce), ciphertext: b64(ciphertext) }, key: b64(await crypto.subtle.exportKey("raw", encryption)), publicKey: b64(await crypto.subtle.exportKey("raw", signing.publicKey)) };
}

test("an audiobook without cover art gets a square gift placeholder", async () => {
  const input = await envelope({ ...record, assets: [{ ...record.assets[0], kind: "audio", name: "book.m4b" }] });
  const verified = await verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 100);
  assert.equal(verified.preview.coverRatio, 1);
});

test("decrypts and authenticates selected preview without transferring content", async () => {
  const input = await envelope(record);
  const verified = await verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 100);
  assert.equal(verified.preview.message, "Private note");
  assert.equal(verified.assets[0].sha256, "b".repeat(64));
  assert.equal(verified.transfer.sha256, "a".repeat(64));
  assert.equal(verified.transfer.room, record.room);
  assert.deepEqual(verified.preview.formats, ["EPUB"]);
  assert.equal(verified.preview.coverRatio, 2 / 3);
  assert.equal(verified.preview.sizeBytes, record.archiveSize, "show actual transfer size including archive overhead");
});

test("rejects modified ciphertext, invalid signature and expired selection", async () => {
  const input = await envelope(record);
  const bytes = Buffer.from(input.envelope.ciphertext, "base64url"); bytes[0] ^= 1;
  await assert.rejects(verifyEncryptedGiftPreview({ ...input.envelope, ciphertext: bytes.toString("base64url") }, input.key, input.publicKey, 100));
  const forged = await envelope(record, true);
  await assert.rejects(verifyEncryptedGiftPreview(forged.envelope, forged.key, forged.publicKey, 100));
  await assert.rejects(verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 200));
});

test("preview message limits count Unicode code points consistently with sender selection", async () => {
  const valid = await envelope({ ...record, message: "🎁".repeat(1000) });
  const verified = await verifyEncryptedGiftPreview(valid.envelope, valid.key, valid.publicKey, 100);
  assert.equal(Array.from(verified.preview.message!).length, 1000);
  const invalid = await envelope({ ...record, message: "🎁".repeat(1001) });
  await assert.rejects(verifyEncryptedGiftPreview(invalid.envelope, invalid.key, invalid.publicKey, 100));
});

test("rejects unselected paths and alignment without matching audio", async () => {
  for (const assets of [
    [{ ...record.assets[0], name: "../book.epub" }],
    [...record.assets, { name: "map.json", kind: "alignment", size: 4, sha256: "c".repeat(64) }]
  ]) {
    const input = await envelope({ ...record, assets });
    await assert.rejects(verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 100));
  }
});

test("full indexing metadata stays post-accept and aligned gifts require its bounded selected receipt", async () => {
  const audio = { name: "one.wav", kind: "audio", size: 10, sha256: "c".repeat(64) };
  const alignment = { name: "alignment.sync.json", kind: "alignment", size: 20, sha256: "d".repeat(64) };
  const metadata = { name: "metadata.json", kind: "metadata", size: 100, sha256: "e".repeat(64) };
  for (const value of [
    { ...record, assets: [...record.assets, audio, alignment] },
    { ...record, assets: [...record.assets, { ...metadata, size: 256 * 1024 + 1 }] },
    { ...record, metadata: { title: record.title, author: record.author, description: record.summary, version: 1, tracks: [] } },
    { ...record, metadata: { title: record.title, author: record.author, description: record.summary, progress: { positionSeconds: 0 } } },
  ]) {
    const input = await envelope(value);
    await assert.rejects(verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 100));
  }
  const input = await envelope({ ...record, assets: [...record.assets, audio, alignment, metadata] });
  const verified = await verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 100);
  assert.deepEqual(verified.metadata, { title: record.title, author: record.author, description: record.summary });
  assert.ok(verified.preview.formats.includes("Read-along"));
});

test("only authenticated per-invitation ICE reaches the recipient peer configuration", async () => {
  const connectivity = { giftId: record.giftId, expiresAt: record.expiresAt, iceTransportPolicy: "relay", iceServers: [{ urls: ["turn:relay.example:3478?transport=udp"], username: `${record.expiresAt}:operalibre:${record.giftId}:recipient:nonce`, credential: "A".repeat(27) + "=" }] };
  const input = await envelope({ ...record, connectivity });
  const verified = await verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 100);
  assert.deepEqual(verified.connectivity, { iceTransportPolicy: "relay", iceServers: connectivity.iceServers });
  for (const changed of [{ ...connectivity, expiresAt: 201 }, { ...connectivity, giftId: "other___________" }, { ...connectivity, providerToken: "owner-secret" }]) {
    const invalid = await envelope({ ...record, connectivity: changed });
    await assert.rejects(verifyEncryptedGiftPreview(invalid.envelope, invalid.key, invalid.publicKey, 100));
  }
});

test("a signed Cloudflare gift keeps STUN and adds the provider's UDP and TLS relay addresses", async () => {
  const connectivity = { giftId: record.giftId, expiresAt: record.expiresAt, iceTransportPolicy: "all", iceServers: [{ urls: ["stun:example.org"] }] };
  const credentials = { username: "temporary-user", credential: "temporary-password" };
  const verify = async (cloudflareTurn: unknown) => {
    const input = await envelope({ ...record, connectivity, cloudflareTurn });
    return verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 100);
  };
  const verified = await verify(credentials);
  assert.deepEqual(verified.connectivity, {
    iceTransportPolicy: "all",
    iceServers: [...connectivity.iceServers, { ...credentials, urls: ["turn:turn.cloudflare.com:3478?transport=udp", "turns:turn.cloudflare.com:443?transport=tcp"] }],
  });
  for (const invalid of [null, {}, { ...credentials, urls: ["turns:other.example"] }, { ...credentials, credential: "" }]) {
    await assert.rejects(verify(invalid), /Invalid gift relay credentials/);
  }
});

test("accepts the Rust server's encrypted and signed envelope", { skip: !process.env.OPERALIBRE_PREVIEW_FIXTURE_PATH }, async () => {
  const fixture = JSON.parse(readFileSync(process.env.OPERALIBRE_PREVIEW_FIXTURE_PATH!, "utf8"));
  const verified = await verifyEncryptedGiftPreview(fixture.envelope, fixture.key, fixture.publicKey, 100);
  assert.equal(verified.preview.message, "Private note");
  assert.equal(verified.assets[0].name, "book.epub");
});

test("a Rust thumbnail is usable only when its cover is selected in the authenticated preview", { skip: !process.env.OPERALIBRE_COVER_PREVIEW_FIXTURE }, async () => {
  const cover = JSON.parse(readFileSync(process.env.OPERALIBRE_COVER_PREVIEW_FIXTURE!, "utf8"));
  const input = await envelope({ ...record, assets: [...record.assets, { name: "cover.jpg", kind: "cover", size: 123, sha256: "c".repeat(64) }], cover });
  const verified = await verifyEncryptedGiftPreview(input.envelope, input.key, input.publicKey, 100);
  assert.ok(verified.preview.coverUrl?.startsWith("data:image/jpeg;base64,"));
  const unselected = await envelope({ ...record, cover });
  await assert.rejects(verifyEncryptedGiftPreview(unselected.envelope, unselected.key, unselected.publicKey, 100), /unselected cover/);
});
