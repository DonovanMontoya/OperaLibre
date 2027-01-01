import { existsSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { checkout, failed, folder, probe, tools } from "./blood.mjs";
// The formats stay with the originals, so that the tests hold the program's signatures against them.
import { RELEASE_SIGNING_PUBLIC_KEY, envelopeMessage, keyId, signingMessage } from "./original/release_signing.mjs";
export { RELEASE_SIGNING_PUBLIC_KEY, envelopeMessage, keyId, signingMessage };

const trusting = new Map();
function trust(keys) {
  const name = keys.join();
  if (!trusting.has(name)) trusting.set(name, checkout({ "release/update-trust.json": JSON.stringify({ rootKeys: keys, rotations: [] }) }));
  return trusting.get(name);
}
const signing = (args, cwd, seed) => tools(["signing", ...args], { cwd, env: { ...process.env, OPERALIBRE_RELEASE_SIGNING_KEY: seed ?? "" } });

export const readTrust = async () => JSON.parse(readFileSync(new URL("../release/update-trust.json", import.meta.url), "utf8"));
export const isLegacyUpdaterAsset = (name) => probe("is_legacy", name) === "true";
export function privateKeyFromSeed(seed) {
  const [pub, id] = probe("public_key", seed).split("\n");
  if (id !== keyId(pub)) throw new Error(`another key id: ${id}`);
  return { seed, pub, id };
}
export const publicKeyBase64 = (key) => key.pub;
export const signAsset = (key, tag, name, sum) => probe("sign", key.seed, tag, name, sum);
const made = new WeakMap();
export function signEnvelope(key, type, payload) {
  const signature = { keyid: key.id, sig: probe("sign", key.seed, type, payload) };
  made.set(signature, { key, type });
  return signature;
}
// Signs again, with the program that adds to a file.
export function addSignature(envelope, signature) {
  const { key, type } = made.get(signature), here = folder(), file = path.join(here, "envelope.json"), payload = path.join(here, "payload.json");
  const text = envelope.payload === "{}" ? JSON.stringify({ type: "root", version: 2, threshold: 1, keys: [{ keyid: key.id, publicKey: key.pub }] }) : envelope.payload;
  writeFileSync(payload, text);
  if (envelope.signatures.length) writeFileSync(file, JSON.stringify({ ...envelope, payload: text }));
  failed(signing(["sign-envelope", type, payload, file], trust([key.pub]), key.seed));
  const { payload: kept, signatures } = JSON.parse(readFileSync(file, "utf8"));
  if (kept !== text) throw new Error("the payload was changed");
  return { ...envelope, signatures };
}
export function isValidRoot(root) {
  const here = folder(), payload = path.join(here, "root.json"); writeFileSync(payload, JSON.stringify(root));
  const done = signing(["sign-envelope", "root", payload, path.join(here, "out.json")], trust([]), Buffer.alloc(32, 7).toString("base64"));
  if (done.status !== 0 && (!/threshold from 1/.test(done.stderr) || existsSync(path.join(here, "out.json")))) throw new Error(done.stderr);
  return done.status === 0;
}
export async function verifyManifestEnvelope(envelope, rootKeys) {
  const file = path.join(folder(), "manifest.json"); writeFileSync(file, JSON.stringify(envelope));
  const said = failed(signing(["verify-manifest", file], trust(rootKeys ?? (await readTrust()).rootKeys)));
  const manifest = JSON.parse(envelope.payload);
  if (said !== `Verified the ${manifest.version} manifest and its ${manifest.packages.length} packages.\n`) throw new Error(`it said: ${said}`);
  return manifest;
}
export async function signDirectory(directory, tag, key) {
  for (const name of readdirSync(directory)) if (name.endsWith(".sig")) rmSync(path.join(directory, name));
  const said = failed(signing(["sign", directory, tag], trust([key.pub]), key.seed));
  const names = readdirSync(directory).filter((name) => name.endsWith(".sig")).map((name) => name.slice(0, -4)).sort();
  if (said !== `Signed ${names.length} legacy updater packages for ${tag}.\n`) throw new Error(`it said: ${said}`);
  return names;
}
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const done = tools(["signing", ...process.argv.slice(2)]);
  process.stdout.write(done.stdout); process.stderr.write(done.stderr); process.exit(done.status);
}
