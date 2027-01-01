import { failed, folder, played } from "./blood.mjs";

// Which release came before: its commit is in this history, so its own name is the answer.
export function previousReleaseTag(tags, { channel, tag, stableTag = "" }) {
  return ask({ RELEASE_CHANNEL: channel, RELEASE_TAG: tag, STABLE_TAG: stableTag }, tags,
    (args) => args[0] === "log" ? "c t" : args[1].endsWith("^{commit}") ? "c" : "t");
}
export const changelogBase = (tag, git) => ask({ RELEASE_CHANNEL: "stable", RELEASE_TAG: "99999.0.0" }, [tag], git);

function ask(env, tags, git) {
  const answer = (program, args) => {
    if (program !== "git") throw new Error(`unexpected: ${program}`);
    return args.length === 1 && args[0] === "tag" ? tags.join("\n") : git(args);
  };
  return failed(played(["previous-release"], { env, cwd: folder(), answer })).replace(/\n$/, "");
}
