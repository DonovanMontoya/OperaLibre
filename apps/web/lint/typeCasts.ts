// Ratchet on casts and `any` types that skip type checking, run by `npm run lint`.
//
// A double cast through unknown (`x as unknown as T`, or `<T><unknown>x`)
// tells the compiler to stop checking, so a wrong shape reaches playback or
// progress code without a type error. App code under src/ declares the type
// instead: an interface, a type guard, or a `declare global` / `declare module`
// augmentation. A cast that truly cannot be typed
// needs an entry in lint/typeCastsAllowlist.json with a reason. An entry is
// keyed on the file and the text of the line the cast starts on, not its line
// number, so moving code around keeps it but changing the cast needs a new
// review. An entry that matches no cast fails as stale, so the list only
// shrinks. `typescript/no-explicit-any` in .oxlintrc.json covers `any` in src.
//
// Tests under test/ are not linted by oxlint yet, so this covers them itself.
// A cast to any in a test fails outright, and so does `any` written anywhere else
// in a type (`: any`, `any[]`, `Record<string, any>`). Casts through unknown are counted
// per file against a cap. A count above the cap fails, and so does a count
// below it: lower the cap in the same change, so it can only go down.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { parseSync, Visitor, type ESTree } from "rolldown/utils";

export const ALLOWLIST = "lint/typeCastsAllowlist.json";
export const ANY_RULE = "typescript/no-explicit-any";

export type AllowEntry = { file: string; line: string; reason: string };
export type Caps = Record<string, number>;
export type Allowlist = { entries: AllowEntry[]; testUnknownCasts: Caps; testAnyCasts?: Caps };
export type Source = { file: string; text: string };
export type FindingKind = "not-allowlisted" | "stale" | "missing-reason" | "over-cap" | "under-cap" | "test-any" | "test-any-type" | "config" | "parse";
export type Finding = { kind: FindingKind; file: string; line: number; text?: string; message: string };
export type Cast = { file: string; line: number; text: string };

export const FIX = "Declare the type (interface, type guard, or `declare global` augmentation) instead of casting through unknown; "
  + `if it truly can't be typed, add an entry with a reason to ${ALLOWLIST}`;

export const TEST_ANY_FIX = "Give the value its real type instead: a typed fake or builder for the object, "
  + "`Partial<T>` or a full fixture for data, a `declare global` augmentation for a global the test registers, "
  + "or stubGlobal from test/globalStub.ts to stand in for `document` or `window`";

export const TEST_ANY_TYPE_FIX = "Name the real type instead: the src type, a `Pick` or `Partial` of it, or an interface for the parts the test reads; "
  + "`Fixture<T>` or `ProgressHookOptions` from test/hookHarness.ts for what a hook is handed; "
  + "or `unknown` for a value the test only passes along";

const normalize = (text: string) => text.replace(/\s+/g, " ").trim();

type Parsed = { unknown: Cast[]; any: Cast[]; anyTypes: Cast[]; error?: string };
type Assertion = ESTree.TSAsExpression | ESTree.TSTypeAssertion;
const parsed = new WeakMap<Source, Parsed>();

/**
 * Casts read from the syntax tree, so text in strings, template text,
 * comments, regexes and JSX can never count. A cast through unknown is an
 * assertion whose operand, parentheses aside, is an assertion to `unknown`:
 * `x as unknown as T`, `(x as unknown) as T`, `<T><unknown>x`. Each cast is
 * reported on the line of its `unknown` (or of the outer `<` in the angle
 * form), and a cast to any on the line of its `any` (or of its `<`). Every other
 * `any` in a type is an any type, reported on its own line; `x as any[]` is one too.
 */
function parse(source: Source): Parsed {
  const cached = parsed.get(source);
  if (cached) return cached;
  const { file, text } = source;
  const lines = text.split("\n");
  const at = (offset: number): Cast => {
    const line = text.slice(0, offset).split("\n").length;
    return { file, line, text: normalize(lines[line - 1]) };
  };
  const { program, errors } = parseSync(file, text);
  const result: Parsed = { unknown: [], any: [], anyTypes: [], error: errors[0]?.message };
  const castTargets = new Set<number>();
  const anyStarts: number[] = [];
  const visit = (node: Assertion) => {
    if (node.typeAnnotation.type === "TSAnyKeyword") {
      castTargets.add(node.typeAnnotation.start);
      result.any.push(at(node.type === "TSAsExpression" ? node.typeAnnotation.start : node.start));
    }
    let inner: ESTree.Expression = node.expression;
    while (inner.type === "ParenthesizedExpression") inner = inner.expression;
    if ((inner.type === "TSAsExpression" || inner.type === "TSTypeAssertion") && inner.typeAnnotation.type === "TSUnknownKeyword") {
      result.unknown.push(at(node.type === "TSAsExpression" ? inner.typeAnnotation.start : node.start));
    }
  };
  new Visitor({ TSAsExpression: visit, TSTypeAssertion: visit,
    TSAnyKeyword: (node) => { anyStarts.push(node.start); } }).visit(program);
  result.anyTypes = anyStarts.filter((start) => !castTargets.has(start)).sort((a, b) => a - b).map(at);
  result.unknown.sort((a, b) => a.line - b.line);
  result.any.sort((a, b) => a.line - b.line);
  parsed.set(source, result);
  return result;
}

export const unknownCasts = (source: Source) => parse(source).unknown;
export const anyCasts = (source: Source) => parse(source).any;
export const anyTypes = (source: Source) => parse(source).anyTypes;

/** A file that does not parse cannot be checked, so it fails rather than passing with no casts found. */
export const checkParses = (sources: Source[]): Finding[] => sources.flatMap((source) => {
  const error = parse(source).error;
  return error ? [{ kind: "parse" as const, file: source.file, line: 0, message: `Could not parse ${source.file} to check its casts: ${error}` }] : [];
});

/** Matches every cast in app code to one allowlist entry; what is left over on either side fails. */
export function checkAppCasts(sources: Source[], entries: AllowEntry[]): Finding[] {
  const findings: Finding[] = [];
  const unused = entries.map((entry) => ({ ...entry, line: normalize(entry.line) }));
  for (const cast of sources.flatMap(unknownCasts)) {
    const index = unused.findIndex((entry) => entry.file === cast.file && entry.line === cast.text);
    if (index === -1) {
      const entry = JSON.stringify({ file: cast.file, line: cast.text, reason: "<why this cannot be typed>" });
      findings.push({ kind: "not-allowlisted", file: cast.file, line: cast.line, text: cast.text, message: `"${cast.text}" casts through unknown. ${FIX}: ${entry}` });
      continue;
    }
    const [entry] = unused.splice(index, 1);
    if (!entry.reason?.trim()) {
      findings.push({ kind: "missing-reason", file: cast.file, line: cast.line, text: cast.text, message: `The ${ALLOWLIST} entry for "${cast.text}" has no reason. Say why this cast cannot be typed.` });
    }
  }
  for (const entry of unused) {
    findings.push({ kind: "stale", file: entry.file, line: 0, text: entry.line, message: `The ${ALLOWLIST} entry for "${entry.line}" matches no cast in ${entry.file}. If the cast was removed, delete the entry so the list only shrinks; if its line changed, update the entry and have the reason reviewed again.` });
  }
  return findings;
}

/** Per-file counts in tests against their caps, which may only go down. */
export function checkTestCaps(sources: Source[], caps: Caps, count: (source: Source) => Cast[], what: string, key: string): Finding[] {
  const findings: Finding[] = [];
  const counts = new Map<string, Cast[]>();
  for (const source of sources) {
    const casts = count(source);
    if (casts.length) counts.set(source.file, casts);
  }
  for (const [file, casts] of counts) {
    const cap = caps[file] ?? 0;
    if (casts.length > cap) {
      const where = casts.map((cast) => cast.line).join(", ");
      findings.push({ kind: "over-cap", file, line: casts[0].line, message: `${what}: ${casts.length} (lines ${where}), above the cap of ${cap} in ${ALLOWLIST} "${key}". Type the new one instead; for test doubles, a typed fake or a \`declare global\` augmentation for the window property usually does it.` });
    } else if (casts.length < cap) {
      findings.push({ kind: "under-cap", file, line: 0, message: `${what}: ${casts.length}, below the cap of ${cap}. Lower "${file}" in ${ALLOWLIST} "${key}" to ${casts.length} so the count can only go down.` });
    }
  }
  for (const [file, cap] of Object.entries(caps)) {
    if (!counts.has(file)) {
      findings.push({ kind: "stale", file, line: 0, message: `No ${what.toLowerCase()} left in ${file}${cap ? ` (cap ${cap})` : ""}. Delete its entry from ${ALLOWLIST} "${key}".` });
    }
  }
  return findings;
}

/** No cast to any in tests: each one fails, with no cap to raise. */
export function checkTestAny(sources: Source[], caps: Caps | undefined): Finding[] {
  const findings: Finding[] = sources.flatMap(anyCasts).map((cast) => ({
    kind: "test-any" as const, file: cast.file, line: cast.line, text: cast.text,
    message: `"${cast.text}" casts to any, which tests may not do. ${TEST_ANY_FIX}.`,
  }));
  if (caps) {
    findings.push({ kind: "stale", file: ALLOWLIST, line: 0, message: `Casts to any are not allowed in tests, so there are no caps for them. Delete "testAnyCasts" from ${ALLOWLIST}.` });
  }
  return findings;
}

/** No `any` in a test's types either, so a wrong fixture is a type error instead of a passing test. */
export const checkTestAnyTypes = (sources: Source[]): Finding[] => sources.flatMap(anyTypes).map((found) => ({
  kind: "test-any-type" as const, file: found.file, line: found.line, text: found.text,
  message: `"${found.text}" uses the type any, which tests may not do. ${TEST_ANY_TYPE_FIX}.`,
}));

/** The any rule's severity, so the ratchet cannot be stepped around in config. */
export function checkConfig(config: string): Finding[] {
  const parsed = JSON.parse(config) as { plugins?: string[]; rules?: Record<string, unknown>; overrides?: { files?: unknown; rules?: Record<string, unknown> }[] };
  const severity = (value: unknown) => (Array.isArray(value) ? value[0] : value);
  const findings: Finding[] = [];
  if (!parsed.plugins?.includes("typescript") || severity(parsed.rules?.[ANY_RULE]) !== "error") {
    findings.push({ kind: "config", file: ".oxlintrc.json", line: 0, message: `${ANY_RULE} must be "error" with the typescript plugin enabled.` });
  }
  for (const override of parsed.overrides ?? []) {
    if (override.rules && ANY_RULE in override.rules && severity(override.rules[ANY_RULE]) !== "error") {
      findings.push({ kind: "config", file: ".oxlintrc.json", line: 0, message: `An override for ${JSON.stringify(override.files)} lowers ${ANY_RULE}.` });
    }
  }
  return findings;
}

export function check(app: Source[], tests: Source[], allowlist: Allowlist, config: string | null): Finding[] {
  return [
    ...(config === null ? [] : checkConfig(config)),
    ...checkParses([...app, ...tests]),
    ...checkAppCasts(app, allowlist.entries ?? []),
    ...checkTestCaps(tests, allowlist.testUnknownCasts ?? {}, unknownCasts, "Casts through unknown", "testUnknownCasts"),
    ...checkTestAny(tests, allowlist.testAnyCasts),
    ...checkTestAnyTypes(tests),
  ];
}

// ---------- command line ----------
// node --experimental-strip-types lint/typeCasts.ts [--root <apps/web>] [--allowlist <file>] [--seed]

function sourceFiles(dir: string): string[] {
  let names: string[];
  try {
    names = readdirSync(dir);
  } catch {
    return [];
  }
  return names.flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return name === "node_modules" ? [] : sourceFiles(path);
    return /\.(ts|tsx|js|jsx|mts|cts)$/.test(name) ? [path] : [];
  });
}

export const loadSources = (root: string, dir: string): Source[] => sourceFiles(join(root, dir))
  .map((path) => ({ file: relative(root, path).split(sep).join("/"), text: readFileSync(path, "utf8") }));

const countsBy = (sources: Source[], count: (source: Source) => Cast[]): Caps =>
  Object.fromEntries(sources.map((source) => [source.file, count(source).length] as const).filter(([, n]) => n > 0));

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const option = (name: string) => {
    const index = args.indexOf(name);
    return index === -1 ? undefined : args[index + 1];
  };
  const root = resolve(option("--root") ?? fileURLToPath(new URL("..", import.meta.url)));
  const allowlistPath = resolve(option("--allowlist") ?? join(root, ALLOWLIST));
  const app = loadSources(root, "src");
  const tests = loadSources(root, "test");
  if (args.includes("--seed")) {
    // Prints today's test counts in allowlist form, for seeding or rebasing.
    console.log(JSON.stringify({ testUnknownCasts: countsBy(tests, unknownCasts) }, null, 2));
    process.exit(0);
  }
  const allowlist = JSON.parse(readFileSync(allowlistPath, "utf8")) as Allowlist;
  let config: string | null = null;
  try {
    config = readFileSync(join(root, ".oxlintrc.json"), "utf8");
  } catch {
    config = null;
  }
  const findings = check(app, tests, allowlist, config);
  for (const finding of findings) {
    const where = finding.line ? `${finding.file}:${finding.line}` : finding.file;
    console.error(`${where}  ${finding.kind}  ${finding.message}`);
  }
  if (findings.length) {
    console.error(`\n${findings.length} type ${findings.length === 1 ? "problem" : "problems"}. See the top of lint/typeCasts.ts for the rules.`);
    process.exit(1);
  }
}
