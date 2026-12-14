import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { publishRelease } from "./publish_release.mjs";
import { changelogBase, previousReleaseTag } from "./previous_release.mjs";

const tag = "0.5.1-nightly.20260927.12";
const manifestName = "operalibre-manifest-v1.json";

function fixture(t, failure) {
  const assets = mkdtempSync(path.join(tmpdir(), "operalibre-publish-test-"));
  t.after(() => rmSync(assets, { recursive: true, force: true }));
  const manifest = JSON.stringify({ payload: JSON.stringify({ version: tag, build: "original" }) });
  writeFileSync(path.join(assets, manifestName), manifest);
  writeFileSync(path.join(assets, "package.tar.gz"), "original package");
  const releases = new Map();
  let tagCommit;
  const mutations = [];
  const finish = (operation) => {
    mutations.push(operation);
    if (operation === failure) {
      failure = undefined;
      throw new Error(`Interrupted after ${operation}`);
    }
    return "";
  };
  const run = (program, args) => {
    if (program === "git") {
      if (args[0] === "rev-parse") return args[1] === "HEAD" ? "source-sha" : tagCommit;
      if (args[0] === "tag" && args[1] === "--list") return tagCommit ? tag : "";
      if (args[0] === "tag") { tagCommit = "source-sha"; return finish("tag"); }
      if (args.includes("push")) {
        assert.deepEqual(args.slice(0, -1), [
          "-c", "credential.helper=", "-c", "credential.https://github.com.helper=!gh auth git-credential",
          "push", "origin"
        ]);
        assert.ok(args.at(-1).startsWith("refs/tags/"));
        return finish("push");
      }
    }
    if (program === process.execPath && args[1] === "verify-manifest") {
      assert.ok(readFileSync(args[2], "utf8"));
      return ""; // Signature validation has its own real-key tests.
    }
    if (program === "gh" && args[0] === "api") {
      const name = args[1].split("/").at(-1);
      const release = releases.get(name);
      if (release) return JSON.stringify(release);
      throw Object.assign(new Error("Missing release"), { stderr: "gh: Not Found (HTTP 404)" });
    }
    if (program === "gh" && args[0] === "release") {
      const [, operation, name] = args;
      const option = (flag) => args[args.indexOf(flag) + 1];
      if (operation === "create") {
        assert.equal(releases.has(name), false);
        releases.set(name, { draft: args.includes("--draft"), prerelease: args.includes("--prerelease"), files: {} });
      } else if (operation === "upload") {
        const release = releases.get(name);
        assert.ok(release);
        if (name !== "nightly" && name.includes("-nightly.")) assert.equal(release.draft, true, "published nightly assets must never be replaced");
        for (const file of args.slice(3, args.indexOf("--clobber"))) {
          release.files[path.basename(file)] = readFileSync(file, "utf8");
        }
      } else if (operation === "edit") {
        if (args.includes("--draft=false")) releases.get(name).draft = false;
      } else if (operation === "download") {
        writeFileSync(path.join(option("--dir"), manifestName), releases.get(name).files[manifestName]);
        return "";
      } else throw new Error(`Unexpected gh operation: ${operation}`);
      return finish(`${operation}:${name}`);
    } else throw new Error(`Unexpected command: ${program} ${args.join(" ")}`);
  };
  return { options: { repository: "owner/repo", tag, channel: "nightly", assets, notes: "notes.md" },
    run, releases, mutations, manifest };
}

test("nightly packages stay draft until complete, and the feed uses published bytes", (t) => {
  const { options, run, releases, manifest } = fixture(t);
  publishRelease(options, run);
  assert.equal(releases.get(tag).draft, false);
  assert.equal(releases.get(tag).prerelease, true);
  assert.equal(releases.get("nightly").files[manifestName], manifest);
});

for (const step of ["push", `create:${tag}`, `upload:${tag}`, `edit:${tag}`, "create:nightly", "upload:nightly"]) {
  test(`publication resumes after an interruption at ${step}`, (t) => {
    const { options, run, releases, mutations, manifest } = fixture(t, step);
    assert.throws(() => publishRelease(options, run), /Interrupted/);
    const published = releases.get(tag)?.draft === false;
    mutations.length = 0;
    const rebuilt = JSON.stringify({ payload: JSON.stringify({ version: tag, build: "rebuilt" }) });
    writeFileSync(path.join(options.assets, manifestName), rebuilt);
    publishRelease(options, run);
    assert.equal(releases.get(tag).draft, false);
    assert.equal(releases.get("nightly").files[manifestName], published ? manifest : rebuilt);
    if (published) assert.ok(!mutations.some((entry) => entry.endsWith(`:${tag}`)));
  });
}

test("API outages do not get treated as a missing release", (t) => {
  const { options, run, mutations } = fixture(t);
  assert.throws(() => publishRelease(options, (program, args) => {
    if (program === "gh" && args[0] === "api") throw Object.assign(new Error("Unavailable"), { stderr: "HTTP 503" });
    return run(program, args);
  }), /Unavailable/);
  assert.deepEqual(mutations, ["tag", "push"]);
});

test("a tag left by another commit cannot be overwritten", (t) => {
  const { options, run, mutations } = fixture(t);
  assert.throws(() => publishRelease(options, (program, args) => {
    if (program === "git" && args[1] === "--list") return tag;
    if (program === "git" && args[1] === `${tag}^{commit}`) return "other-sha";
    return run(program, args);
  }), /different commit/);
  assert.deepEqual(mutations, []);
});

test("stable rebuilds retain the existing release upload path", (t) => {
  const { options, run, releases, mutations } = fixture(t);
  releases.set("0.5.0", { prerelease: false, draft: false, files: {} });
  publishRelease({ ...options, tag: "0.5.0", channel: "stable" }, run);
  assert.deepEqual(mutations, ["tag", "push", "upload:0.5.0", "edit:0.5.0"]);
  assert.equal(releases.has("nightly"), false);
});

test("retried nightly notes compare against the preceding nightly or stable baseline", () => {
  const previous = "0.5.1-nightly.20260926.11";
  for (const [tags, expected] of [
    [[tag, previous, "0.5.0"], previous],
    [[tag, "0.5.0"], "0.5.0"],
    [[previous, "0.5.0"], previous]
  ]) {
    const result = previousReleaseTag(tags, { channel: "nightly", tag, stableTag: "0.5.0" });
    assert.equal(result, expected);
  }
});

test("stable changelogs compare numeric versions without favoring a v prefix", () => {
  const tags = ["v0.1.0", "0.4.9", "0.4.10", "0.4.11", "v0.4.11", "0.5.0", "readalong-sync-v1.0.1"];
  assert.equal(previousReleaseTag(tags, { channel: "stable", tag: "0.4.11" }), "0.4.10");
  assert.equal(previousReleaseTag([...tags, "v0.4.12"], { channel: "stable", tag: "0.5.0" }), "v0.4.12");
  assert.equal(previousReleaseTag(tags, { channel: "stable", tag: "v0.1.0" }), "");
});

test("nightly baselines normalize prefixes and sort run numbers numerically", () => {
  const tags = ["v0.1.0-nightly.20260926.99", "v0.5.1-nightly.20260927.9",
    "0.5.1-nightly.20260927.11", tag, `v${tag}`];
  assert.equal(previousReleaseTag(tags, { channel: "nightly", tag, stableTag: "0.5.0" }), "0.5.1-nightly.20260927.11");
});

test("changelogs start from the rewritten copy of an unreachable release", (t) => {
  const repo = mkdtempSync(path.join(tmpdir(), "operalibre-changelog-test-"));
  t.after(() => rmSync(repo, { recursive: true, force: true }));
  const git = (args) => execFileSync("git", ["-c", "user.name=Test", "-c", "user.email=test@example.invalid",
    "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false", ...args], { cwd: repo, encoding: "utf8" }).trim();
  const release = (version) => {
    writeFileSync(path.join(repo, "version"), version);
    git(["add", "version"]);
    git(["commit", "--quiet", "--message", version]);
    git(["tag", version]);
  };
  git(["init", "--quiet"]);
  release("0.1.0");
  release("0.2.0");
  release("0.3.0");
  assert.equal(changelogBase("0.2.0", git), "0.2.0");
  assert.equal(changelogBase("", git), "");

  // Same trees under new hashes, as a re-signed history has; 0.3.0 is dropped.
  const first = git(["commit-tree", "0.1.0^{tree}", "-m", "0.1.0 rewritten"]);
  const second = git(["commit-tree", "0.2.0^{tree}", "-p", first, "-m", "0.2.0 rewritten"]);
  git(["reset", "--quiet", "--hard", second]);
  assert.equal(changelogBase("0.1.0", git), first);
  assert.equal(changelogBase("0.2.0", git), second);
  assert.throws(() => changelogBase("0.3.0", git), /No commit in this history matches release 0\.3\.0/);
});
