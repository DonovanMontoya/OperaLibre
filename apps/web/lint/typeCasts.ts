// Ratchet on casts that skip type checking, run by `npm run lint`.
//
// A double cast through unknown (`x as unknown as T`, or `<T><unknown>x`)
// tells the compiler to stop checking, so a wrong shape reaches playback or
// progress code without a type error. App code under src/ declares the type
// instead: an interface, a type guard, a `declare global` or `declare module`
// augmentation (see src/epubjsTypes.ts). A cast that truly cannot be typed
// needs an entry in lint/typeCastsAllowlist.json with a reason. An entry is
// keyed on the file and the text of the line the cast starts on, not its line
// number, so moving code around keeps it but changing the cast needs a new
// review. An entry that matches no cast fails as stale, so the list only
// shrinks. `typescript/no-explicit-any` in .oxlintrc.json covers `any` in src.
//
// Tests under test/ are not linted by oxlint yet, so for them this counts
// casts through unknown and `as any` per file against a cap. A count above the
// cap fails, and so does a count below it: lower the cap in the same change,
// so it can only go down.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { LanguageVariant, SyntaxKind } from "typescript/unstable/ast";
import { createScanner, tokenIsIdentifierOrKeyword } from "typescript/unstable/ast/scanner";

export const ALLOWLIST = "lint/typeCastsAllowlist.json";
export const ANY_RULE = "typescript/no-explicit-any";

export type AllowEntry = { file: string; line: string; reason: string };
export type Caps = Record<string, number>;
export type Allowlist = { entries: AllowEntry[]; testUnknownCasts: Caps; testAnyCasts: Caps };
export type Source = { file: string; text: string };
export type FindingKind = "not-allowlisted" | "stale" | "missing-reason" | "over-cap" | "under-cap" | "config";
export type Finding = { kind: FindingKind; file: string; line: number; text?: string; message: string };
export type Cast = { file: string; line: number; text: string };

// `as unknown as`, across line breaks too, and the angle form `<T><unknown>x`.
const UNKNOWN_CAST = /\bas\s+unknown\s+as\b|<[^<>\n]+>\s*<\s*unknown\s*>(?=\s*[\w$([])/g;
const ANY_CAST = /\bas\s+any\b/g;

export const FIX = "Declare the type (interface, type guard, or `declare global` augmentation) instead of casting through unknown; "
  + `if it truly can't be typed, add an entry with a reason to ${ALLOWLIST}`;

const normalize = (text: string) => text.replace(/\s+/g, " ").trim();

// Tokens whose text is prose or data, not code: "as any" in a string, template
// text, regex or comment is not a cast. Code inside `${...}` still counts.
const NOT_CODE = new Set([
  SyntaxKind.SingleLineCommentTrivia, SyntaxKind.MultiLineCommentTrivia, SyntaxKind.StringLiteral,
  SyntaxKind.RegularExpressionLiteral, SyntaxKind.NoSubstitutionTemplateLiteral,
  SyntaxKind.TemplateHead, SyntaxKind.TemplateMiddle, SyntaxKind.TemplateTail,
]);
// After these a `/` divides; after anything else it starts a regex.
const ENDS_VALUE = new Set([
  SyntaxKind.Identifier, SyntaxKind.PrivateIdentifier, SyntaxKind.NumericLiteral, SyntaxKind.BigIntLiteral,
  SyntaxKind.StringLiteral, SyntaxKind.RegularExpressionLiteral, SyntaxKind.NoSubstitutionTemplateLiteral,
  SyntaxKind.TemplateTail, SyntaxKind.CloseParenToken, SyntaxKind.CloseBracketToken, SyntaxKind.CloseBraceToken,
  SyntaxKind.PlusPlusToken, SyntaxKind.MinusMinusToken,
  SyntaxKind.ThisKeyword, SyntaxKind.SuperKeyword, SyntaxKind.TrueKeyword, SyntaxKind.FalseKeyword, SyntaxKind.NullKeyword,
]);
const TRIVIA = new Set([
  SyntaxKind.WhitespaceTrivia, SyntaxKind.NewLineTrivia, SyntaxKind.SingleLineCommentTrivia, SyntaxKind.MultiLineCommentTrivia,
]);
const keyword = (kind: SyntaxKind) => kind >= SyntaxKind.FirstKeyword && kind <= SyntaxKind.LastKeyword;
const OPERATOR_KEYWORDS = new Set([
  SyntaxKind.ReturnKeyword, SyntaxKind.TypeOfKeyword, SyntaxKind.CaseKeyword, SyntaxKind.DoKeyword, SyntaxKind.ElseKeyword,
  SyntaxKind.InKeyword, SyntaxKind.InstanceOfKeyword, SyntaxKind.NewKeyword, SyntaxKind.DeleteKeyword, SyntaxKind.VoidKeyword,
  SyntaxKind.ThrowKeyword, SyntaxKind.YieldKeyword, SyntaxKind.AwaitKeyword, SyntaxKind.OfKeyword,
]);

/**
 * The source with every non-code token blanked to spaces, newlines kept, so
 * offsets and line numbers stay put. In .tsx and .jsx files JSX text and
 * attribute strings are blanked too, while code inside `{...}` still counts.
 */
export function codeOnly(text: string, file = ""): string {
  const jsx = /\.[jt]sx$/.test(file);
  const scanner = createScanner(false, jsx ? LanguageVariant.JSX : LanguageVariant.Standard, text);
  let out = "";
  let previous = SyntaxKind.Unknown;
  const emit = (kind: SyntaxKind, blank = NOT_CODE.has(kind)) => {
    const token = text.slice(scanner.getTokenFullStart(), scanner.getTokenEnd());
    out += blank ? token.replace(/[^\r\n]/g, " ") : token;
    if (!TRIVIA.has(kind)) previous = kind;
    return kind;
  };
  const skipTrivia = (kind: SyntaxKind, next = () => scanner.scan()) => {
    while (TRIVIA.has(kind)) {
      emit(kind);
      kind = next();
    }
    return kind;
  };
  const startsExpression = () => !(ENDS_VALUE.has(previous) || (keyword(previous) && !OPERATOR_KEYWORDS.has(previous)));

  // Code up to the end or an unmatched `}`, left scanned but unwritten. Returns whether it stopped at a `}`.
  function code(): boolean {
    for (let kind = scanner.scan(); kind !== SyntaxKind.EndOfFile; kind = scanner.scan()) {
      if (kind === SyntaxKind.CloseBraceToken) return true;
      if (kind === SyntaxKind.OpenBraceToken || kind === SyntaxKind.TemplateHead) {
        emit(kind);
        if (!(kind === SyntaxKind.OpenBraceToken ? braced() : templateRest())) return false;
        continue;
      }
      if ((kind === SyntaxKind.SlashToken || kind === SyntaxKind.SlashEqualsToken) && startsExpression()) kind = scanner.reScanSlashToken();
      else if (jsx && kind === SyntaxKind.LessThanToken && startsExpression() && element()) continue;
      emit(kind);
    }
    return false;
  }
  function braced(): boolean {
    if (!code()) return false;
    emit(SyntaxKind.CloseBraceToken);
    return true;
  }
  function templateRest(): boolean {
    for (;;) {
      if (!code()) return false;
      if (emit(scanner.reScanTemplateToken(false)) !== SyntaxKind.TemplateMiddle) return true;
    }
  }

  // A JSX element from its `<`. Anything else that starts with `<` (a generic
  // arrow such as `<T,>(x: T) => x`, a tag that never closes) rewinds to plain code.
  function element(): boolean {
    const start = scanner.getTokenFullStart();
    const saved = { out, previous };
    emit(SyntaxKind.LessThanToken);
    if (openTag()) return true;
    ({ out, previous } = saved);
    scanner.resetTokenState(start);
    scanner.scan();
    return false;
  }
  function tagName(kind: SyntaxKind): [string, SyntaxKind] {
    let name = "";
    while (tokenIsIdentifierOrKeyword(kind) || kind === SyntaxKind.DotToken || kind === SyntaxKind.ColonToken) {
      if (tokenIsIdentifierOrKeyword(kind)) kind = scanner.scanJsxIdentifier();
      name += scanner.getTokenText();
      emit(kind);
      kind = scanner.scan();
    }
    return [name, skipTrivia(kind)];
  }
  function openTag(): boolean {
    let kind = skipTrivia(scanner.scan());
    if (kind === SyntaxKind.GreaterThanToken) {
      emit(kind);
      return children("");
    }
    if (!tokenIsIdentifierOrKeyword(kind)) return false;
    let name: string;
    [name, kind] = tagName(kind);
    if (kind === SyntaxKind.CommaToken || kind === SyntaxKind.ExtendsKeyword) return false;
    for (;; kind = skipTrivia(scanner.scan())) {
      if (tokenIsIdentifierOrKeyword(kind)) emit(scanner.scanJsxIdentifier());
      else if (kind === SyntaxKind.ColonToken) emit(kind);
      else if (kind === SyntaxKind.EqualsToken) {
        emit(kind);
        kind = skipTrivia(scanner.scanJsxAttributeValue(), () => scanner.scanJsxAttributeValue());
        if (kind !== SyntaxKind.StringLiteral && kind !== SyntaxKind.OpenBraceToken) return false;
        emit(kind);
        if (kind === SyntaxKind.OpenBraceToken && !braced()) return false;
      } else if (kind === SyntaxKind.OpenBraceToken) {
        emit(kind);
        if (!braced()) return false;
      } else if (kind === SyntaxKind.SlashToken) {
        emit(kind);
        kind = skipTrivia(scanner.scan());
        if (kind !== SyntaxKind.GreaterThanToken) return false;
        emit(kind);
        return true;
      } else if (kind === SyntaxKind.GreaterThanToken) {
        emit(kind);
        return children(name);
      } else return false;
    }
  }
  // Children up to the matching closing tag: text is blanked, `{...}` is code.
  function children(name: string): boolean {
    for (;;) {
      const kind = scanner.scanJsxToken();
      if (kind === SyntaxKind.EndOfFile) return false;
      if (kind === SyntaxKind.OpenBraceToken) {
        emit(kind);
        if (!braced()) return false;
      } else if (kind === SyntaxKind.LessThanToken) {
        emit(kind);
        if (!openTag()) return false;
      } else if (kind === SyntaxKind.LessThanSlashToken) {
        emit(kind);
        const [closing, last] = tagName(skipTrivia(scanner.scan()));
        if (closing !== name || last !== SyntaxKind.GreaterThanToken) return false;
        emit(last);
        return true;
      } else emit(kind, true);
    }
  }

  while (code()) emit(SyntaxKind.CloseBraceToken);
  return out;
}

function matches(pattern: RegExp, { file, text }: Source): Cast[] {
  const lines = text.split("\n");
  const code = codeOnly(text, file);
  return [...code.matchAll(pattern)].map((match) => {
    const line = code.slice(0, match.index).split("\n").length;
    return { file, line, text: normalize(lines[line - 1]) };
  });
}

export const unknownCasts = (source: Source) => matches(UNKNOWN_CAST, source);
export const anyCasts = (source: Source) => matches(ANY_CAST, source);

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
    ...checkAppCasts(app, allowlist.entries ?? []),
    ...checkTestCaps(tests, allowlist.testUnknownCasts ?? {}, unknownCasts, "Casts through unknown", "testUnknownCasts"),
    ...checkTestCaps(tests, allowlist.testAnyCasts ?? {}, anyCasts, "Casts to any", "testAnyCasts"),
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
    console.log(JSON.stringify({ testUnknownCasts: countsBy(tests, unknownCasts), testAnyCasts: countsBy(tests, anyCasts) }, null, 2));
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
    console.error(`\n${findings.length} type cast ${findings.length === 1 ? "problem" : "problems"}. See the top of lint/typeCasts.ts for the rules.`);
    process.exit(1);
  }
}
