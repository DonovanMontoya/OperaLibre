import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { CredentialVault, addressKey, reconnectCandidates } from "../src/addressCredentials.ts";

type Address = { scheme: string; host: string; port: number | null; path: string[] };

const segment = fc.stringMatching(/^[A-Za-z][A-Za-z0-9]{0,5}$/);
const address: fc.Arbitrary<Address> = fc.record({
  scheme: fc.constantFrom("http", "https"),
  host: fc.constantFrom("books.example.com", "proxy.example.net", "nas.local", "192.168.1.20"),
  port: fc.option(fc.constantFrom(4920, 8443, 9000), { nil: null }),
  path: fc.array(segment, { maxLength: 2 })
});

/** What makes two addresses the same place: the host ignores case, the path does not. */
function identity({ scheme, host, port, path }: Address) {
  return `${scheme}://${host}${port === null ? "" : `:${port}`}/${path.join("/")}`;
}

function swapCase(value: string) {
  return [...value].map((c) => (c === c.toLowerCase() ? c.toUpperCase() : c.toLowerCase())).join("");
}

/**
 * Distinct addresses, with a sibling differing only in the case of its path
 * for every address that has one: two tenants behind one proxy.
 */
const addressPool = fc.uniqueArray(address, { minLength: 1, maxLength: 4, selector: identity })
  .map((addresses) => {
    const pool = new Map<string, Address>();
    for (const entry of addresses) {
      pool.set(identity(entry), entry);
      if (entry.path.length) {
        const sibling = { ...entry, path: entry.path.map(swapCase) };
        pool.set(identity(sibling), sibling);
      }
    }
    return [...pool.values()];
  });

/** One way a person might type the address. */
function typed({ scheme, host, port, path }: Address, style: { upperHost: boolean; upperScheme: boolean; slashes: number }) {
  return `${style.upperScheme ? scheme.toUpperCase() : scheme}://${style.upperHost ? host.toUpperCase() : host}`
    + `${port === null ? "" : `:${port}`}${path.map((part) => `/${part}`).join("")}${"/".repeat(style.slashes)}`;
}

const style = fc.record({ upperHost: fc.boolean(), upperScheme: fc.boolean(), slashes: fc.integer({ min: 0, max: 2 }) });
const token = fc.option(fc.stringMatching(/^tok-[a-z0-9]{4}$/), { nil: null });
const mediaToken = fc.option(fc.stringMatching(/^media-[a-z0-9]{4}$/), { nil: null });

type Step =
  | { kind: "update"; index: number; style: { upperHost: boolean; upperScheme: boolean; slashes: number }; token: string | null; mediaToken: string | null }
  | { kind: "forget"; index: number; style: { upperHost: boolean; upperScheme: boolean; slashes: number } };

const steps: fc.Arbitrary<Step[]> = fc.array(fc.oneof(
  { weight: 4, arbitrary: fc.record({ kind: fc.constant("update" as const), index: fc.nat(), style, token, mediaToken }) },
  { weight: 1, arbitrary: fc.record({ kind: fc.constant("forget" as const), index: fc.nat(), style }) }
), { maxLength: 12 });

function memoryStorage(initial: Record<string, string> = {}) {
  const values = new Map(Object.entries(initial));
  return {
    values,
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => void values.set(key, value),
    removeItem: (key: string) => void values.delete(key)
  };
}

type SignIn = { token?: string; mediaToken?: string };

function play(vault: CredentialVault, pool: Address[], script: Step[]) {
  const expected = new Map<string, SignIn>();
  for (const step of script) {
    const target = pool[step.index % pool.length];
    const url = typed(target, step.style);
    if (step.kind === "forget") {
      vault.forget(url);
      expected.delete(identity(target));
      continue;
    }
    vault.update(url, { token: step.token, mediaToken: step.mediaToken });
    const next: SignIn = {
      ...(step.token ? { token: step.token } : {}),
      ...(step.mediaToken ? { mediaToken: step.mediaToken } : {})
    };
    if (next.token || next.mediaToken) expected.set(identity(target), next);
    else expected.delete(identity(target));
  }
  return expected;
}

function assertHolds(vault: CredentialVault, pool: Address[], expected: Map<string, SignIn>) {
  for (const entry of pool) {
    const plain = typed(entry, { upperHost: false, upperScheme: false, slashes: 0 });
    assert.deepEqual(vault.get(plain), expected.get(identity(entry)) ?? {}, plain);
  }
}

// 7ce52cdb, 79562a50
test("each address reads back only the sign-in saved at that address, however it is typed", () => {
  check(fc.property(addressPool, steps, (pool, script) => {
    const storage = memoryStorage();
    const vault = new CredentialVault(storage, () => true, () => "");
    const expected = play(vault, pool, script);
    assertHolds(vault, pool, expected);
    // The next launch starts from storage alone.
    assertHolds(new CredentialVault(storage, () => true, () => ""), pool, expected);
  }));
});

// 7ce52cdb
test("an API token that may not be persisted never reaches storage but stays usable for the page", () => {
  check(fc.property(addressPool, steps, (pool, script) => {
    const storage = memoryStorage();
    const vault = new CredentialVault(storage, () => false, () => "");
    const expected = play(vault, pool, script);
    assertHolds(vault, pool, expected);
    for (const value of storage.values.values()) assert.doesNotMatch(value, /tok-/);
  }));
});

// 79562a50
test("sign-ins saved under case-folded keys move over only when no path could have been folded", () => {
  check(fc.property(addressPool, fc.array(style, { minLength: 1, maxLength: 4 }), (pool, styles) => {
    const folded: Record<string, SignIn> = {};
    for (const [index, entry] of pool.entries()) {
      folded[identity(entry).replace(/\/$/, "").toLowerCase()] = { token: `tok-${index}` };
    }
    const vault = new CredentialVault(
      memoryStorage({ "operalibre.credentials": JSON.stringify(folded) }), () => true, () => ""
    );
    for (const [index, entry] of pool.entries()) {
      const url = typed(entry, styles[index % styles.length]);
      if (entry.path.length) assert.deepEqual(vault.get(url), {}, url);
      else assert.ok(vault.has(url), url);
    }
  }));
});

// 7ce52cdb
test("reconnecting only tries other addresses the user has signed in at, each once", () => {
  check(fc.property(
    addressPool, fc.array(fc.tuple(fc.nat(), style), { maxLength: 8 }), fc.array(fc.boolean(), { minLength: 1, maxLength: 8 }),
    (pool, picks, signedIn) => {
      const urls = picks.map(([index, spelling]) => typed(pool[index % pool.length], spelling));
      const hasSignIn = (url: string) => signedIn[pool.findIndex((entry) => addressKey(typed(entry, { upperHost: false, upperScheme: false, slashes: 0 })) === addressKey(url)) % signedIn.length];
      const active = typed(pool[0], { upperHost: false, upperScheme: false, slashes: 0 });
      const [original = active, ...aliases] = urls;
      const candidates = reconnectCandidates(active, original, aliases, hasSignIn);
      const keys = candidates.map(addressKey);
      assert.equal(new Set(keys).size, keys.length);
      assert.ok(!keys.includes(addressKey(active)));
      for (const candidate of candidates) assert.ok(hasSignIn(candidate) && urls.includes(candidate));
      // Nothing eligible is left out.
      for (const url of urls) {
        if (hasSignIn(url) && addressKey(url) !== addressKey(active)) assert.ok(keys.includes(addressKey(url)));
      }
    }
  ));
});
