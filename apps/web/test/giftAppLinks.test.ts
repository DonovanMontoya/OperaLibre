import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { directGiftUrl, GIFT_APP_ORIGIN, createExperimentalGiftLink, parseGiftAssociatedOrigins, parseNativeGiftUrl, parsePastedGiftUrl, parseExperimentalGiftFragment, watchNativeGiftLinks, type NativeGiftApp } from "../src/giftAppLinks.ts";

const fragment = `gift=${"a".repeat(64)}&broker=${encodeURIComponent("https://owner.example")}&key=${"b".repeat(43)}&signing=${"c".repeat(43)}`;
const domains = ["https://owner.example"];
const uri = `https://owner.example/gift#${fragment}`;
const custom = `operalibre://gift#${fragment}`;

test("the gift host preserves the exact private fragment and matches the iOS association", async () => {
  const original = uri.replace("gift=", "g%69ft=") + "&id=gift____________";
  const direct = directGiftUrl(original);
  assert.equal(direct, original.replace("owner.example/", "gift.operalibre.com/"));
  assert.deepEqual(parseNativeGiftUrl(direct, [GIFT_APP_ORIGIN])?.link, parsePastedGiftUrl(original)?.link);
  for (const other of [custom, uri + "&unknown=value", uri.replace("owner.example/", "custom.example/"), uri.replace("#", "?x=1#")]) {
    assert.equal(directGiftUrl(other), other);
  }
  const entitlement = await readFile(new URL("../ios/App/App/App.entitlements", import.meta.url), "utf8");
  assert.ok(entitlement.includes(`<string>applinks:${new URL(direct).host}</string>`));
  const association = JSON.parse(await readFile(new URL("../../../gift-links/public/.well-known/apple-app-site-association", import.meta.url), "utf8"));
  assert.deepEqual(association.applinks.details, [{
    appIDs: ["WS7DWR8G56.com.donovanmontoya.operalibre"], components: [{ "/": "/gift" }],
  }]);
});

test("HTTPS native routing requires an explicit exact build domain without changing gift authority", () => {
  const domains = parseGiftAssociatedOrigins('["https://gifts.owner.example"]');
  const https = `https://gifts.owner.example/gift#${fragment}`;
  assert.equal(parseNativeGiftUrl(https), null);
  assert.equal(parsePastedGiftUrl(https)?.originalUrl, https);
  assert.equal(parsePastedGiftUrl(custom), null);
  const gift = parseNativeGiftUrl(https, domains)!;
  assert.equal(gift.originalUrl, https); assert.equal(gift.link.broker, "https://owner.example");
  assert.equal(parseNativeGiftUrl(custom, domains), null);
  assert.equal(parseNativeGiftUrl(uri, domains), null);
  for (const value of [https.replace("/gift#", "/%67ift#"), https.replace("/gift#", "/gift?private=x#"), https.replace("gifts.owner", "other.owner"), https.replace("https:", "http:"), https.replace("gifts.owner.example", "user:secret@gifts.owner.example"), https.replace("gifts.owner.example", "gifts.owner.example:443"), https.replace("/gift#", "/other/../gift#"), https + "\n"]) assert.equal(parseNativeGiftUrl(value, domains), null);
  for (const raw of ["not json", '["https://*.example"]', '["https://owner.example/"]', '["http://owner.example"]', '["https://127.0.0.1"]', '["https://localhost"]', '["https://owner.example:8443"]', '["https://owner.example","https://owner.example"]', "x".repeat(2049)]) assert.deepEqual(parseGiftAssociatedOrigins(raw), []);
});

test("decoded fields require exact alphabets, including encoded final line terminators", () => {
  const base = new URLSearchParams(`${fragment}&id=gift____________`);
  for (const field of ["gift", "id", "key", "signing"] as const) {
    for (const suffix of ["\n", "\r", "\r\n", "\u2028", "\u2029", "\0", "\t", " ", "\u007f"]) {
      const params = new URLSearchParams(base);
      params.set(field, params.get(field)! + suffix);
      assert.equal(parseExperimentalGiftFragment(params.toString()), null, `${field}: ${JSON.stringify(suffix)}`);
      assert.equal(parseNativeGiftUrl(`https://owner.example/gift#${params}`, domains), null);
    }
  }
  for (const suffix of ["\n", "\r", "\r\n", "\t", " "]) {
    const params = new URLSearchParams(base);
    params.set("broker", `https://owner.example${suffix}`);
    assert.equal(parseExperimentalGiftFragment(params.toString()), null);
  }
  const empty = new URLSearchParams(base);
  empty.set("key", ""); empty.set("signing", "");
  assert.equal(parseExperimentalGiftFragment(empty.toString()), null);
  // Legacy omission is different from explicitly malformed/empty key fields.
  empty.delete("key"); empty.delete("signing");
  assert.notEqual(parseExperimentalGiftFragment(empty.toString()), null);
  const escaped = `${fragment.replace("gift=", "g%69ft=")}&id=%67ift____________`;
  assert.equal(parseNativeGiftUrl(`https://owner.example/gift#${escaped}`, domains)?.originalUrl, `https://owner.example/gift#${escaped}`);
  assert.equal(parseExperimentalGiftFragment(escaped)?.giftId, "gift____________");
});

test("optional opaque gift ID survives HTTPS/native links without recovery secrets; legacy links remain valid", () => {
  const legacy = parseExperimentalGiftFragment(fragment)!;
  assert.equal(legacy.giftId, undefined);
  for (const giftId of ["gift____________", "a".repeat(128)]) {
    const link = { ...legacy, giftId };
    const https = createExperimentalGiftLink("https://owner.example", link);
    assert.equal(new URL(https).search, "");
    assert.deepEqual(parseExperimentalGiftFragment(new URL(https).hash), link);
    assert.equal(parseNativeGiftUrl(https, domains)?.link.giftId, giftId);
    // A runtime caller cannot accidentally serialize private recovery state.
    const withPrivateContext = { ...link, recoverySecret: "MUST_STAY_PRIVATE", currentClaim: "ALSO_PRIVATE" };
    const safe = createExperimentalGiftLink("https://owner.example", withPrivateContext);
    assert.equal(safe.includes("MUST_STAY_PRIVATE"), false);
    assert.equal(safe.includes("ALSO_PRIVATE"), false);
  }
  assert.equal(parseExperimentalGiftFragment(new URL(createExperimentalGiftLink("https://owner.example", legacy)).hash)?.giftId, undefined);
  for (const id of ["", "a".repeat(15), "a".repeat(129), "invalid/id________", "../gift___________", "gift with spaces_", "gift___________=", "gift___________\n"]) {
    assert.equal(parseExperimentalGiftFragment(`${fragment}&id=${encodeURIComponent(id)}`), null);
    assert.equal(parseNativeGiftUrl(`${uri}&id=${encodeURIComponent(id)}`, domains), null);
    assert.throws(() => createExperimentalGiftLink("https://owner.example", { ...legacy, giftId: id }));
  }
  assert.equal(parseExperimentalGiftFragment(`${fragment}&id=gift____________&id=gift____________`), null);
  assert.equal(parseNativeGiftUrl(uri.replace("gift#", "gift?id=gift____________#"), domains), null);
});

test("native gifts accept only the exact registered authority and preserve private URL", () => {
  const gift = parseNativeGiftUrl(uri, domains);
  assert.equal(gift?.originalUrl, uri);
  assert.equal(gift?.link.broker, "https://owner.example");
  assert.equal(gift?.link.token, "a".repeat(64));
  assert.equal(gift?.link.previewKey, "b".repeat(43));
  for (const candidate of [
    custom, uri.replace("https:", "http:"), uri.replace("gift#", "gift/#"), uri.replace("gift#", "gift/../#"), uri.replace("owner.example", "owner.example:443"), uri.replace("owner.example", "user:password@owner.example"), uri.replace("gift#", "gift?login=SECRET#"), uri.replace("gift#", "other#"), uri.replace("gift#", "GIFT#"), uri.replace("https:", "HTTPS:"), uri.replace("//owner", "///owner"),
    `${uri}&redirect=javascript:alert(1)`, `${uri}&gift=${"d".repeat(32)}`, `${uri}&key=${"d".repeat(43)}`, `${uri}&server=https://other.example`, `${uri}&token=auth`, `${uri}%zz`, `${uri}\n`, `${uri}?token=auth`, uri.replace("signing=", "missing="), uri.replace("https%3A%2F%2Fowner.example", "http%3A%2F%2Fowner.example"), `https://owner.example/gift#gift=${"a".repeat(9000)}`,
  ]) {
    assert.equal(parseNativeGiftUrl(candidate, domains), null);
    assert.equal(parsePastedGiftUrl(candidate), null);
  }
  assert.equal(parseExperimentalGiftFragment(`#${fragment}`)?.token, gift?.link.token);
});

function fixture(launch = uri) {
  let deliver: ((event: { url: string }) => void) | undefined;
  let resolveLaunch!: (value: { url: string } | undefined) => void;
  let removed = 0;
  const launchPromise = new Promise<{ url: string } | undefined>(resolve => { resolveLaunch = resolve; });
  const app: NativeGiftApp = {
    async addListener(event, listener) { assert.equal(event, "appUrlOpen"); deliver = listener; return { async remove() { removed++; } }; },
    async getLaunchUrl() { return launchPromise; },
  };
  return { app, send: (url: string) => deliver?.({ url }), finish: () => resolveLaunch({ url: launch }), removed: () => removed };
}

test("cold gift lookup precedes fallback; newer valid warm event wins over stale launch", async () => {
  const f = fixture();
  const received: string[] = []; let ready = 0;
  const stop = watchNativeGiftLinks(f.app, gift => received.push(gift.originalUrl), () => ready++, domains);
  await Promise.resolve();
  assert.equal(ready, 0);
  const newer = uri.replace("gift=", "gift=d");
  f.send("https://attacker.example/?server=evil");
  f.send(newer);
  f.finish();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(received, [newer]);
  assert.equal(ready, 1);
  stop();
  f.send(uri);
  assert.deepEqual(received, [newer]);
  assert.equal(f.removed(), 1);
});

test("cold launch is validated and cleanup suppresses late pending events", async () => {
  const f = fixture();
  const received: string[] = []; let ready = 0;
  const stop = watchNativeGiftLinks(f.app, gift => received.push(gift.originalUrl), () => ready++, domains);
  await Promise.resolve(); f.finish();
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual(received, [uri]); assert.equal(ready, 1); stop();
  let remove = 0; let register!: (handle: { remove(): Promise<void> }) => void;
  const pending: NativeGiftApp = { addListener: () => new Promise(resolve => { register = resolve; }), async getLaunchUrl() { throw new Error("should not run after cleanup"); } };
  const cancel = watchNativeGiftLinks(pending, () => assert.fail("late gift"), () => assert.fail("late readiness"));
  cancel(); register({ async remove() { remove++; } });
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(remove, 1);
});

test("unsupported native lookup fails to normal app without logging private URL", async () => {
  let ready = 0;
  const app: NativeGiftApp = { async addListener() { throw new Error("plugin unavailable"); }, async getLaunchUrl() { return { url: uri }; } };
  watchNativeGiftLinks(app, () => assert.fail("no gift"), () => ready++);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(ready, 1);
});

test("stock builds register the form shortcut without wildcard HTTPS associations", async () => {
  const manifest = await readFile(new URL("../android/app/src/main/AndroidManifest.xml", import.meta.url), "utf8");
  assert.match(manifest, /android:scheme="operalibre" android:host="open-gift"/);
  assert.doesNotMatch(manifest, /android:host="gift"/);
  assert.doesNotMatch(manifest, /android:autoVerify|android:scheme="https"/);
  const plist = await readFile(new URL("../ios/App/App/Info.plist", import.meta.url), "utf8");
  assert.doesNotMatch(plist, /com\.operalibre\.mobile\.gift/);
  assert.match(plist, /<key>CFBundleURLSchemes<\/key>\s*<array><string>operalibre<\/string><\/array>/);
});
