import { readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { failed, folder, played } from "./blood.mjs";

const NAME = "owner/repo", MANIFEST = "operalibre-manifest-v1.json";
const today = () => new Date().toISOString().slice(0, 10).replaceAll("-", "");

export function releasePlan(options, api, paginate) {
  const { event, channel, branch, sha, tag, run, date, sourceNightly, sourceSha } = options;
  const there = (text) => date ? text.replaceAll(`nightly.${today()}.`, `nightly.${date}.`) : text;   // The program's day is today's.
  const here = (text) => date ? text.replaceAll(`nightly.${date}.`, `nightly.${today()}.`) : text;
  const output = path.join(folder(), "output"); writeFileSync(output, "");
  // Only a nightly is ever started by the clock, and the program takes that for granted.
  const env = { GITHUB_REPOSITORY: NAME, GITHUB_OUTPUT: output, RELEASE_EVENT: channel === "stable" ? "workflow_dispatch" : event, RELEASE_CHANNEL: channel, GITHUB_REF: branch, GITHUB_SHA: sha,
    REQUESTED_TAG: tag, GITHUB_RUN_NUMBER: run, SOURCE_NIGHTLY: sourceNightly, SOURCE_SHA: sourceSha };
  let thrown;
  const answer = (program, args) => {
    try {
      const route = (args[1] === "--paginate" ? args[2] : args[1]).slice(`repos/${NAME}/`.length);
      if (program !== "gh" || args[0] !== "api") throw new Error(`unexpected: ${program} ${args.join(" ")}`);
      if (args[1] !== "--paginate") return here(JSON.stringify(api(there(route))));
      return paginate(route.replace("?per_page=100", "")).map((item) => here(JSON.stringify(route.startsWith("tags") ? { name: item.name }
        : { tag_name: item.tag_name, draft: item.draft ?? null, prerelease: item.prerelease ?? null, published_at: item.published_at ?? null,
          assets: (item.assets ?? []).filter((asset) => asset.name === MANIFEST).map(({ name, digest, state }) => ({ name, digest, state })) }))).join("\n");
    } catch (error) { thrown = error; throw error; }
  };
  for (const key of Object.keys(env)) if (env[key] === undefined) delete env[key];
  const done = played(["resolve-release"], { env, cwd: folder(), answer });
  if (thrown && done.status === 0) throw new Error("the program went on after a failed request");
  failed(done);
  const plan = Object.fromEntries(there(readFileSync(output, "utf8")).trimEnd().split("\n").map((line) => [line.slice(0, line.indexOf("=")), line.slice(line.indexOf("=") + 1)]));
  for (const key of ["publish", "tag_exists", "nightly_needed"]) plan[key] = { true: true, false: false }[plan[key]];
  return plan;
}

export function resolveRelease({ channel, tag, stableTag, date, run, sourceNightly }) {
  const stable = { tag_name: stableTag, draft: false, prerelease: false };
  return releasePlan({ channel, tag, date, run, sourceNightly, event: "workflow_dispatch", branch: "refs/heads/main", sha: "a" },
    (route) => route.startsWith("releases/tags/") ? { tag_name: sourceNightly, draft: false, prerelease: true } : route.startsWith("commits/") ? { sha: "a" } : stable,
    (route) => route === "releases" && stableTag ? [stable] : []).tag;
}

export function changesNightly(comparison) {
  const stable = { tag_name: "0.1.0", draft: false, prerelease: false };
  const nightly = { tag_name: "0.1.1-nightly.20200101.1", draft: false, prerelease: true, published_at: "2020-01-01T00:00:00Z",
    assets: [{ name: MANIFEST, state: "uploaded", digest: "sha256:1" }] };
  return releasePlan({ channel: "nightly", event: "repository_dispatch", branch: "refs/heads/main", sha: "a", run: 1 },
    (route) => route === "releases/latest" ? stable : comparison, (route) => route === "releases" ? [stable, nightly, { ...nightly, tag_name: "nightly" }] : []).publish;
}
