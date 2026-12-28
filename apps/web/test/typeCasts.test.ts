import assert from "node:assert/strict";
import test from "node:test";
import { check, checkConfig, TEST_ANY_FIX, TEST_ANY_TYPE_FIX, type Allowlist, type AllowEntry } from "../lint/typeCasts.ts";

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
  ({ entries: [allowed], testUnknownCasts: {}, ...overrides });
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
  const text = `// the step is the same ${AS_ANY} other\n/*\n * or cast ${AS_UNKNOWN} that\n */\nconst a = b ${AS_UNKNOWN} C; // not ${AS_ANY} this\n`;
  const findings = check([], [{ file: "test/grid.spec.ts", text }], allowlist({ entries: [], testUnknownCasts: { "test/grid.spec.ts": 1 } }), null);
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
  assert.deepEqual(findings.map((finding) => [finding.kind, finding.line]), [["over-cap", 3], ["test-any", 1]]);
  assert.match(findings[0].message, /^Casts through unknown: 1 \(/);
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
  assert.deepEqual(spec(`const el = <p>text</p>; const x = y ${AS_ANY};\n`), [["test-any", 1]]);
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
    text: Array.from({ length: casts }, (_, index) => `const reader${index} = (window ${AS_UNKNOWN} Reader).__operalibreReader;`).join("\n"),
  });
  const run = (casts: number, cap: number) =>
    check([], [spec(casts)], allowlist({ entries: [], testUnknownCasts: { "test/reader.spec.ts": cap } }), null);
  assert.deepEqual(run(2, 2), []);
  const over = run(3, 2);
  assert.deepEqual(over.map((finding) => [finding.kind, finding.file]), [["over-cap", "test/reader.spec.ts"]]);
  assert.match(over[0].message, /^Casts through unknown: 3 \(lines 1, 2, 3\), above the cap of 2/);
  assert.deepEqual(run(1, 2).map((finding) => finding.kind), ["under-cap"]);
  assert.deepEqual(run(0, 2).map((finding) => finding.kind), ["stale"]);
  const uncapped = check([], [{ file: "test/new.test.ts", text: `const a = b ${AS_UNKNOWN} C;` }], allowlist({ entries: [] }), null);
  assert.deepEqual(uncapped.map((finding) => [finding.kind, finding.file]), [["over-cap", "test/new.test.ts"]]);
});

test("a cast to any in a test fails on every line, names the fix, and cannot be capped", () => {
  const text = `const realDocument = (globalThis ${AS_ANY}).document;\nconst ok = 1;\nconst realWindow = (globalThis ${AS_ANY}).window;\n`;
  const findings = check([], [{ file: "test/finishFeedBackground.test.ts", text }], allowlist({ entries: [] }), null);
  assert.deepEqual(findings.map((finding) => [finding.kind, finding.file, finding.line]), [
    ["test-any", "test/finishFeedBackground.test.ts", 1],
    ["test-any", "test/finishFeedBackground.test.ts", 3],
  ]);
  assert.ok(findings[0].message.includes(TEST_ANY_FIX));
  assert.match(findings[0].message, /stubGlobal/);
  const angle = check([], [{ file: "test/old.test.ts", text: `const value = <${"any"}>input;\n` }], allowlist({ entries: [] }), null);
  assert.deepEqual(angle.map((finding) => [finding.kind, finding.line]), [["test-any", 1]]);
  // An old per-file cap no longer lets the cast through, and is itself reported.
  const capped = check([], [{ file: "test/finishFeedBackground.test.ts", text }],
    allowlist({ entries: [], testAnyCasts: { "test/finishFeedBackground.test.ts": 2 } }), null);
  assert.deepEqual(capped.map((finding) => finding.kind), ["test-any", "test-any", "stale"]);
  assert.match(capped[2].message, /Delete "testAnyCasts"/);
});

test("any written in a test's types fails on its own line and names the fix", () => {
  const text = [
    "const slots: any[] = [];",
    "const seen = new Map<string, Set<(event: any) => void>>();",
    "const load = (options: Record<string, any>): any => options;",
    "class Fake { constructor(...args: any[]) {} }",
    "type Loose = Partial<any>;",
    "const row = input as any[];",
  ].join("\n");
  const findings = check([], [{ file: "test/carArtworkRefresh.test.ts", text }], allowlist({ entries: [] }), null);
  assert.deepEqual(findings.map((finding) => [finding.kind, finding.file, finding.line]),
    [1, 2, 3, 3, 4, 5, 6].map((line) => ["test-any-type", "test/carArtworkRefresh.test.ts", line]));
  assert.equal(findings[0].text, "const slots: any[] = [];");
  assert.ok(findings[0].message.includes(TEST_ANY_TYPE_FIX));
});

test("a cast to any is reported once, and any outside a type is not", () => {
  const spec = (text: string) => check([], [{ file: "test/new.test.ts", text }], allowlist({ entries: [] }), null)
    .map((finding) => [finding.kind, finding.line]);
  assert.deepEqual(spec(`const a = b ${AS_ANY};\nconst c = <${"any"}>d;\n`), [["test-any", 1], ["test-any", 2]]);
  assert.deepEqual(spec(`const a = (b: any) => b ${AS_ANY};\n`), [["test-any", 1], ["test-any-type", 1]]);
  assert.deepEqual(spec("// slots: any[]\nconst text = \"value: any\"; const any = 1; const o = { any: any }; const u: unknown = o.any;\n"), []);
});

test("any types in app code are left to the oxlint rule", () => {
  assert.deepEqual(appOnly("const slots: any[] = [];\n", allowlist({ entries: [] })), []);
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
