import { readFileSync } from "node:fs";
import path from "node:path";
import { checkout, failed, probe, tools } from "./blood.mjs";

const FILES = { server: "apps/server/Cargo.toml", serverLock: "apps/server/Cargo.lock", blood: "apps/server-blood/server/version.blood", launcher: "apps/launcher/Cargo.toml", launcherLock: "apps/launcher/Cargo.lock",
  android: "apps/web/android/app/build.gradle", ios: "apps/web/ios/App/App.xcodeproj/project.pbxproj" };
const texts = (of) => Object.keys(FILES).map((name) => of[name]);
export const androidVersionCode = (version, build) => Number(probe("android_code", version, build));
export const readFields = (of) => JSON.parse(probe("fields", ...texts(of)));
export const writeFields = (of, changes) => JSON.parse(probe("with_changes", ...texts(of), ...Object.entries(changes).flat()));

function run(fields, ...args) {
  const cwd = checkout(Object.fromEntries(Object.entries({
    server: `version = "${fields.server}"\n`, serverLock: `name = "operalibre-server"\nversion = "${fields.serverLock}"\n`,
    blood: `pub const VERSION: str = "${fields.bloodVersion}"\npub const MARK: str = "operalibre-blood-server/${fields.bloodMark};"\n`,
    launcher: `version = "${fields.launcher}"\n`, launcherLock: `name = "operalibre-launcher"\nversion = "${fields.launcherLock}"\n`,
    android: `versionCode ${fields.androidCode}\nversionName "${fields.androidName}"\n`,
    ios: `CURRENT_PROJECT_VERSION = ${fields.iosBuild};\nMARKETING_VERSION = ${fields.iosVersion};\n`,
  }).map(([name, text]) => [FILES[name], text])));
  const done = tools(["version", ...args], { cwd });
  const after = readFields(Object.fromEntries(Object.entries(FILES).map(([name, file]) => [name, readFileSync(path.join(cwd, file), "utf8")])));
  return { done, changes: Object.fromEntries(Object.entries(after).filter(([name, value]) => value !== fields[name])) };
}
function changes(...args) { const { done, changes } = run(...args); failed(done); return changes; }
export const setServer = (fields, version) => changes(fields, "set", "server", version);
export const setApp = (fields, version) => changes(fields, "set", "app", version);
export const bumpBuild = (fields, ...build) => changes(fields, "build", ...build);
export function versionProblems(fields) {
  const { done } = run(fields, "check");
  return done.status === 0 ? [] : done.stderr.trimEnd().split("\n");
}
