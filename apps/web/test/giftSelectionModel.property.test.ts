import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { defaultGiftSelection, parseGiftInventory, type GiftInventory } from "../src/giftSelectionModel.ts";

const kind = fc.constantFrom("ebook", "cover", "audio", "alignment");
const inventory: fc.Arbitrary<GiftInventory> = fc.record({
  assets: fc.array(fc.record({ kind, available: fc.boolean(), blocked: fc.boolean(), sizeBytes: fc.integer({ min: 0, max: 10_000 }) }), { maxLength: 12 }),
  defaults: fc.array(fc.boolean(), { minLength: 13, maxLength: 13 }),
  maxBytes: fc.integer({ min: 1, max: 50_000 })
}).map(({ assets, defaults, maxBytes }) => {
  const all = [{ id: "metadata", kind: "metadata" as const, fileName: "metadata.json", sizeBytes: 10, available: true },
    ...assets.map((asset, index) => ({ id: `asset-${index}`, kind: asset.kind as GiftInventory["assets"][number]["kind"], fileName: `file-${index}.${asset.kind === "audio" ? "mp3" : asset.kind === "ebook" ? "epub" : asset.kind === "cover" ? "jpg" : "json"}`, sizeBytes: asset.sizeBytes, available: asset.available, ...(asset.blocked ? { disabledReason: "Protected" } : {}) }))];
  return parseGiftInventory({ bookId: "book", title: "A book", maxBytes, assets: all, defaultSelectedAssetIds: all.filter((_, index) => defaults[index]).map(asset => asset.id) }, "book");
});
const shareable = (asset: GiftInventory["assets"][number]) => asset.available && !asset.disabledReason;

// a18f1186: the starting selection is the whole audiobook, whatever the server's own defaults say.
test("the starting selection holds metadata and every shareable audio track, and nothing that cannot be shared", () => {
  check(fc.property(inventory, inv => {
    const selected = new Set(defaultGiftSelection(inv));
    for (const asset of inv.assets) {
      if (asset.kind === "metadata" || (asset.kind === "audio" && shareable(asset))) assert.ok(selected.has(asset.id), `${asset.id} is left out`);
      if (asset.kind !== "metadata" && !shareable(asset)) assert.ok(!selected.has(asset.id), `${asset.id} cannot be shared`);
      if (asset.kind === "alignment") assert.ok(!selected.has(asset.id), "a read-along map is an explicit choice");
    }
    assert.equal(selected.size, defaultGiftSelection(inv).length);
  }));
});
