import assert from "node:assert/strict";
import test from "node:test";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { androidVersionCode, bumpBuild, readFields, setApp, setServer, versionProblems, writeFields } from "./version.mjs";

const texts = {
  server: '[package]\nname = "operalibre-server"\nversion = "0.5.0"\n\n[dependencies.foo]\nversion = "9.9.9"\n',
  serverLock: '[[package]]\nname = "operalibre-server"\nversion = "0.5.0"\n',
  blood: 'namespace operalibre\npub const VERSION: str = "0.5.0"\npub const MARK: str = "operalibre-blood-server/0.5.0;"\n',
  launcher: '[package]\nname = "operalibre-launcher"\nversion = "0.5.0"\n',
  launcherLock: '[[package]]\nname = "operalibre-launcher"\nversion = "0.5.0"\n',
  android: '        versionCode 1030201\n        versionName "1.3.2"\n',
  ios: ["Debug", "Release"].map(() => "CURRENT_PROJECT_VERSION = 1;\nMARKETING_VERSION = 1.3.2;\n").join("")
};
const fields = readFields(texts);
const apply = (changes) => readFields(writeFields(texts, changes));

test("Android version codes keep rising across builds and app versions", () => {
  assert.equal(androidVersionCode("1.3.2", 1), 1030201);
  // Play needs the code to rise; the last code published before this scheme was 14.
  assert.ok(androidVersionCode("1.3.2", 1) > 14);
  assert.ok(androidVersionCode("1.3.2", 99) < androidVersionCode("1.3.3", 1));
  assert.ok(androidVersionCode("1.99.99", 99) < androidVersionCode("2.0.0", 1));
  assert.throws(() => androidVersionCode("1.3.2", 100));
  assert.throws(() => androidVersionCode("1.100.0", 1));
  assert.equal(androidVersionCode("2099.99.99", 99), 2_099_999_999);
  for (const version of ["2100.0.0", "2148.0.0", "9007199255.0.0", "01.3.2"]) {
    assert.throws(() => setApp(fields, version));
  }
});

test("the server and app lines are checked separately", () => {
  assert.equal(fields.server, "0.5.0");
  assert.equal(fields.iosVersion, "1.3.2");
  assert.deepEqual(versionProblems(fields), []);
});

test("a line that disagrees with itself is reported", () => {
  const android = readFields({ ...texts, android: texts.android.replace('"1.3.2"', '"0.2.6"') });
  assert.match(versionProblems(android).join(), /app: androidName is 0.2.6/);
  const launcher = readFields({ ...texts, launcher: texts.launcher.replace("0.5.0", "0.4.17") });
  assert.match(versionProblems(launcher).join(), /server: launcher is 0.4.17/);
  const blood = readFields({ ...texts, blood: texts.blood.replace("0.5.0", "0.4.17") });
  assert.match(versionProblems(blood).join(), /server: bloodVersion is 0.4.17/);
  const mark = readFields({ ...texts, blood: texts.blood.replace("0.5.0;", "0.4.17;") });
  assert.match(versionProblems(mark).join(), /server: bloodMark is 0.4.17/);
  const code = readFields({ ...texts, android: texts.android.replace("1030201", "1030202") });
  assert.match(versionProblems(code).join(), /versionCode is 1030202, expected 1030201/);
  assert.throws(() => readFields({ ...texts, ios: texts.ios.replace("MARKETING_VERSION = 1.3.2", "MARKETING_VERSION = 1.2.6") }),
    /differs between build configurations/);
});

test("set server updates both servers and the launcher without changing the apps", () => {
  const next = writeFields(texts, setServer(fields, "0.5.1"));
  const after = readFields(next);
  assert.equal(after.server, "0.5.1");
  assert.equal(after.launcherLock, "0.5.1");
  assert.equal(next.blood, texts.blood.replaceAll("0.5.0", "0.5.1"));
  assert.equal(next.android, texts.android);
  assert.equal(next.ios, texts.ios);
  assert.match(next.server, /\[dependencies.foo\]\nversion = "9.9.9"/);
  assert.deepEqual(versionProblems(after), []);
});

test("set app restarts the build at 1 and can only go up", () => {
  const built = apply(bumpBuild(fields));
  const next = writeFields(writeFields(texts, bumpBuild(fields)), setApp(built, "1.4.0"));
  const after = readFields(next);
  assert.equal(after.iosVersion, "1.4.0");
  assert.equal(after.iosBuild, "1");
  assert.equal(after.androidCode, "1040001");
  assert.equal(after.server, "0.5.0");
  assert.equal(next.ios.match(/MARKETING_VERSION = 1.4.0/g).length, 2);
  assert.deepEqual(versionProblems(after), []);
  assert.throws(() => setApp(fields, "1.3.2"), /not above/);
  assert.throws(() => setApp(fields, "1.3.1"), /not above/);
  assert.throws(() => setApp(fields, "0.5.1"), /not above/);
  assert.throws(() => setApp({ ...fields, iosVersion: "garbage" }, "1.4.0"), /is not X.Y.Z/);
});

test("build raises the shared build number without touching versions", () => {
  const next = apply(bumpBuild(fields));
  assert.equal(next.iosBuild, "2");
  assert.equal(next.androidCode, "1030202");
  assert.equal(next.iosVersion, "1.3.2");
  assert.equal(apply(bumpBuild(fields, "5")).androidCode, "1030205");
  assert.throws(() => bumpBuild(fields, "1"), /not above/);
  assert.throws(() => bumpBuild(fields, "abc"), /not a whole number/);
  assert.throws(() => bumpBuild(fields, "2.5"), /not a whole number/);
  assert.throws(() => bumpBuild(apply(bumpBuild(fields, "99"))), /1 to 99/);
});

test("Windows line endings in lockfiles are still read", () => {
  const crlf = { ...texts, serverLock: texts.serverLock.replaceAll("\n", "\r\n") };
  assert.equal(readFields(crlf).serverLock, "0.5.0");
});

function versionFixture(t) {
  const root = mkdtempSync(join(tmpdir(), "operalibre-version-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const paths = {
    server: "apps/server/Cargo.toml", serverLock: "apps/server/Cargo.lock",
    blood: "apps/server-blood/server/version.blood",
    launcher: "apps/launcher/Cargo.toml", launcherLock: "apps/launcher/Cargo.lock",
    android: "apps/web/android/app/build.gradle", ios: "apps/web/ios/App/App.xcodeproj/project.pbxproj"
  };
  for (const [key, path] of Object.entries(paths)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), texts[key]);
  }
  // Preserve the CLI's directory layout so it uses only the fixture files.
  const script = join(root, "script");
  mkdirSync(script);
  for (const file of ["version.mjs", "resolve_release.mjs"]) {
    copyFileSync(new URL(file, import.meta.url), join(script, file));
  }
  const cli = join(script, "version.mjs");
  const run = (...args) => spawnSync(process.execPath, args, { cwd: root, encoding: "utf8" });
  return { root, paths, cli, run };
}

test("a server bump writes both Blood constants and passes the next check", t => {
  const { root, paths, cli, run } = versionFixture(t);
  const bumped = run(cli, "set", "server", "v0.5.1");
  assert.equal(bumped.status, 0, bumped.stderr);
  assert.equal(readFileSync(join(root, paths.blood), "utf8"), texts.blood.replaceAll("0.5.0", "0.5.1"));
  const checked = run(cli, "check");
  assert.equal(checked.status, 0, checked.stderr);
  assert.match(checked.stdout, /server 0\.5\.1, app 1\.3\.2 \(build 1\)/);
});

test("a failed iOS replacement rolls back Android and the same bump can be retried", t => {
  const { root, paths, cli, run } = versionFixture(t);
  const hook = join(root, "fail.mjs");
  writeFileSync(hook, `
    import fs from "node:fs";
    import { syncBuiltinESMExports } from "node:module";
    const rename = fs.renameSync;
    fs.renameSync = (from, to) => {
      if (from.endsWith("ios.next")) throw new Error("fixture rename failure");
      return rename(from, to);
    };
    syncBuiltinESMExports();
  `);
  const failure = run("--import", hook, cli, "build");
  assert.equal(failure.status, 1);
  assert.match(failure.stderr, /fixture rename failure/);
  for (const key of ["android", "ios"]) assert.equal(readFileSync(join(root, paths[key]), "utf8"), texts[key]);
  assert.equal(run(cli, "check").status, 0);
  assert.equal(run(cli, "build").status, 0);
  const checked = run(cli, "check");
  assert.equal(checked.status, 0);
  assert.match(checked.stdout, /build 2/);
});
