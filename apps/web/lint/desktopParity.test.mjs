import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { audit, inventory } from "./desktopParity.mjs";

test("new modules and new operations in existing modules require review", t => {
  const dir = mkdtempSync(join(tmpdir(), "parity-"));
  t.after(() => rmSync(dir, { recursive: true }));
  writeFileSync(join(dir, "api.ts"), "export type User = {}; export function login() {}");
  writeFileSync(join(dir, "Shelf.tsx"), "export default () => <main/>");
  const areas = [{ area: "Sign in", web: [...inventory(dir)], tests: ["tests::login"] }];
  const log = "test tests::login ... ok\n";
  assert.deepEqual(audit(inventory(dir), areas, log).errors, []);
  writeFileSync(join(dir, "api.ts"), "export function login() {} export const rate = () => 1");
  writeFileSync(join(dir, "Shelf.tsx"), "export default () => <main/>; export { Stars } from './Stars'");
  writeFileSync(join(dir, "ratings.ts"), "// export function fake() {}");
  const { errors } = audit(inventory(dir), areas, log);
  assert.equal(errors.length, 3);
  for (const key of ["api.ts#rate", "Shelf.tsx#Stars", "ratings.ts"]) {
    assert.ok(errors.some(message => message.includes(key)));
  }
});

test("missing or ignored native tests cannot satisfy parity", () => {
  const area = { area: "Play", web: ["Player.tsx"], tests: ["tests::play"] };
  const entries = new Set(area.web);
  for (const log of ["", "test tests::play ... ignored", "test tests::play_more ... ok"]) {
    assert.equal(audit(entries, [area], log).errors.length, 1);
  }
  const gap = { area: "Play", web: area.web, gap: "Implement controls" };
  assert.deepEqual(audit(entries, [gap], "").gaps, ["Play — Implement controls"]);
  assert.equal(audit(entries, [gap, gap], "").errors.length, 1);
  assert.equal(audit(new Set(), [gap], "").errors.length, 1);
  assert.equal(audit(entries, [{ ...gap, gap: " " }], "").errors.length, 1);
});

test("edits inside existing screens still flag the affected area for review", () => {
  const entries = new Set(["Player.tsx", "Settings.tsx"]);
  const areas = [...entries].map(file => ({ area: file.split(".")[0], web: [file], tests: ["tests::app"] }));
  const result = audit(entries, areas, "test tests::app ... ok", new Set(["Player.tsx"]));
  assert.deepEqual(result.errors, []);
  assert.deepEqual(result.review, ["Player — Player.tsx"]);
});

test("manual checks cannot replace native coverage or conceal known gaps", () => {
  const area = { area: "Media", web: ["Media.tsx"], manualCheck: "Use a Bluetooth headset" };
  const entries = new Set(area.web);
  assert.equal(audit(entries, [area], "").errors.length, 1);
  const partial = { ...area, tests: ["tests::media"], gap: "Handle disconnection" };
  const result = audit(entries, [partial], "test tests::media ... ok");
  assert.deepEqual(result.errors, []);
  assert.deepEqual(result.gaps, ["Media — Handle disconnection"]);
  assert.deepEqual(result.manual, ["Media — Use a Bluetooth headset"]);
});
