import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { changelogBase, previousReleaseTag } from "./previous_release.mjs";

export const DEFAULT_MODELS = {
  stable: "claude-sonnet-5-5",
  nightly: "claude-haiku-5-5"
};

const ANTHROPIC_MESSAGES_URL = "https://api.anthropic.com/v1/messages";
const ANTHROPIC_VERSION = "2023-06-01";
const MAX_PULL_REQUESTS = 40;
const MAX_PR_BODY_CHARS = 1200;
const MAX_COMMIT_BODY_CHARS = 500;
const DEFAULT_TIMEOUT_MS = 60_000;

const STYLE_GUIDE = [
  "Match OperaLibre's CHANGELOG.md voice — concrete, plain-English sentences written from the user's or server owner's perspective:",
  "- Settings → Display offers eight Home Screen icons on iOS and Android. The choice applies to the device, and Classic restores the original icon. (#570)",
  "- Library rescans are faster on large libraries and on folders that hold many loose audiobooks. (#598)",
  "- Cover Grid goes through every cover in your library before it reuses one, remembers its place between sessions, and skips covers that fail to load. (#616)"
].join("\n");

function runCommand(program, args) {
  return execFileSync(program, args, {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    stdio: ["ignore", "pipe", "pipe"]
  }).trim();
}

export function collectCommits(previousRef, run = runCommand) {
  const range = previousRef ? `${previousRef}..HEAD` : "HEAD";
  const raw = run("git", ["log", "--reverse", "--no-merges", "--format=%h%x1f%s%x1f%b%x1e", range]);
  if (!raw) return [];
  return raw
    .split("\x1e")
    .map((entry) => entry.trim())
    .filter(Boolean)
    .map((entry) => {
      const [hash = "", subject = "", body = ""] = entry.split("\x1f");
      return {
        hash: hash.trim(),
        subject: subject.trim(),
        body: body.trim()
      };
    })
    .filter((commit) => commit.hash && commit.subject);
}

export function extractPrNumbers(commits, mergeSubjects = []) {
  const seen = new Set();
  for (const subject of mergeSubjects) {
    for (const match of subject.matchAll(/(?:Merge pull request #|\(#)(\d+)/g)) {
      seen.add(Number(match[1]));
    }
  }
  for (const commit of commits) {
    const text = `${commit.subject}\n${commit.body}`;
    for (const match of text.matchAll(/\(#(\d+)\)/g)) {
      seen.add(Number(match[1]));
    }
  }
  return [...seen];
}

export function collectMergeSubjects(previousRef, run = runCommand) {
  const range = previousRef ? `${previousRef}..HEAD` : "HEAD";
  const raw = run("git", ["log", "--reverse", "--merges", "--format=%s", range]);
  if (!raw) return [];
  return raw
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

export function fetchPullRequests(repository, prNumbers, run = runCommand, limit = MAX_PULL_REQUESTS) {
  if (!repository || !prNumbers.length) return [];
  const results = [];
  for (const number of prNumbers.slice(0, limit)) {
    try {
      const data = JSON.parse(run("gh", ["api", `repos/${repository}/pulls/${number}`]));
      results.push({
        number,
        title: String(data.title ?? "").trim(),
        body: String(data.body ?? "").trim().slice(0, MAX_PR_BODY_CHARS),
        labels: Array.isArray(data.labels)
          ? data.labels.map((label) => String(label?.name ?? "").trim()).filter(Boolean)
          : []
      });
    } catch {
      // Best-effort enrichment: commit subjects/bodies still provide ground truth.
    }
  }
  return results;
}

export function resolveModel(channel, env = process.env) {
  const channelOverride = channel === "stable" ? env.ANTHROPIC_STABLE_MODEL : env.ANTHROPIC_NIGHTLY_MODEL;
  return (channelOverride || env.ANTHROPIC_MODEL || DEFAULT_MODELS[channel] || DEFAULT_MODELS.nightly).trim();
}

export function buildPrompt({ channel, tag, previousRef, commits, pullRequests = [] }) {
  const isStable = channel === "stable";
  const structureRules = isStable
    ? [
        "Write polished, user-facing release notes for an OperaLibre stable release.",
        "If there are several notable changes, open with a brief 1-2 sentence overview paragraph.",
        "Group items under `### Added`, `### Changed`, `### Fixed` (omit empty sections), and add `### Upgrade notes` only if there are breaking changes, migrations, or new configuration requirements."
      ]
    : [
        "Write a concise, scannable summary of what changed in this OperaLibre nightly build.",
        "Prefer a short bullet list; only add `### Added` / `### Changed` / `### Fixed` subheadings if there are more than 8 user-facing items."
      ];

  const system = [
    ...structureRules,
    "Write in plain English for OperaLibre users and server owners — describe what people can do or what was fixed, not internal refactors.",
    "Strict grounding rules:",
    "- Only mention changes directly backed by the commits or pull requests provided below. Never invent features, settings, or PR numbers.",
    "- End each bullet with its PR reference `(#123)` when known, or `` (`shortsha`) `` when there is no PR number.",
    "- Omit pure CI, lint, formatting, dependency-lock, or test-only commits unless nothing user-facing changed (in which case include one brief maintenance bullet).",
    "- Do NOT include a top-level `## What's changed` heading, download links, or full changelog links; the caller adds those.",
    "- Keep the entire response under 6,000 characters.",
    "",
    STYLE_GUIDE
  ].join("\n");

  const commitLines = commits.map((commit) => {
    const body = commit.body ? `\n  ${commit.body.slice(0, MAX_COMMIT_BODY_CHARS).replace(/\n+/g, "\n  ")}` : "";
    return `- ${commit.subject} (${commit.hash})${body}`;
  });

  const sections = [
    `Release tag: ${tag}`,
    `Channel: ${channel}`,
    ...(previousRef ? [`Previous release: ${previousRef}`] : []),
    "",
    "Commits:",
    ...commitLines
  ];

  if (pullRequests.length) {
    sections.push("", "Pull request context:");
    for (const pr of pullRequests) {
      const labels = pr.labels.length ? ` [${pr.labels.join(", ")}]` : "";
      sections.push(`### #${pr.number}: ${pr.title}${labels}`);
      if (pr.body) sections.push(pr.body);
    }
  }

  return { system, user: sections.join("\n") };
}

export async function requestClaudeNotes({
  apiKey,
  model,
  system,
  user,
  fetchImpl = globalThis.fetch,
  timeoutMs = DEFAULT_TIMEOUT_MS
}) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const response = await fetchImpl(ANTHROPIC_MESSAGES_URL, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        "x-api-key": apiKey,
        "anthropic-version": ANTHROPIC_VERSION
      },
      body: JSON.stringify({
        model,
        max_tokens: 2048,
        system,
        messages: [{ role: "user", content: user }]
      }),
      signal: controller.signal
    });

    if (!response.ok) {
      const detail = await response.text().catch(() => "");
      throw new Error(`Anthropic API returned HTTP ${response.status}${detail ? `: ${detail.slice(0, 300)}` : ""}`);
    }

    const payload = await response.json();
    const text = (payload.content ?? [])
      .filter((block) => block?.type === "text" && typeof block.text === "string")
      .map((block) => block.text)
      .join("\n")
      .trim();

    if (!text) throw new Error("Anthropic API returned an empty release notes response.");
    return text;
  } finally {
    clearTimeout(timer);
  }
}

export function formatReleaseBody({ summary = "", commits, previousRef, repository, tag, footer = "" }) {
  const parts = ["## What's changed", ""];
  const commitLines = commits.map((commit) => `- ${commit.subject} (\`${commit.hash}\`)`);

  if (summary.trim()) {
    parts.push(summary.trim(), "");
    if (commitLines.length) {
      parts.push(
        "<details>",
        `<summary>Commits (${commitLines.length})</summary>`,
        "",
        ...commitLines,
        "</details>"
      );
    }
  } else if (commitLines.length) {
    parts.push(...commitLines);
  }

  if (previousRef && repository && tag) {
    parts.push("", `**Full changelog:** https://github.com/${repository}/compare/${previousRef}...${tag}`);
  }

  if (footer.trim()) {
    parts.push("", footer.trimEnd());
  }

  return `${parts.join("\n")}\n`;
}

export async function buildReleaseNotes({
  channel,
  tag,
  stableTag = "",
  repository,
  manualDescription = "",
  apiKey = "",
  model,
  previousRef,
  footer = "",
  run = runCommand,
  fetchImpl = globalThis.fetch,
  warn = (message) => console.error(`::warning::${message}`)
}) {
  const resolvedPreviousRef =
    previousRef !== undefined
      ? previousRef
      : (() => {
          const git = (args) => run("git", args);
          const previousTag = previousReleaseTag(git(["tag"]).split("\n"), { channel, tag, stableTag });
          return changelogBase(previousTag, git);
        })();

  const commits = collectCommits(resolvedPreviousRef, run);
  let summary = manualDescription.trim();

  if (!summary && apiKey.trim() && commits.length > 0) {
    const resolvedModel = model || resolveModel(channel);
    const mergeSubjects = collectMergeSubjects(resolvedPreviousRef, run);
    const prNumbers = extractPrNumbers(commits, mergeSubjects);
    const pullRequests = fetchPullRequests(repository, prNumbers, run);
    const { system, user } = buildPrompt({
      channel,
      tag,
      previousRef: resolvedPreviousRef,
      commits,
      pullRequests
    });
    try {
      summary = await requestClaudeNotes({
        apiKey: apiKey.trim(),
        model: resolvedModel,
        system,
        user,
        fetchImpl
      });
    } catch (error) {
      warn(`Claude release notes generation failed (${error.message}); falling back to commit list.`);
    }
  }

  return formatReleaseBody({
    summary,
    commits,
    previousRef: resolvedPreviousRef,
    repository,
    tag,
    footer
  });
}

async function main() {
  const channel = process.env.RELEASE_CHANNEL || "stable";
  const tag = process.env.RELEASE_TAG || "";
  const stableTag = process.env.STABLE_TAG || "";
  const repository = process.env.GITHUB_REPOSITORY || "";
  const manualDescription = process.env.RELEASE_DESCRIPTION || "";
  const apiKey = process.env.ANTHROPIC_API_KEY || "";
  const model = resolveModel(channel, process.env);
  const footer = existsSync("release/RELEASE_NOTES.md") ? readFileSync("release/RELEASE_NOTES.md", "utf8") : "";

  const body = await buildReleaseNotes({
    channel,
    tag,
    stableTag,
    repository,
    manualDescription,
    apiKey,
    model,
    footer
  });
  process.stdout.write(body);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  main().catch((error) => {
    console.error(error.message);
    process.exit(1);
  });
}
