// Ratchet on react-hooks/exhaustive-deps suppressions, run by `npm run lint`.
//
// A hook whose dependency list leaves something out is the kind of bug that
// sends playback back to a stale track or position, so the rule is an error
// and every place that turns it off has to be approved. A suppression is
// allowed only in this form, on the line above what it suppresses:
//
//   // eslint-disable-next-line react-hooks/exhaustive-deps -- <reason>
//
// and only with an entry in lint/hookDepsAllowlist.json carrying the same
// reason. An entry is keyed on the file and the anchor: the line the
// directive suppresses (for a hook, its dependency array, joined onto one
// line when it spans several). Editing that array changes the anchor, so the
// entry has to be reviewed again. An entry whose directive is gone fails as
// stale, so the list only shrinks. oxlint itself fails a directive that no
// longer suppresses anything (--report-unused-disable-directives-severity).

import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

export const RULE = "react-hooks/exhaustive-deps";

export type AllowEntry = { file: string; anchor: string; reason: string };
export type Source = { file: string; text: string };
export type FindingKind =
  | "not-allowlisted"
  | "stale"
  | "missing-reason"
  | "reason-mismatch"
  | "unsupported-directive"
  | "config";
export type Finding = { kind: FindingKind; file: string; line: number; anchor?: string; message: string };
export type Suppression = { file: string; line: number; anchor: string; reason: string | null };

// Line and block comments that are eslint or oxlint directives.
const DIRECTIVE = /\/\/[ \t]*((?:eslint|oxlint)-(?:disable|enable)(?:-next-line|-line)?)\b([^\n]*)|\/\*\s*((?:eslint|oxlint)-(?:disable|enable)(?:-next-line|-line)?)\b([\s\S]*?)\*\//g;

const FIX = "Make the dependencies honest instead: add what is missing, or read the value the hook must not react to through a ref or useEffectEvent. "
  + "If the partial list is intended, add an entry with a one-line reason to lint/hookDepsAllowlist.json for a reviewer to approve, "
  + `and put the same reason on the directive: // eslint-disable-next-line ${RULE} -- <reason>`;

const normalize = (text: string) => text.replace(/\s+/g, " ").replace(/\[ /g, "[").replace(/,? \]/g, "]").trim();

/** The text a next-line directive suppresses, with a dependency array that spans lines joined onto one. */
export function anchorAt(lines: string[], index: number): string {
  const brackets = (line: string) => (line.match(/\[/g)?.length ?? 0) - (line.match(/\]/g)?.length ?? 0);
  let text = lines[index] ?? "";
  let depth = brackets(text);
  for (let next = index + 1; depth > 0 && next < lines.length; next += 1) {
    text += `\n${lines[next]}`;
    depth += brackets(lines[next]);
  }
  return normalize(text);
}

const lineOf = (text: string, offset: number) => text.slice(0, offset).split("\n").length;

/** Every directive in a file that could silence the rule: the allowed form as suppressions, anything else as findings. */
export function scanSource({ file, text }: Source): { suppressions: Suppression[]; findings: Finding[] } {
  const lines = text.split("\n");
  const suppressions: Suppression[] = [];
  const findings: Finding[] = [];
  for (const match of text.matchAll(DIRECTIVE)) {
    const kind = match[1] ?? match[3];
    const body = (match[2] ?? match[4] ?? "").trim();
    if (kind.endsWith("-enable")) continue;
    const separator = body.search(/(^|\s)--(\s|$)/);
    const ruleText = separator === -1 ? body : body.slice(0, separator);
    const reason = separator === -1 ? null : body.slice(separator).replace(/^\s*--\s*/, "").trim() || null;
    const rules = ruleText.split(",").map((rule) => rule.trim()).filter(Boolean);
    const named = rules.some((rule) => /exhaustive-deps/.test(rule));
    if (!named && rules.length) continue;
    const line = lineOf(text, match.index);
    if (!named) {
      findings.push({ kind: "unsupported-directive", file, line, message: `${kind} names no rule, so it also turns off ${RULE}. Name the rules it is for.` });
    } else if (!kind.endsWith("-disable-next-line")) {
      findings.push({ kind: "unsupported-directive", file, line, message: `${kind} turns off ${RULE} for more than one hook. Use // eslint-disable-next-line ${RULE} -- <reason> on the hook it is for. ${FIX}` });
    } else if (rules.length > 1) {
      findings.push({ kind: "unsupported-directive", file, line, message: `Give ${RULE} a directive of its own, so its reason and allowlist entry cover only it.` });
    } else {
      const end = lineOf(text, match.index + match[0].length);
      suppressions.push({ file, line, anchor: anchorAt(lines, end), reason });
    }
  }
  return { suppressions, findings };
}

/** Rule severity and unused-directive reporting, so the ratchet cannot be stepped around in config. */
export function checkConfig(config: string, lintScript: string | null): Finding[] {
  const findings: Finding[] = [];
  const parsed = JSON.parse(config) as { rules?: Record<string, unknown>; overrides?: { files?: unknown; rules?: Record<string, unknown> }[] };
  const severity = (value: unknown) => (Array.isArray(value) ? value[0] : value);
  if (severity(parsed.rules?.[RULE]) !== "error") {
    findings.push({ kind: "config", file: ".oxlintrc.json", line: 0, message: `${RULE} must be "error"; as a warning a partial dependency list lands without any directive.` });
  }
  for (const override of parsed.overrides ?? []) {
    if (override.rules && RULE in override.rules && severity(override.rules[RULE]) !== "error") {
      findings.push({ kind: "config", file: ".oxlintrc.json", line: 0, message: `An override for ${JSON.stringify(override.files)} lowers ${RULE}; suppress single hooks with an allowlisted directive instead.` });
    }
  }
  if (lintScript !== null && !/--report-unused-disable-directives-severity[= ]error/.test(lintScript)) {
    findings.push({ kind: "config", file: "package.json", line: 0, message: "The lint script must run oxlint with --report-unused-disable-directives-severity=error, so a directive that no longer suppresses anything fails." });
  }
  return findings;
}

/** Matches every suppression to one allowlist entry; what is left over on either side fails. */
export function checkSuppressions(sources: Source[], allowlist: AllowEntry[]): Finding[] {
  const findings: Finding[] = [];
  const unused = allowlist.map((entry) => ({ ...entry, anchor: normalize(entry.anchor) }));
  const take = (index: number) => unused.splice(index, 1)[0];
  for (const source of sources) {
    const scanned = scanSource(source);
    findings.push(...scanned.findings);
    for (const suppression of scanned.suppressions) {
      const { file, line, anchor, reason } = suppression;
      const sameKey = (entry: AllowEntry) => entry.file === file && entry.anchor === anchor;
      const exact = unused.findIndex((entry) => sameKey(entry) && entry.reason === reason);
      const keyed = exact === -1 ? unused.findIndex(sameKey) : exact;
      const entry = keyed === -1 ? null : take(keyed);
      if (!entry) {
        findings.push({ kind: "not-allowlisted", file, line, anchor, message: `${RULE} is suppressed above "${anchor}" with no allowlist entry${reason ? "" : " and no reason"}. ${FIX}` });
      } else if (!reason) {
        findings.push({ kind: "missing-reason", file, line, anchor, message: `${RULE} is suppressed above "${anchor}" without a reason. End the directive with the approved one: -- ${entry.reason}` });
      } else if (entry.reason !== reason) {
        findings.push({ kind: "reason-mismatch", file, line, anchor, message: `The directive's reason "${reason}" is not the approved one in lint/hookDepsAllowlist.json, "${entry.reason}". Change both together so the new reason is reviewed.` });
      }
    }
  }
  for (const entry of unused) {
    findings.push({ kind: "stale", file: entry.file, line: 0, anchor: entry.anchor, message: `The allowlist entry for "${entry.anchor}" matches no directive in ${entry.file}. If the suppression was removed, delete the entry so the list only shrinks; if its dependency array changed, update the anchor and have the reason reviewed again.` });
  }
  return findings;
}

// ---------- command line ----------

const root = fileURLToPath(new URL("..", import.meta.url));

function sourceFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sourceFiles(path);
    return /\.(ts|tsx|js|jsx|mts|cts)$/.test(name) ? [path] : [];
  });
}

/** Every script under the app's src, with paths relative to apps/web as the allowlist spells them. */
export const loadSources = (): Source[] => sourceFiles(join(root, "src"))
  .map((path) => ({ file: relative(root, path).split(sep).join("/"), text: readFileSync(path, "utf8") }));

export const loadAllowlist = (): AllowEntry[] =>
  (JSON.parse(readFileSync(join(root, "lint", "hookDepsAllowlist.json"), "utf8")) as { entries: AllowEntry[] }).entries;

/** What oxlint reports on the suppressed line once the directive is gone: the dependencies it hides. */
export function hiddenProblems(source: Source, line: number, oxlint = join(root, "..", "..", "node_modules", ".bin", "oxlint")): string[] {
  const dir = mkdtempSync(join(tmpdir(), "hook-deps-"));
  try {
    const lines = source.text.split("\n");
    lines[line - 1] = "";
    const copy = join(dir, basename(source.file));
    writeFileSync(copy, lines.join("\n"));
    const run = spawnSync(oxlint, ["-c", join(root, ".oxlintrc.json"), "--format", "json", copy], { encoding: "utf8" });
    const { diagnostics = [] } = JSON.parse(run.stdout || "{}") as { diagnostics?: { code: string; message: string; labels?: { span: { line: number } }[] }[] };
    return diagnostics
      .filter((diagnostic) => diagnostic.code === "react-hooks(exhaustive-deps)")
      .filter((diagnostic) => diagnostic.labels?.some((label) => label.span.line === line || label.span.line === line + 1))
      .map((diagnostic) => diagnostic.message);
  } catch {
    return [];
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const sources = loadSources();
  const lintScript = (JSON.parse(readFileSync(join(root, "package.json"), "utf8")) as { scripts: Record<string, string> }).scripts.lint;
  const findings = [
    ...checkConfig(readFileSync(join(root, ".oxlintrc.json"), "utf8"), lintScript),
    ...checkSuppressions(sources, loadAllowlist()),
  ];
  for (const finding of findings) {
    const where = finding.line ? `${finding.file}:${finding.line}` : finding.file;
    console.error(`${where}  ${finding.kind}  ${finding.message}`);
    if (finding.kind === "not-allowlisted" || finding.kind === "missing-reason") {
      const source = sources.find((candidate) => candidate.file === finding.file);
      for (const problem of source ? hiddenProblems(source, finding.line) : []) console.error(`    hidden by the directive: ${problem}`);
      console.error(`    allowlist entry: ${JSON.stringify({ file: finding.file, anchor: finding.anchor, reason: "<why the list is intentionally partial>" })}`);
    }
  }
  if (findings.length) {
    console.error(`\n${findings.length} ${RULE} ${findings.length === 1 ? "problem" : "problems"}. See the top of lint/hookDeps.ts for the rules.`);
    process.exit(1);
  }
}
