import { mkdirSync, mkdtempSync, symlinkSync, writeFileSync } from "node:fs";
import path from "node:path";
import { checkout, failed, played } from "./blood.mjs";
import { privateKeyFromSeed, signEnvelope } from "./release_signing.mjs";

const NAME = "operalibre-manifest-v1.json", KEY = privateKeyFromSeed(Buffer.from([...Array(32).keys()]).toString("base64"));

// The test's manifest is not signed and leaves that check out. The program does not, so it gets a signed one with the same
// version, and the test gets its own back when that one is uploaded.
export function publishRelease({ repository, tag, channel, assets }, run) {
  const cwd = checkout({ "release/update-trust.json": JSON.stringify({ rootKeys: [KEY.pub], rotations: [] }), "release/RELEASE_BODY.md": "" });
  symlinkSync(assets, path.join(cwd, "release-assets"));
  const own = new Map(); let last;
  const answer = (program, args, files, written) => {
    const at = args.indexOf("--dir"), given = [...args], feed = mkdtempSync(path.join(cwd, "feed-"));
    if (at > 0) given[at + 1] = feed;
    for (const [index, arg] of given.entries()) {
      if (arg.startsWith("release-assets/")) given[index] = path.join(assets, path.basename(arg));
      else if (own.has(files[arg])) { given[index] = path.join(feed, path.basename(arg)); writeFileSync(given[index], own.get(files[arg])); }
      else if (path.basename(arg) === NAME && arg.includes("/")) throw (last = new Error(`uploaded something else: ${arg}`));
    }
    let out;
    try { out = run(program, given); } catch (error) { last = error; throw error; }
    if (at > 0) {
      const original = readBack(path.join(feed, NAME));
      const payload = JSON.stringify({ type: "manifest", schema: 1, packages: [], ...JSON.parse(JSON.parse(original).payload) });
      written[NAME] = JSON.stringify({ payload, signatures: [signEnvelope(KEY, "manifest", payload)], roots: [] });
      own.set(written[NAME], original);
    }
    return out;
  };
  const done = played(["publish"], { cwd, answer, env: { GITHUB_REPOSITORY: repository, RELEASE_TAG: tag, RELEASE_CHANNEL: channel } });
  if (last && done.status === 0 && !String(last.stderr).includes("(HTTP 404)")) throw new Error("the program went on after a failed command");
  failed(done);
}
import { readFileSync } from "node:fs";
const readBack = (file) => readFileSync(file, "utf8");
