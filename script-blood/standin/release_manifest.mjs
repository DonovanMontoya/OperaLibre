import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { checkout, failed, folder, tools } from "./blood.mjs";

function manifest({ assets, version, tag, repository, notes = "", policy = {}, release, compatibility, stableVersion }) {
  const cwd = checkout({ "release/update-policy.json": JSON.stringify(policy), "notes.md": notes });
  const args = ["manifest", "--assets", assets, "--version", version, "--tag", tag, "--repository", repository, "--notes", "notes.md", "--output", "out.json"];
  if (release) { writeFileSync(path.join(cwd, "sync.json"), JSON.stringify(release)); args.push("--sync-release", "sync.json"); }
  if (compatibility) { writeFileSync(path.join(cwd, "compat.json"), JSON.stringify(compatibility)); args.push("--compatibility", "compat.json"); }
  if (stableVersion) args.push("--stable-version", stableVersion);
  failed(tools(args, { cwd }));
  return JSON.parse(readFileSync(path.join(cwd, "out.json"), "utf8"));
}
// A manifest without a server is refused, so there is one that is taken out again.
function some(version) {
  const at = folder(), assets = path.join(at, "assets"), platform = "linux-x64", root = `operalibre-${version}-combined-${platform}`;
  mkdirSync(assets); mkdirSync(path.join(at, root));
  writeFileSync(path.join(at, root, "UPDATE.json"), JSON.stringify({ schemaVersion: 1, version, platform }));
  execFileSync("tar", ["-czf", path.join(assets, `${root}.tar.gz`), root], { cwd: at });
  return assets;
}
export const releasePackages = async (options) => manifest(options).packages;
export const syncAddonPackages = (release) => manifest({ assets: some("1.2.3"), version: "1.2.3", tag: "1.2.3", repository: "o/r", release }).packages.slice(1);
export const manifestPayload = ({ packages, published, ...options }) => ({ ...manifest({ assets: some(options.version), ...options }), published, packages });
