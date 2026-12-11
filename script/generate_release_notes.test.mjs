import assert from "node:assert/strict";
import test from "node:test";
import {
  DEFAULT_MODELS,
  buildReleaseNotes,
  extractPrNumbers,
  resolveModel
} from "./generate_release_notes.mjs";

function makeRunner({ logOutput = "", mergeLogOutput = "", prs = {} } = {}) {
  const calls = [];
  const run = (program, args) => {
    calls.push({ program, args });
    if (program === "git" && args[0] === "log") {
      return args.includes("--merges") ? mergeLogOutput : logOutput;
    }
    if (program === "gh" && args[0] === "api") {
      const match = args[1].match(/\/pulls\/(\d+)$/);
      if (match && prs[match[1]]) return JSON.stringify(prs[match[1]]);
      throw new Error("HTTP 404");
    }
    throw new Error(`Unexpected command: ${program} ${args.join(" ")}`);
  };
  return { run, calls };
}

const sampleLog = [
  "abc1234\x1fAdd Kobo export (#592)\x1fPackages EPUB + audio.\x1e",
  "def5678\x1fFix cover grid caching (#616)\x1f\x1e"
].join("\n");

test("extractPrNumbers collects unique PR numbers from merge commits, subjects, and bodies", () => {
  const numbers = extractPrNumbers(
    [
      { hash: "a1", subject: "Fix sync (#101)", body: "Follow-up to (#101) and (#99)" },
      { hash: "b2", subject: "Polish UI (#102)", body: "" }
    ],
    ["Merge pull request #661 from DonovanMontoya/fix/library-reader-ui", "Merge pull request #101 from user/branch"]
  );
  assert.deepEqual(numbers, [661, 101, 99, 102]);
});

test("resolveModel respects channel defaults and env overrides", () => {
  assert.equal(resolveModel("stable", {}), DEFAULT_MODELS.stable);
  assert.equal(resolveModel("nightly", {}), DEFAULT_MODELS.nightly);
  assert.equal(resolveModel("stable", { ANTHROPIC_MODEL: "claude-custom" }), "claude-custom");
  assert.equal(
    resolveModel("stable", { ANTHROPIC_MODEL: "claude-custom", ANTHROPIC_STABLE_MODEL: "claude-stable" }),
    "claude-stable"
  );
  assert.equal(
    resolveModel("nightly", { ANTHROPIC_MODEL: "claude-custom", ANTHROPIC_NIGHTLY_MODEL: "claude-nightly" }),
    "claude-nightly"
  );
});

test("manual release_notes skips Claude and keeps commits in a details block", async () => {
  const { run } = makeRunner({ logOutput: sampleLog });
  let fetched = false;
  const body = await buildReleaseNotes({
    channel: "stable",
    tag: "v0.6.0",
    previousRef: "v0.5.0",
    repository: "DonovanMontoya/OperaLibre",
    manualDescription: "Hand-written release highlights.",
    apiKey: "sk-ant-test",
    footer: "## Downloads\n\nDownload links here.",
    run,
    fetchImpl: async () => {
      fetched = true;
      throw new Error("should not be called");
    }
  });

  assert.equal(fetched, false);
  assert.match(body, /^## What's changed\n\nHand-written release highlights\.\n\n<details>/);
  assert.match(body, /<summary>Commits \(2\)<\/summary>/);
  assert.match(body, /- Add Kobo export \(#592\) \(`abc1234`\)/);
  assert.match(body, /\*\*Full changelog:\*\* https:\/\/github\.com\/DonovanMontoya\/OperaLibre\/compare\/v0\.5\.0\.\.\.v0\.6\.0/);
  assert.match(body, /## Downloads\n\nDownload links here\.\n$/);
});

test("nightly release calls Claude Haiku 5.5 with PR context and formats output", async () => {
  const { run } = makeRunner({
    logOutput: sampleLog,
    prs: {
      592: { title: "Add Send to Kobo", body: "Exports synced EPUBs.", labels: [{ name: "feature" }] },
      616: { title: "Fix cover grid", body: "Remembers position.", labels: [] }
    }
  });

  let capturedRequest;
  const body = await buildReleaseNotes({
    channel: "nightly",
    tag: "0.6.0-nightly.20261211.1",
    previousRef: "0.6.0-nightly.20261210.1",
    repository: "DonovanMontoya/OperaLibre",
    apiKey: "sk-ant-test",
    footer: "## Downloads",
    run,
    fetchImpl: async (url, init) => {
      capturedRequest = { url, headers: init.headers, body: JSON.parse(init.body) };
      return {
        ok: true,
        status: 200,
        json: async () => ({
          content: [{ type: "text", text: "- Readers can now send synced books to Kobo. (#592)\n- Fixed Cover Grid caching. (#616)" }]
        })
      };
    }
  });

  assert.equal(capturedRequest.url, "https://api.anthropic.com/v1/messages");
  assert.equal(capturedRequest.headers["x-api-key"], "sk-ant-test");
  assert.equal(capturedRequest.body.model, DEFAULT_MODELS.nightly);
  assert.match(capturedRequest.body.messages[0].content, /### #592: Add Send to Kobo \[feature\]/);
  assert.match(body, /Readers can now send synced books to Kobo\. \(#592\)/);
  assert.match(body, /<details>\n<summary>Commits \(2\)<\/summary>/);
});

test("stable release uses Sonnet 5.5, discovers merge-commit PRs, and includes style guidance", async () => {
  const { run } = makeRunner({
    logOutput: "def5678\x1fFix library reader layout\x1f\x1e",
    mergeLogOutput: "Merge pull request #661 from DonovanMontoya/fix/library-reader-ui",
    prs: {
      661: { title: "Fix library reader UI", body: "Keeps the reader controls aligned.", labels: [{ name: "bug" }] }
    }
  });
  let capturedBody;
  await buildReleaseNotes({
    channel: "stable",
    tag: "v0.6.0",
    previousRef: "v0.5.0",
    repository: "DonovanMontoya/OperaLibre",
    apiKey: "sk-ant-test",
    run,
    fetchImpl: async (_url, init) => {
      capturedBody = JSON.parse(init.body);
      return {
        ok: true,
        status: 200,
        json: async () => ({ content: [{ type: "text", text: "### Fixed\n- Library reader controls stay aligned. (#661)" }] })
      };
    }
  });

  assert.equal(capturedBody.model, DEFAULT_MODELS.stable);
  assert.match(capturedBody.system, /OperaLibre stable release/);
  assert.match(capturedBody.system, /CHANGELOG\.md voice/);
  assert.match(capturedBody.messages[0].content, /### #661: Fix library reader UI \[bug\]/);
});

test("missing API key falls back cleanly to plain commit list", async () => {
  const { run } = makeRunner({ logOutput: sampleLog });
  const warnings = [];
  const body = await buildReleaseNotes({
    channel: "nightly",
    tag: "0.6.0-nightly.20261211.1",
    previousRef: "0.6.0-nightly.20261210.1",
    repository: "DonovanMontoya/OperaLibre",
    apiKey: "",
    footer: "## Downloads",
    run,
    warn: (message) => warnings.push(message)
  });

  assert.equal(warnings.length, 0);
  assert.doesNotMatch(body, /<details>/);
  assert.match(body, /^## What's changed\n\n- Add Kobo export \(#592\) \(`abc1234`\)/);
});

test("API error emits a warning and falls back to plain commit list", async () => {
  const { run } = makeRunner({ logOutput: sampleLog });
  const warnings = [];
  const body = await buildReleaseNotes({
    channel: "stable",
    tag: "v0.6.0",
    previousRef: "v0.5.0",
    repository: "DonovanMontoya/OperaLibre",
    apiKey: "sk-ant-test",
    footer: "## Downloads",
    run,
    warn: (message) => warnings.push(message),
    fetchImpl: async () => ({
      ok: false,
      status: 529,
      text: async () => "overloaded"
    })
  });

  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /HTTP 529/);
  assert.doesNotMatch(body, /<details>/);
  assert.match(body, /- Add Kobo export \(#592\) \(`abc1234`\)/);
});
