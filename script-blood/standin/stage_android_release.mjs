import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { failed, folder, tools } from "./blood.mjs";

export function androidReleaseName(badging, gradle) {
  const cwd = folder(), at = (name, text, mode) => { writeFileSync(path.join(cwd, name), text, { mode }); return path.join(cwd, name); };
  const aapt = at("aapt", `#!/bin/sh\ncat "$(dirname "$0")/badging"\n`, 0o755); at("badging", badging);
  failed(tools(["stage-apk", at("app.apk", "the app"), aapt, path.join(cwd, "out"), at("build.gradle", gradle)]));
  const [name, ...more] = readdirSync(path.join(cwd, "out"));
  if (more.length || readFileSync(path.join(cwd, "out", name), "utf8") !== "the app") throw new Error("not one copy of the app");
  return name;
}
