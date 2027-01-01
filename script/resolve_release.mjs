import { execFileSync } from "node:child_process";
import { appendFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const STABLE = /^v?(\d+)\.(\d+)\.(\d+)$/;
const NIGHTLY = /^v?(\d+\.\d+\.\d+)-nightly\.\d{8}\.\d+$/;
// Paths that never reach a nightly's server, launcher or web packages. A
// scheduled nightly is skipped when every change since the last one is here.
const NOT_IN_NIGHTLY = [
  /^apps\/web\/(ios|android)\//,
  /^apps\/macos\//,
  /^Package\.swift$/,
  /^share-broker\//,
  /^com-operalibre-site\//,
  /^docs\//,
  /^verification\//,
  // No nightly has a package with the Blood versions in it.
  /^(apps\/[a-z]+|share-broker|script)-blood\//,
  /^script\/ci\/[^/]+\.py$/,
  // The release workflows hold packaging steps, so they still count.
  /^\.github\/(?!workflows\/(build-release|release)\.yml$)/,
  /^(AGENTS|CHANGELOG|CONTRIBUTING|README)\.md$/
];
// GitHub's compare API lists at most 300 files.
const COMPARE_FILE_LIMIT = 300;

export function resolveRelease({ channel, tag = "", stableTag, date, run, sourceNightly = "" }) {
  if (!["stable", "nightly"].includes(channel)) throw new Error("Unknown release channel.");
  if (sourceNightly && (channel !== "stable" || !NIGHTLY.test(sourceNightly))) {
    throw new Error("Only a stable release can promote an immutable nightly tag.");
  }
  const match = stableTag?.match(STABLE);
  const next = match ? `${match[1]}.${match[2]}.${Number(match[3]) + 1}` : "0.1.0";
  if (channel === "nightly") {
    if (tag) throw new Error("Nightly tags are generated; leave tag blank.");
    if (!match) throw new Error("Publish a stable release before enabling nightlies.");
    if (!/^\d{8}$/.test(date) || !/^[1-9]\d*$/.test(String(run))) throw new Error("Invalid nightly build identifier.");
    return `${next}-nightly.${date}.${run}`;
  }
  const result = tag.trim() || (sourceNightly ? sourceNightly.match(NIGHTLY)[1] : next);
  if (!STABLE.test(result)) throw new Error("Stable release tags must be semantic versions such as 0.5.0.");
  return result;
}

export function compareStableTags(left, right) {
  const a = left.match(STABLE).slice(1).map(Number);
  const b = right.match(STABLE).slice(1).map(Number);
  return a[0] - b[0] || a[1] - b[1] || a[2] - b[2];
}

export function releasePlan(options, api, paginate) {
  const { event, channel, branch, sha, sourceNightly = "", sourceSha = "" } = options;
  if (sourceSha && (channel !== "nightly" || !/^[a-f0-9]{40}$/.test(sourceSha))) {
    throw new Error("Only a nightly release can use an explicit source commit SHA.");
  }
  if (branch !== "refs/heads/main") {
    throw new Error("Releases must be dispatched from main.");
  }
  // Keep stable's next-patch behavior even if GitHub's latest pointer names
  // an older release. Failed API requests still abort rather than picking 0.1.0.
  const releases = paginate("releases");
  const stableReleases = releases.filter((release) => !release.draft && !release.prerelease && STABLE.test(release.tag_name));
  const highestStable = stableReleases.sort((a, b) => compareStableTags(b.tag_name, a.tag_name))[0];
  const stable = highestStable ? api("releases/latest") : undefined;
  if (stable && !STABLE.test(stable.tag_name)) throw new Error("GitHub's latest release must be a stable server release.");
  const tag = resolveRelease({ ...options, stableTag: highestStable?.tag_name });
  let ref = sourceSha || sha;
  const exists = paginate("tags").some((item) => item.name === tag);
  if (channel === "stable") {
    if (sourceNightly) {
      const release = api(`releases/tags/${sourceNightly}`);
      if (release.draft || !release.prerelease) throw new Error("The source nightly must be published.");
      ref = api(`commits/${sourceNightly}`).sha;
      if (exists && api(`commits/${tag}`).sha !== ref) throw new Error("The stable tag points at a different commit.");
    } else if (exists) ref = api(`commits/${tag}`).sha;
  } else if (exists && api(`commits/${tag}`).sha !== ref) {
    throw new Error("The nightly tag points at a different commit.");
  }
  let publish = true;
  if (channel === "nightly" && event === "repository_dispatch") {
    const previous = releases
      .filter((release) => !release.draft && release.prerelease && NIGHTLY.test(release.tag_name))
      .sort((a, b) => Date.parse(b.published_at) - Date.parse(a.published_at))[0];
    if (previous && nightlyFeedMatches(releases.find((release) => release.tag_name === "nightly"), previous)) {
      publish = changesNightly(api(`compare/${previous.tag_name}...${ref}`));
    }
  }
  // Historical rebuilds must not move the nightly feed back to older code.
  const nightlyNeeded = channel === "stable" && (!highestStable || compareStableTags(tag, highestStable.tag_name) >= 0);
  return { tag, ref, channel, publish, tag_exists: exists, stable_tag: stable?.tag_name ?? "", nightly_needed: nightlyNeeded };
}

export function changesNightly(comparison) {
  if (comparison.status === "identical") return false;
  const files = comparison.files;
  if (!Array.isArray(files) || files.length === 0 || files.length >= COMPARE_FILE_LIMIT) return true;
  return files.some((file) => [file.filename, file.previous_filename]
    .some((name) => name && !NOT_IN_NIGHTLY.some((pattern) => pattern.test(name))));
}

export function nightlyFeedMatches(feed, release) {
  const manifest = (candidate) => candidate?.assets?.find((asset) => asset.name === "operalibre-manifest-v1.json" && asset.state === "uploaded");
  const digest = manifest(release)?.digest;
  return Boolean(feed && !feed.draft && feed.prerelease && digest && manifest(feed)?.digest === digest);
}

function main() {
  const repository = process.env.GITHUB_REPOSITORY;
  // A comparison carries every changed file's patch, and full release objects
  // grow quickly too: both pass execFileSync's default 1 MiB output limit.
  const maxBuffer = 64 * 1024 * 1024;
  const api = (route) => JSON.parse(execFileSync("gh", ["api", `repos/${repository}/${route}`], { encoding: "utf8", maxBuffer }));
  const paginate = (route) => {
    const fields = route === "tags" ? ".[] | {name} | @json"
      : '.[] | {tag_name, draft, prerelease, published_at, assets: [.assets[] | select(.name == "operalibre-manifest-v1.json") | {name, digest, state}]} | @json';
    const output = execFileSync("gh", ["api", "--paginate", `repos/${repository}/${route}?per_page=100`, "--jq", fields], { encoding: "utf8", maxBuffer }).trim();
    return output ? output.split("\n").map((line) => JSON.parse(line)) : [];
  };
  const event = process.env.RELEASE_EVENT || process.env.GITHUB_EVENT_NAME;
  const plan = releasePlan({
    event,
    channel: event === "repository_dispatch" ? "nightly" : process.env.RELEASE_CHANNEL || "stable",
    branch: process.env.GITHUB_REF,
    sha: process.env.GITHUB_SHA,
    tag: process.env.REQUESTED_TAG,
    date: new Date().toISOString().slice(0, 10).replaceAll("-", ""),
    run: process.env.GITHUB_RUN_NUMBER,
    sourceNightly: process.env.SOURCE_NIGHTLY || "",
    sourceSha: process.env.SOURCE_SHA || ""
  }, api, paginate);
  for (const [key, value] of Object.entries(plan)) {
    appendFileSync(process.env.GITHUB_OUTPUT, `${key}=${value}\n`);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
