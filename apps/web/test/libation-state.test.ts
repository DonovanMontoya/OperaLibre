import assert from "node:assert/strict";
import test from "node:test";

import { canCheckAudible, isLibationAdding, localLibationCatalogIds } from "../src/libationState.ts";
import type { LibationAccount, LibationStatus } from "../src/types.ts";

test("a deliberately removed completed title returns to Download instead of Adding", () => {
  assert.equal(
    isLibationAdding({
      isLocal: false,
      confirmationPending: false,
      confirmationFailed: false
    }),
    false
  );
});

test("Adding is limited to a new completion awaiting local confirmation", () => {
  assert.equal(
    isLibationAdding({
      isLocal: false,
      confirmationPending: true,
      confirmationFailed: false
    }),
    true
  );
  assert.equal(
    isLibationAdding({
      isLocal: false,
      confirmationPending: true,
      confirmationFailed: true
    }),
    false
  );
});

const signedIn = { id: "a", authenticated: true, connectionState: "connected" } as LibationAccount;
const status = (overrides: Partial<LibationStatus> = {}) => ({
  enabled: true,
  accounts: [signedIn],
  pendingLogin: null,
  ...overrides
}) as LibationStatus;

test("refreshing Get books checks Audible when a signed-in account can", () => {
  assert.equal(canCheckAudible(status(), false), true);
  assert.equal(canCheckAudible(status({ accounts: [{ ...signedIn, authenticated: false }, signedIn] }), false), true);
});

test("refreshing Get books only rereads the list when Audible cannot be checked", () => {
  assert.equal(canCheckAudible(null, false), false);
  assert.equal(canCheckAudible(status({ enabled: false }), false), false);
  assert.equal(canCheckAudible(status(), true), false, "a check is already running");
  assert.equal(canCheckAudible(status({ accounts: [] }), false), false);
  assert.equal(canCheckAudible(status({ accounts: [{ ...signedIn, authenticated: false }] }), false), false);
  assert.equal(canCheckAudible(status({ pendingLogin: { sessionId: "s", profileId: "a", loginUrl: "", expiresAt: 0 } }), false), false);
  assert.equal(canCheckAudible(status({ accounts: [signedIn, { ...signedIn, id: "b", connectionState: "signing_in" }] }), false), false);
});


test("native readers can refresh Audible with redacted account details", () => {
  const reader = status({ accounts: [], authenticated: true });
  assert.equal(canCheckAudible(reader, false), true);
  assert.equal(canCheckAudible(reader, true), false);
  assert.equal(canCheckAudible({ ...reader, enabled: false }, false), false);
  assert.equal(canCheckAudible({ ...reader, authenticated: false }, false), false);
});

const book = (catalogId: string, localBookId: string | null = null) => ({ catalogId, localBookId });

test("confirmations require a local copy for the exact account and catalog ID", () => {
  const ids = ["first:A", "second:A", "first:B", "first:C", "missing", "second:D", "third:D", "third:Y"];
  const pending = new Set(ids);
  const books = [
    book("second:A", "local-a"),
    book("first:a", "case-mismatch"),
    book("first:B", ""),
    book("first:C", null),
    book("other:D", "unrequested")
  ];
  assert.deepEqual(localLibationCatalogIds(books, pending), new Set(["second:A"]));
  assert.deepEqual([...pending], ids);
});

test("one local duplicate confirms the ID in either order, even with just one pending download", () => {
  const books = [book("first:A"), book("first:A", "local-a"), book("first:B")];
  const many = new Set(["first:A", "first:B", "first:C", "first:D", "first:E", "first:F", "first:G", "first:H"]);
  for (const pending of [new Set(["first:A"]), many]) {
    assert.deepEqual(localLibationCatalogIds(books, pending), new Set(["first:A"]));
    assert.deepEqual(localLibationCatalogIds([...books].reverse(), pending), new Set(["first:A"]));
  }
});

test("skip empty checks, stop on a single hit, and scan the catalog at most once for bulk downloads", () => {
  let reads = 0;
  const rows = Array.from({ length: 12 }, (_, i) => book(`first:${i}`, `local-${i}`));
  const books = new Proxy(rows, {
    get(target, key, receiver) {
      if (typeof key === "string" && /^\d+$/.test(key)) reads++;
      return Reflect.get(target, key, receiver);
    }
  });
  assert.deepEqual(localLibationCatalogIds(books, new Set()), new Set());
  assert.equal(reads, 0);
  assert.deepEqual(localLibationCatalogIds(books, new Set(["first:0"])), new Set(["first:0"]));
  assert.equal(reads, 1);
  reads = 0;
  const batch = new Set(rows.slice(0, 8).map((row) => row.catalogId));
  assert.deepEqual(localLibationCatalogIds(books, batch), batch);
  assert.equal(reads, batch.size);
  reads = 0;
  assert.deepEqual(localLibationCatalogIds(books, new Set([...batch, "absent"])), batch);
  assert.equal(reads, rows.length);
});
