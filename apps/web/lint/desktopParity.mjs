import { execFileSync } from "node:child_process";
import { appendFileSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseSync } from "rolldown/utils";

// Track modules even when they have no exports. Named UI and API exports
// catch additions inside existing screens and the shared request module.
export function inventory(root) {
  const entries = new Set();
  for (const file of readdirSync(root, { recursive: true }).sort()) {
    if (!/\.[jt]sx?$/.test(file) || file.endsWith(".d.ts")) continue;
    entries.add(file);
    if (!file.endsWith("x") && file !== "api.ts") continue;
    const { module, errors } = parseSync(file, readFileSync(join(root, file), "utf8"));
    if (errors.length) throw new Error(file + " " + errors[0].message);
    for (const statement of module.staticExports) {
      for (const entry of statement.entries) {
        if (entry.isType) continue;
        const name = entry.exportName.name ?? (entry.exportName.kind === "Default" ? "default" : null);
        if (!name) throw new Error(file + " needs explicit named exports for desktop review");
        entries.add(file + "#" + name);
      }
    }
  }
  return entries;
}

export function audit(entries, areas, log, changed = new Set()) {
  const passed = new Set(Array.from(log.matchAll(/^test (\S+) \.\.\. ok$/gm), m => m[1]));
  const errors = [], gaps = [], review = [], manual = [], seen = new Set();
  for (const { area, web, tests = [], gap, platform, manualCheck } of areas) {
    if (!area?.trim() || !web.length || !(tests.length || gap?.trim() || platform?.trim())) {
      errors.push("Missing coverage, gap or platform reason for " + area);
    }
    const touched = web.filter(key => changed.has(key));
    if (touched.length) review.push(area + " — " + touched.join(", "));
    for (const key of web) {
      if (seen.has(key)) errors.push("Duplicate web entry " + key);
      if (!entries.has(key)) errors.push("Stale web entry " + key);
      seen.add(key);
    }
    for (const test of tests) {
      if (!passed.has(test)) errors.push(area + " requires a passing Rune test " + test);
    }
    if (manualCheck?.trim()) manual.push(area + " — " + manualCheck);
    if (gap) gaps.push(area + " — " + gap);
  }
  for (const key of entries) {
    if (!seen.has(key)) errors.push("Review new web entry " + key + " in apps/desktop/parity.json");
  }
  return { errors, gaps, review, manual };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const src = fileURLToPath(new URL("../src", import.meta.url));
  const areas = JSON.parse(readFileSync(new URL("../../desktop/parity.json", import.meta.url), "utf8"));
  // The first parent of the pull request merge commit is the base under test.
  const changed = process.env.GITHUB_EVENT_NAME === "pull_request"
    ? new Set(execFileSync("git", ["diff", "--relative", "--name-only", "-z", "HEAD^1", "HEAD", "--", "."],
      { cwd: src, encoding: "utf8" }).split("\0"))
    : new Set();
  const entries = inventory(src);
  const { errors, gaps, review, manual } = audit(entries, areas, readFileSync(process.argv[2], "utf8"), changed);
  const native = areas.filter(area => !area.platform);
  const tests = new Set(native.flatMap(area => area.tests ?? []));
  const summary = ["## Desktop parity", "",
    entries.size + " web entries, " + native.length + " native feature areas, " + tests.size + " required tests and " + (areas.length - native.length) + " platform exclusions.",
    "", ...errors.map(e => "- **Error** " + e),
    ...(review.length ? ["### Review changed web behavior in Rune", "", ...review.map(r => "- " + r)] : []),
    "", "### Remaining native work (" + gaps.length + (gaps.length === 1 ? " area)" : " areas)"), "", ...gaps.map(g => "- " + g),
    ...(manual.length ? ["", "### Device and live service checks", "", ...manual.map(m => "- " + m)] : []),
    "", "This checks web inventory and named native tests. Changes inside an existing action still need behavioral review.", ""].join("\n");
  console.log(summary);
  if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, summary);
  if (process.env.GITHUB_ACTIONS && gaps.length) console.log("::warning::Desktop parity has " + gaps.length + " known gap(s). See the job summary.");
  if (errors.length || (process.argv.includes("--strict") && gaps.length)) process.exitCode = 1;
}
