import { spawn } from "node:child_process";
import { existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { checkout, failed, folder, played } from "./blood.mjs";
export { DEFAULT_MODELS } from "./original/generate_release_notes.mjs";

const API = "https://api.anthropic.com";
// Stands in for the API: takes down what it is asked, and answers what is in a file.
function api() {
  const place = folder(), port = path.join(place, "port");
  const server = spawn(process.execPath, ["-e", `
    const { writeFileSync, readFileSync, existsSync, renameSync } = require("node:fs"), place = ${JSON.stringify(place)};
    require("node:http").createServer((q, r) => { let body = ""; q.setEncoding("utf8"); q.on("data", (part) => body += part); q.on("end", () => {
      writeFileSync(place + "/asked", JSON.stringify({ url: q.url, method: q.method, headers: q.headers, body }));
      const { status, text } = existsSync(place + "/reply") ? JSON.parse(readFileSync(place + "/reply", "utf8")) : { status: 599, text: "" };
      r.writeHead(status); r.end(text); }); }).listen(0, "127.0.0.1", function () { writeFileSync(place + "/part", String(this.address().port)); renameSync(place + "/part", place + "/port"); });
  `], { stdio: "ignore" });
  while (!existsSync(port)) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 5);
  return { url: `http://127.0.0.1:${readFileSync(port, "utf8")}`, asked: path.join(place, "asked"), reply: path.join(place, "reply"), stop: () => server.kill() };
}

function notes({ channel, tag, repository, manualDescription = "", apiKey = "", previousRef, footer, run, env = {} }) {
  const here = api(), cwd = checkout(footer === undefined ? {} : { "release/RELEASE_NOTES.md": footer });
  if (footer === undefined) rmSync(path.join(cwd, "release/RELEASE_NOTES.md"), { force: true });
  const answer = (program, args) => {
    if (program !== "git") return run(program, args);
    if (args[0] === "tag") return previousRef;
    if (args[0] === "rev-parse") return args[1].endsWith("^{commit}") ? "c" : "t";
    return args.includes("--format=%H %T") ? "c t" : run(program, args);
  };
  const step = () => played(["release-notes"], { cwd, answer, env: { RELEASE_CHANNEL: channel, RELEASE_TAG: tag, GITHUB_REPOSITORY: repository,
    RELEASE_DESCRIPTION: manualDescription, ANTHROPIC_API_KEY: apiKey, ANTHROPIC_BASE_URL: here.url, ...env } });
  return { here, step };
}
const asked = (here) => existsSync(here.asked) ? JSON.parse(readFileSync(here.asked, "utf8")) : undefined;

export async function buildReleaseNotes(options) {
  const { here, step } = notes(options);
  try {
    let done = step();
    const request = asked(here);
    if (request) {
      const reply = await options.fetchImpl(`${API}${request.url}`, { method: request.method, headers: request.headers, body: request.body });
      writeFileSync(here.reply, JSON.stringify({ status: reply.status, text: reply.ok ? JSON.stringify(await reply.json()) : await reply.text() }));
      done = step();
    }
    const body = failed(done);
    for (const line of done.stderr.split("\n").filter(Boolean)) options.warn ? options.warn(line) : process.stderr.write(`${line}\n`);
    return body;
  } finally { here.stop(); }
}

const one = { tag: "v0.6.0", previousRef: "v0.5.0", repository: "o/r", apiKey: "k" };
export function extractPrNumbers(commits, mergeSubjects = []) {
  const numbers = [];
  const { here, step } = notes({ ...one, channel: "stable", run: (program, args) => {
    if (program === "gh") { numbers.push(Number(args[1].split("/").at(-1))); throw new Error("none"); }
    return args.includes("--merges") ? mergeSubjects.join("\n") : commits.map(({ hash, subject, body }) => `${hash}\x1f${subject}\x1f${body}\x1e`).join("\n");
  } });
  try { failed(step()); return numbers; } finally { here.stop(); }
}
export function resolveModel(channel, env) {
  const { here, step } = notes({ ...one, channel, ...(channel === "nightly" ? { tag: "0.6.0-nightly.20261211.1", previousRef: "0.6.0-nightly.20261210.1" } : {}), env,
    run: (_, args) => args.includes("--merges") ? "" : "a\x1fb\x1f\x1e" });
  try { failed(step()); return JSON.parse(asked(here).body).model; } finally { here.stop(); }
}
