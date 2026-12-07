import assert from "node:assert/strict";
import test from "node:test";
import { checkConfig, checkSuppressions, hiddenProblems, loadAllowlist, loadSources, type AllowEntry } from "../lint/hookDeps.ts";

const hook = (directive: string, deps = "[]") => `
import { useEffect } from "react";
export function Cover({ source, onLoad }: { source: string; onLoad: () => void }) {
  useEffect(() => {
    onLoad();
    ${directive}
  }, ${deps});
  return source;
}
`;
const allowed: AllowEntry = { file: "src/Cover.tsx", anchor: "}, [source]);", reason: "runs once per source" };
const kinds = (text: string, allowlist: AllowEntry[] = [allowed]) =>
  checkSuppressions([{ file: "src/Cover.tsx", text }], allowlist).map((finding) => finding.kind);

test("a new suppression with no allowlist entry fails, naming the file, line and fix", () => {
  const findings = checkSuppressions(
    [{ file: "src/Cover.tsx", text: hook("// eslint-disable-next-line react-hooks/exhaustive-deps -- just this once", "[source]") }],
    []
  );
  assert.equal(findings.length, 1);
  assert.equal(findings[0].kind, "not-allowlisted");
  assert.equal(findings[0].line, 6);
  assert.match(findings[0].message, /add what is missing/);
  assert.match(findings[0].message, /ref or useEffectEvent/);
  assert.match(findings[0].message, /hookDepsAllowlist\.json for a reviewer to approve/);
});

test("an allowlisted suppression with its approved reason passes", () => {
  assert.deepEqual(kinds(hook("// eslint-disable-next-line react-hooks/exhaustive-deps -- runs once per source", "[source]")), []);
});

test("an allowlist entry whose suppression was removed is reported as stale, so the list only shrinks", () => {
  const findings = checkSuppressions([{ file: "src/Cover.tsx", text: hook("", "[source, onLoad]") }], [allowed]);
  assert.deepEqual(findings.map((finding) => [finding.kind, finding.file, finding.anchor]), [["stale", "src/Cover.tsx", "}, [source]);"]]);
});

test("changing an allowlisted hook's dependency array needs the entry reviewed again", () => {
  assert.deepEqual(
    kinds(hook("// eslint-disable-next-line react-hooks/exhaustive-deps -- runs once per source", "[source, extra]")),
    ["not-allowlisted", "stale"]
  );
});

test("the inline reason is required and must be the approved one", () => {
  assert.deepEqual(kinds(hook("// eslint-disable-next-line react-hooks/exhaustive-deps", "[source]")), ["missing-reason"]);
  assert.deepEqual(kinds(hook("// eslint-disable-next-line react-hooks/exhaustive-deps -- something else", "[source]")), ["reason-mismatch"]);
});

test("entries are keyed on file and anchor, not line numbers, and counted", () => {
  const shifted = `// a comment that moves every line down\n\n${hook("// eslint-disable-next-line react-hooks/exhaustive-deps -- runs once per source", "[source]")}`;
  assert.deepEqual(kinds(shifted), []);
  const twice = hook("// eslint-disable-next-line react-hooks/exhaustive-deps -- runs once per source", "[source]").repeat(2);
  assert.deepEqual(kinds(twice), ["not-allowlisted"]);
  assert.deepEqual(kinds(twice, [allowed, allowed]), []);
});

test("a dependency array that spans lines is anchored as one line", () => {
  const text = hook("// eslint-disable-next-line react-hooks/exhaustive-deps -- keyed on ids", "[\n    source,\n    onLoad.name,\n  ]");
  const entry = { file: "src/Cover.tsx", anchor: "}, [source, onLoad.name]);", reason: "keyed on ids" };
  assert.deepEqual(kinds(text, [entry]), []);
});

test("other ways of turning the rule off fail", () => {
  for (const directive of [
    "// eslint-disable-line react-hooks/exhaustive-deps -- reason",
    "/* eslint-disable react-hooks/exhaustive-deps */",
    "// oxlint-disable react-hooks/exhaustive-deps",
    "// eslint-disable-next-line",
    "// eslint-disable-next-line react-hooks/exhaustive-deps, no-console -- reason",
  ]) {
    assert.ok(kinds(hook(directive, "[source]")).includes("unsupported-directive"), directive);
  }
  assert.deepEqual(kinds(hook("// eslint-disable-next-line no-console -- unrelated", "[source, onLoad]"), []), []);
});

test("the rule must stay an error, with stale directives failing in oxlint", () => {
  const lint = "oxlint -c .oxlintrc.json --report-unused-disable-directives-severity=error src";
  assert.deepEqual(checkConfig(JSON.stringify({ rules: { "react-hooks/exhaustive-deps": "error" } }), lint), []);
  assert.equal(checkConfig(JSON.stringify({ rules: { "react-hooks/exhaustive-deps": "warn" } }), lint).length, 1);
  assert.equal(checkConfig(JSON.stringify({
    rules: { "react-hooks/exhaustive-deps": "error" },
    overrides: [{ files: ["src/MainApp.tsx"], rules: { "react-hooks/exhaustive-deps": "off" } }],
  }), lint).length, 1);
  assert.equal(checkConfig(JSON.stringify({ rules: { "react-hooks/exhaustive-deps": "error" } }), "oxlint src").length, 1);
});

test("the error lists the dependencies a new directive hides", () => {
  const text = hook("// eslint-disable-next-line react-hooks/exhaustive-deps");
  assert.deepEqual(hiddenProblems({ file: "src/Cover.tsx", text }, 6), ["React Hook useEffect has a missing dependency: 'onLoad'"]);
});

test("the checked-in allowlist matches the source tree exactly", () => {
  const entries = loadAllowlist();
  assert.deepEqual(checkSuppressions(loadSources(), entries), []);
  for (const entry of entries) assert.ok(entry.reason.trim().length > 0, `${entry.file} ${entry.anchor}`);
});
