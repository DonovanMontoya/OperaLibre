import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { check, checkConfig, loadSources, type Allowlist, type AllowEntry } from "../lint/typeCasts.ts";

// Built from pieces so this file does not count against its own cap.
const AS_UNKNOWN = "as " + "unknown as";
const AS_ANY = "as " + "any";

const appFile = (cast: string) => `
export function contextClass() {
  const scope = window;
  return (${cast}).webkitAudioContext;
}
`;
const castLine = `return (window ${AS_UNKNOWN} { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;`;
const allowed: AllowEntry = { file: "src/audio.ts", line: castLine, reason: "older WebKit only" };
const allowlist = (overrides: Partial<Allowlist> = {}): Allowlist =>
  ({ entries: [allowed], testUnknownCasts: {}, testAnyCasts: {}, ...overrides });
const appOnly = (text: string, list = allowlist()) => check([{ file: "src/audio.ts", text }], [], list, null);

test("a new cast through unknown in app code fails, naming the file, line and fix", () => {
  const findings = appOnly(appFile(`window ${AS_UNKNOWN} { webkitAudioContext?: typeof AudioContext }`), allowlist({ entries: [] }));
  assert.equal(findings.length, 1);
  assert.equal(findings[0].kind, "not-allowlisted");
  assert.equal(findings[0].file, "src/audio.ts");
  assert.equal(findings[0].line, 4);
  assert.match(findings[0].message, /declare the type \(interface, type guard, or `declare global` augmentation\) instead of casting through unknown/i);
  assert.match(findings[0].message, /if it truly can't be typed, add an entry with a reason to lint\/typeCastsAllowlist\.json/);
});

test("the angle form and a cast split over lines are caught too", () => {
  const angle = appOnly(`const audio = <AudioContext>${"<unknown>"}window.webkitAudioContext;\n`, allowlist({ entries: [] }));
  assert.deepEqual(angle.map((finding) => [finding.kind, finding.line]), [["not-allowlisted", 1]]);
  const split = appOnly(`const audio = window ${"as"}\n  ${"unknown as"}\n  AudioContext;\n`, allowlist({ entries: [] }));
  assert.deepEqual(split.map((finding) => [finding.kind, finding.line]), [["not-allowlisted", 2]]);
  assert.deepEqual(appOnly("const value: Promise<unknown> = load();\nconst list = useState<unknown>(null);\n", allowlist({ entries: [] })), []);
});

test("comments that read like a cast are not counted", () => {
  const text = `// the step is the same ${AS_ANY} other\n/*\n * or cast ${AS_UNKNOWN} that\n */\nconst a = b ${AS_ANY}; // not ${AS_UNKNOWN} this\n`;
  const findings = check([], [{ file: "test/grid.spec.ts", text }], allowlist({ entries: [], testAnyCasts: { "test/grid.spec.ts": 1 } }), null);
  assert.deepEqual(findings, []);
});

test("cast-like text in strings, template text and regexes is not counted", () => {
  const text = [
    `const message = "${AS_ANY}";`,
    `const example = '${AS_UNKNOWN}';`,
    `const prose = \`read it ${AS_UNKNOWN} T, or ${AS_ANY}\`;`,
    `const pattern = /${AS_ANY}/g;`,
    `const ratio = a / b; const other = "${AS_ANY}" / 2;`,
  ].join("\n");
  assert.deepEqual(check([{ file: "src/audio.ts", text }], [{ file: "test/new.test.ts", text }], allowlist({ entries: [] }), null), []);
});

test("a cast inside a template interpolation is counted on its own line", () => {
  const text = `const label = \`a ${AS_ANY} \${\`nested \${(b ${AS_ANY}).name}\`} and \${{ c: 1 }.c}\`;\nconst d = (e ${"as"}\n  ${"unknown as"} F);\n`;
  const findings = check([], [{ file: "test/new.test.ts", text }], allowlist({ entries: [] }), null);
  assert.deepEqual(findings.map((finding) => [finding.kind, finding.message.split(" (")[0], finding.line]), [
    ["over-cap", "Casts through unknown: 1", 3],
    ["over-cap", "Casts to any: 1", 1],
  ]);
});

test("in TSX, JSX text is not code but expressions in braces are, and a closing tag does not start a regex", () => {
  const tsx = (text: string) => check([{ file: "src/Copy.tsx", text }], [], allowlist({ entries: [] }), null)
    .map((finding) => [finding.kind, finding.line]);
  assert.deepEqual(tsx(`const el = <p>Render ${AS_UNKNOWN} needed</p>;\n`), []);
  assert.deepEqual(tsx(`const el = <p title="${AS_UNKNOWN} T">text</p>; const x = y ${AS_UNKNOWN} T;\n`), [["not-allowlisted", 1]]);
  assert.deepEqual(tsx(`const el = (\n  <ul>\n    {items.map((item) => <li key={(item ${AS_UNKNOWN} Row).id}>{item.name}</li>)}\n  </ul>\n);\n`), [["not-allowlisted", 3]]);
  assert.deepEqual(tsx(`const pick = <T,>(value: T) => value ${AS_UNKNOWN} Row;\n`), [["not-allowlisted", 1]]);
  const spec = (text: string) => check([], [{ file: "test/copy.spec.tsx", text }], allowlist({ entries: [] }), null)
    .map((finding) => [finding.kind, finding.line]);
  assert.deepEqual(spec(`const el = <p>text</p>; const x = y ${AS_ANY};\n`), [["over-cap", 1]]);
  assert.deepEqual(spec(`const el = <><b>${AS_ANY}</b>{label}</>;\n`), []);
});

test("regex literals never count, wherever a slash starts one", () => {
  const text = [
    `if (ok) /${AS_UNKNOWN}/.test(value);`,
    `while (more()) /${AS_ANY}/g.exec(line);`,
    `for (const line of lines) { /${AS_ANY}/.test(line); }`,
    `function f() {}\n/${AS_UNKNOWN}/.test(value);`,
    `const half = total / 2; const re = /${AS_ANY}/; void /${AS_ANY}/;`,
  ].join("\n");
  assert.deepEqual(check([{ file: "src/audio.ts", text }], [{ file: "test/new.test.ts", text }], allowlist({ entries: [] }), null), []);
});

test("a cast through unknown counts in parentheses too, and a file that does not parse fails", () => {
  const findings = appOnly(`const audio = (window ${"as unknown"}) ${"as"} AudioContext;\n`, allowlist({ entries: [] }));
  assert.deepEqual(findings.map((finding) => [finding.kind, finding.line]), [["not-allowlisted", 1]]);
  const broken = appOnly("const audio = (window;\n", allowlist({ entries: [] }));
  assert.deepEqual(broken.map((finding) => [finding.kind, finding.file]), [["parse", "src/audio.ts"]]);
});

test("an allowlisted cast passes, matched on its line text wherever the line moves", () => {
  assert.deepEqual(appOnly(appFile(`window ${AS_UNKNOWN} { webkitAudioContext?: typeof AudioContext }`)), []);
  assert.deepEqual(appOnly(`\n\n\n${appFile(`window ${AS_UNKNOWN} { webkitAudioContext?: typeof AudioContext }`)}`), []);
});

test("an allowlist entry needs a reason", () => {
  const findings = appOnly(appFile(`window ${AS_UNKNOWN} { webkitAudioContext?: typeof AudioContext }`), allowlist({ entries: [{ ...allowed, reason: " " }] }));
  assert.deepEqual(findings.map((finding) => finding.kind), ["missing-reason"]);
});

test("one entry covers one cast, so a second identical line fails", () => {
  const cast = `window ${AS_UNKNOWN} { webkitAudioContext?: typeof AudioContext }`;
  const findings = appOnly(appFile(cast) + appFile(cast));
  assert.deepEqual(findings.map((finding) => [finding.kind, finding.line]), [["not-allowlisted", 9]]);
});

test("an allowlist entry whose cast was removed is reported as stale, so the list only shrinks", () => {
  const findings = appOnly(appFile("window"));
  assert.deepEqual(findings.map((finding) => [finding.kind, finding.file, finding.text]), [["stale", "src/audio.ts", castLine]]);
});

test("a test file above its cap fails, below its cap asks for the cap to come down, and with none left is stale", () => {
  const spec = (casts: number) => ({
    file: "test/reader.spec.ts",
    text: Array.from({ length: casts }, (_, index) => `const reader${index} = (window ${AS_ANY}).__operalibreReader;`).join("\n"),
  });
  const run = (casts: number, cap: number) =>
    check([], [spec(casts)], allowlist({ entries: [], testAnyCasts: { "test/reader.spec.ts": cap } }), null);
  assert.deepEqual(run(2, 2), []);
  const over = run(3, 2);
  assert.deepEqual(over.map((finding) => [finding.kind, finding.file]), [["over-cap", "test/reader.spec.ts"]]);
  assert.match(over[0].message, /^Casts to any: 3 \(lines 1, 2, 3\), above the cap of 2/);
  assert.deepEqual(run(1, 2).map((finding) => finding.kind), ["under-cap"]);
  assert.deepEqual(run(0, 2).map((finding) => finding.kind), ["stale"]);
  const uncapped = check([], [{ file: "test/new.test.ts", text: `const a = b ${AS_UNKNOWN} C;` }], allowlist({ entries: [] }), null);
  assert.deepEqual(uncapped.map((finding) => [finding.kind, finding.file]), [["over-cap", "test/new.test.ts"]]);
});

test("the any rule must stay an error with the typescript plugin on", () => {
  assert.deepEqual(checkConfig(JSON.stringify({ plugins: ["react", "typescript"], rules: { "typescript/no-explicit-any": "error" } })), []);
  assert.equal(checkConfig(JSON.stringify({ plugins: ["react"], rules: { "typescript/no-explicit-any": "error" } })).length, 1);
  assert.equal(checkConfig(JSON.stringify({ plugins: ["typescript"], rules: { "typescript/no-explicit-any": "warn" } })).length, 1);
  assert.equal(checkConfig(JSON.stringify({
    plugins: ["typescript"],
    rules: { "typescript/no-explicit-any": "error" },
    overrides: [{ files: ["src/**"], rules: { "typescript/no-explicit-any": "off" } }],
  })).length, 1);
});

test("the checked-in allowlist matches the app and tests today", () => {
  const root = fileURLToPath(new URL("..", import.meta.url));
  const list = JSON.parse(readFileSync(new URL("../lint/typeCastsAllowlist.json", import.meta.url), "utf8")) as Allowlist;
  const config = readFileSync(new URL("../.oxlintrc.json", import.meta.url), "utf8");
  assert.deepEqual(check(loadSources(root, "src"), loadSources(root, "test"), list, config), []);
});
