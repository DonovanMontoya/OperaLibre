import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { cp, mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { releasePackages } from "./release_manifest.mjs";

const installer = await readFile(new URL("./install.sh", import.meta.url), "utf8");
const releaseWorkflow = await readFile(new URL("../.github/workflows/build-release.yml", import.meta.url), "utf8");

test("Release archive checks consume long listings and reject invalid packages", async (t) => {
  const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-release-guard-"));
  const packageName = "operalibre-1.2.3-combined-linux-x64";
  try {
    await mkdir(path.join(fixture, packageName, "web"), { recursive: true });
    await writeFile(path.join(fixture, packageName, "UPDATE.json"), "{}");
    // Put UPDATE.json first, followed by more output than a pipe can buffer.
    // Small archive fixtures hide the early-close failure under pipefail.
    await Promise.all(Array.from({ length: 1000 }, (_, index) =>
      writeFile(path.join(fixture, packageName, "web", `${index}-${"x".repeat(160)}.js`), "web")));
    for (const format of ["tar.gz", "zip"]) {
      await t.test(format, async () => {
        const archive = `${packageName}.${format}`;
        const listing = format === "zip" ? "unzip" : "tar";
        // Exercise the actual pipeline from the workflow, including pipefail.
        const command = releaseWorkflow.match(new RegExp(
          `^.*\\|\\| (${listing} .*\\| grep .*?) \\|\\|$`, "m"))?.[1];
        assert.ok(command, `Missing ${format} release archive check`);
        const check = () => spawnSync("bash", ["-e", "-o", "pipefail", "-c", command], {
          cwd: fixture, encoding: "utf8",
          env: { ...process.env, archive, package: packageName },
        });
        const pack = (members) => execFileSync(format === "zip" ? "zip" : "tar",
          format === "zip" ? ["-qr", archive, ...members] : ["-czf", archive, ...members],
          { cwd: fixture });
        pack([`${packageName}/UPDATE.json`, `${packageName}/web`]);
        const valid = check();
        assert.equal(valid.status, 0, valid.stderr);

        // A late archive failure must still fail even after metadata matched.
        if (format === "tar.gz") {
          const bytes = await readFile(path.join(fixture, archive));
          await writeFile(path.join(fixture, archive), bytes.subarray(0, bytes.length - 32));
          assert.notEqual(check().status, 0, "Accepted a truncated archive");
        }
        await rm(path.join(fixture, archive));
        // A similar filename must not satisfy the required metadata entry.
        await writeFile(path.join(fixture, packageName, "UPDATE-json"), "{}");
        pack([`${packageName}/UPDATE-json`, `${packageName}/web`]);
        assert.notEqual(check().status, 0, "Accepted an archive without UPDATE.json");
      });
    }
  } finally {
    await rm(fixture, { recursive: true, force: true });
  }
});

test("Release packages for servers carry compressed web files, the Android app does not", () => {
  const job = (name) => {
    const found = releaseWorkflow.match(new RegExp(`^  ${name}:\\n(?:(?:    .*)?\\n)+`, "m"))?.[0];
    assert.ok(found, `Missing release job ${name}`);
    return found;
  };
  const steps = job("frontend").split(/^      - name: /m).slice(1);
  const step = (pattern) => {
    const index = steps.findIndex((text) => pattern.test(text));
    assert.notEqual(index, -1, `Missing frontend step ${pattern}`);
    return index;
  };
  const compress = step(/npm run compress:dist -w @operalibre\/web/);
  const androidUpload = step(/name: \$\{\{ inputs\.channel \}\}-android-web-dist/);
  assert.ok(androidUpload < compress);
  assert.match(steps[androidUpload], /^        if: needs\.prepare\.outputs\.channel == 'stable'$/m);
  assert.ok(compress < step(/package_release\.mjs/));
  assert.ok(compress < step(/name: \$\{\{ inputs\.channel \}\}-web-dist/));
  assert.match(job("android"), /^    if: needs\.prepare\.outputs\.channel == 'stable'$/m);
  assert.match(job("android"), /name: \$\{\{ inputs\.channel \}\}-android-web-dist/);
  assert.match(job("native"), /name: \$\{\{ inputs\.channel \}\}-web-dist/);
});

test("Release precompression leaves fixed-name files safe for an overlay update", async () => {
  const command = releaseWorkflow.match(/- name: Compress frontend for servers\n(?:        shell: bash\n)?        run: (?:\|\n((?:          .+\n)+)|(.+))/)?.slice(1).find(Boolean);
  assert.ok(command, "Missing release compression step");
  const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-release-compress-"));
  try {
    const dist = path.join(fixture, "apps/web/dist");
    await mkdir(path.join(dist, "assets"), { recursive: true });
    const fixedNames = ["index.html", "appearance-boot.js", "assets/native-app-styles.css"];
    const hashedName = "assets/main-ABCD_1-2.js";
    for (const name of [...fixedNames, hashedName]) {
      await writeFile(path.join(dist, name), "source");
      await writeFile(path.join(dist, `${name}.br`), "brotli");
      await writeFile(path.join(dist, `${name}.gz`), "gzip");
    }
    // The fixture already has the compressor's output.
    execFileSync("bash", ["-e", "-c", `npm() { :; }\n${command}`], { cwd: fixture });
    for (const name of fixedNames) {
      assert.equal(await readFile(path.join(dist, name), "utf8"), "source");
      await assert.rejects(readFile(path.join(dist, `${name}.br`)), { code: "ENOENT" });
      await assert.rejects(readFile(path.join(dist, `${name}.gz`)), { code: "ENOENT" });
    }
    assert.equal(await readFile(path.join(dist, `${hashedName}.br`), "utf8"), "brotli");
    assert.equal(await readFile(path.join(dist, `${hashedName}.gz`), "utf8"), "gzip");
  } finally {
    await rm(fixture, { recursive: true, force: true });
  }
});

const libationFunctions = ["config_value", "set_config", "configured_port", "configured_data_dir",
  "configured_libation_path", "configured_libation_files_dir", "ensure_libation_files_dir"].map((name) => {
  const definition = installer.match(new RegExp(`^${name}\\(\\) \\{\\n[\\s\\S]*?^\\}`, "m"));
  assert.ok(definition, `Missing installer function ${name}`);
  return definition[0];
}).join("\n");

for (const [key, quote] of [["libation_files_dir", ""], ["LIBATION_FILES_DIR", '"'], ["Libation-Files-Dir", "'"]]) {
  for (const relative of [false, true]) {
    for (const existing of [false, true]) {
      test(`Installer respects ${key}, ${relative ? "relative" : "absolute"} path, ${existing ? "existing" : "missing"} settings`, async () => {
        const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-installer-test-"));
        try {
          const install = path.join(fixture, "install");
          const caller = path.join(fixture, "caller");
          const settings = path.join(install, "custom settings");
          await mkdir(install);
          await mkdir(caller);
          const configuredPath = relative ? "custom settings" : settings;
          const config = `${key} = ${quote}${configuredPath}${quote}\n`;
          await writeFile(path.join(install, "server.config"), config);
          if (existing) {
            await mkdir(settings);
            await writeFile(path.join(settings, "Settings.json"), '{"preserve":"settings"}');
            await writeFile(path.join(settings, "AccountsSettings.json"), '{"preserve":"accounts"}');
          }
          execFileSync("sh", ["-eu", "-c", `${libationFunctions}\nensure_libation_files_dir`], {
            cwd: caller,
            env: { ...process.env, INSTALL_DIR: install },
          });
          assert.equal(await readFile(path.join(settings, "Settings.json"), "utf8"),
            existing ? '{"preserve":"settings"}' : "{}");
          assert.equal(await readFile(path.join(settings, "AccountsSettings.json"), "utf8"),
            existing ? '{"preserve":"accounts"}' : "{}");
          const updatedConfig = await readFile(path.join(install, "server.config"), "utf8");
          assert.equal(updatedConfig, existing ? config : `libation_files_dir = ${settings}\n`);
          await assert.rejects(readFile(path.join(install, "LibationFiles", "Settings.json")), { code: "ENOENT" });
          await assert.rejects(readFile(path.join(caller, "custom settings", "Settings.json")), { code: "ENOENT" });
        } finally {
          await rm(fixture, { recursive: true, force: true });
        }
      });
    }
  }
}

for (const lastValue of ["'dup settings'", "", '""']) {
  for (const existing of [false, true]) {
    test(`Installer bootstraps the last normalized files dir (${lastValue || "empty"}, ${existing ? "existing" : "missing"})`, async () => {
      const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-installer-test-"));
      try {
        const install = path.join(fixture, "install");
        const caller = path.join(fixture, "caller");
        const settings = path.join(install, lastValue === "'dup settings'" ? "dup settings" : "LibationFiles");
        const config = `libation_files_dir = old\nLIBATION_FILES_DIR = ignored\nLibation-Files-Dir = ${lastValue}\n# libation_files_dir = commented\n`;
        await mkdir(install);
        await mkdir(caller);
        await writeFile(path.join(install, "server.config"), config);
        if (existing) {
          await mkdir(settings);
          await writeFile(path.join(settings, "Settings.json"), '{"preserve":"settings"}');
          await writeFile(path.join(settings, "AccountsSettings.json"), '{"preserve":"accounts"}');
        }
        execFileSync("sh", ["-eu", "-c", `${libationFunctions}\nensure_libation_files_dir`], {
          cwd: caller,
          env: { ...process.env, INSTALL_DIR: install },
        });
        assert.equal(await readFile(path.join(settings, "Settings.json"), "utf8"),
          existing ? '{"preserve":"settings"}' : "{}");
        assert.equal(await readFile(path.join(settings, "AccountsSettings.json"), "utf8"),
          existing ? '{"preserve":"accounts"}' : "{}");
        assert.equal(await readFile(path.join(install, "server.config"), "utf8"),
          existing && lastValue === "'dup settings'" ? config :
            `libation_files_dir = ${settings}\n# libation_files_dir = commented\n`);
        for (const unused of [path.join(install, "old"), path.join(install, "ignored"),
          path.join(caller, "dup settings")]) {
          await assert.rejects(readFile(path.join(unused, "Settings.json")), { code: "ENOENT" });
        }
      } finally {
        await rm(fixture, { recursive: true, force: true });
      }
    });
  }
}

for (const [reader, key, alias, value, expected] of [
  ["configured_libation_path", "libation_cli_path", "LIBATION-CLI-PATH", "'/cli/last'", "/cli/last"],
  ["configured_libation_path", "LIBATION-CLI-PATH", "libation_cli_path", '""', ""],
  ["configured_libation_path", "libation_cli_path", "Libation-Cli-Path", "", ""],
  ["configured_port", "port", "Port", "'4123'", "4123"],
  ["configured_port", "PORT", "port", "", "4920"],
  ["configured_data_dir", "data_dir", "Data-Dir", "'last state'", "{install}/last state"],
  ["configured_data_dir", "DATA-DIR", "data_dir", '""', "{install}/data"],
]) {
  test(`Installer ${reader} uses the last normalized value (${value || "empty"})`, async () => {
    const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-installer-test-"));
    try {
      const config = `${key} = 1234\n${alias} = ${value}\n# ${key} = commented\n`;
      await writeFile(path.join(fixture, "server.config"), config);
      const output = execFileSync("sh", ["-eu", "-c", `${libationFunctions}\n${reader}`], {
        cwd: fixture,
        env: { ...process.env, INSTALL_DIR: fixture },
        encoding: "utf8",
      });
      assert.equal(output.trimEnd(), expected.replace("{install}", fixture));
      assert.equal(await readFile(path.join(fixture, "server.config"), "utf8"), config);
    } finally {
      await rm(fixture, { recursive: true, force: true });
    }
  });
}

{
  const kind = "combined";
  test(`Linux ${kind} package includes coordinated systemd handoff`, async () => {
    const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-package-test-"));
    try {
      const binary = path.join(fixture, "server");
      const launcher = path.join(fixture, "launcher");
      const web = path.join(fixture, "web");
      const output = path.join(fixture, "package");
      await writeFile(binary, "server fixture");
      await writeFile(launcher, "launcher fixture");
      await mkdir(web);
      await writeFile(path.join(web, "index.html"), "web fixture");
      execFileSync(process.execPath, ["script/package_release.mjs", "--kind", kind,
        "--platform", "linux-x64", "--binary", binary, "--launcher", launcher,
        "--web", web, "--output", output, "--version", "1.2.3"]);
      assert.equal(await readFile(path.join(output, "operalibre-service"), "utf8"), "launcher fixture");
      const unit = await readFile(path.join(output, "systemd/operalibre.service"), "utf8");
      assert.match(unit, /operalibre-service --service-start/);
      assert.match(unit, /KillMode=process/);
      const watcher = await readFile(path.join(output, "systemd/operalibre-update.path"), "utf8");
      assert.match(watcher, /^PathChanged=.*\/update-result\.txt$/m);
      assert.doesNotMatch(watcher, /^PathChanged=.*VERSION/m);
      // Everything the in-app updater applies ships in the one package.
      assert.equal(await readFile(path.join(output, "operalibre-updater"), "utf8"), "launcher fixture");
      assert.deepEqual(JSON.parse(await readFile(path.join(output, "UPDATE.json"), "utf8")),
        { schemaVersion: 1, version: "1.2.3", platform: "linux-x64",
          dataCompatibility: JSON.parse(await readFile("release/data-compatibility.json", "utf8")) });
      assert.equal(await readFile(path.join(output, "web/index.html"), "utf8"), "web fixture");
      assert.ok((await readFile(path.join(output, "start.sh"), "utf8")).length > 0);
    } finally {
      await rm(fixture, { recursive: true, force: true });
    }
  });
}

test("The Blood server is packaged and listed only as server-blood", async () => {
  const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-package-blood-"));
  try {
    const rust = path.join(fixture, "rust");
    const blood = path.join(fixture, "blood");
    const web = path.join(fixture, "web");
    const assets = path.join(fixture, "assets");
    const old = path.join(fixture, "old");
    // The Rust server knows the name of the other's packages, since it can change to them.
    await writeFile(rust, "server fixture that offers server-blood");
    await writeFile(blood, "\0fixture\0operalibre-blood-server/1.2.3;\0 looking for server-blood");
    await writeFile(old, "fixture operalibre-blood-server/1.2.2;");
    await mkdir(web);
    await mkdir(assets);
    await writeFile(path.join(web, "index.html"), "web fixture");
    const stage = (kind, binary, name, platform = "linux-x64") => spawnSync(process.execPath, ["script/package_release.mjs",
      "--kind", kind, "--platform", platform, "--binary", binary, "--launcher", rust, "--web", web,
      "--output", path.join(fixture, name), "--version", "1.2.3"], { encoding: "utf8" });
    const pack = (folder, name = folder) => execFileSync("tar", ["-C", fixture, "-czf", path.join(assets, `${name}.tar.gz`), folder]);
    const zip = (folder) => execFileSync("zip", ["-qr", path.join(assets, `${folder}.zip`), folder], { cwd: fixture });
    const list = () => releasePackages({ assets, version: "1.2.3", tag: "1.2.3", repository: "o/r" });
    const own = "operalibre-1.2.3-blood-linux-x64";
    const other = "operalibre-1.2.3-combined-linux-x64";

    const kept = path.join(fixture, "refused");
    await mkdir(kept);
    await writeFile(path.join(kept, "keep"), "");
    for (const [kind, binary, platform] of [["combined", blood], ["update", blood], ["blood", rust], ["blood", old], ["combined", old], ["blood", rust, "windows-x64"]]) {
      assert.equal(stage(kind, binary, "refused", platform).status, 1, `${kind} ${path.basename(binary)}`);
    }
    assert.equal(await readFile(path.join(kept, "keep"), "utf8"), "", "a refusal empties nothing");

    assert.equal(stage("blood", blood, own).status, 0);
    assert.equal(JSON.parse(await readFile(path.join(fixture, own, "UPDATE.json"), "utf8")).engine, "blood");
    assert.equal(stage("combined", rust, other).status, 0);
    assert.equal("engine" in JSON.parse(await readFile(path.join(fixture, other, "UPDATE.json"), "utf8")), false);
    pack(own);
    pack(other);
    assert.deepEqual((await list()).map((entry) => [entry.component, entry.platform, entry.root]),
      [["server-blood", "linux-x64", own], ["server", "linux-x64", other]]);

    // Every platform the Rust server has, with what each opens.
    for (const platform of ["linux-arm64", "macos-arm64", "macos-x64", "windows-x64"]) {
      const name = `operalibre-1.2.3-blood-${platform}`;
      assert.equal(stage("blood", blood, name, platform).status, 0, platform);
      zip(name);
    }
    assert.ok(await readFile(path.join(fixture, "operalibre-1.2.3-blood-windows-x64", "operalibre-server.exe")));
    assert.deepEqual((await list()).filter((entry) => entry.component === "server-blood").map((entry) => [entry.platform, entry.format]),
      [["linux-arm64", "zip"], ["linux-x64", "tar.gz"], ["macos-arm64", "zip"], ["macos-x64", "zip"], ["windows-x64", "zip"]]);
    const windows = "operalibre-1.2.3-combined-windows-x64";
    assert.equal(stage("combined", rust, windows, "windows-x64").status, 0);
    await cp(path.join(fixture, own, "UPDATE.json"), path.join(fixture, windows, "UPDATE.json"));
    zip(windows);
    await assert.rejects(list(), /combined-windows-x64\.zip does not hold the server its name says/);
    await rm(path.join(assets, `${windows}.zip`));

    // A Blood package under the Rust server's name, and the other way round.
    await cp(path.join(fixture, own, "UPDATE.json"), path.join(fixture, other, "UPDATE.json"));
    pack(other);
    await assert.rejects(list(), /cannot be listed as server\./);
    await rm(path.join(assets, `${other}.tar.gz`));
    await writeFile(path.join(fixture, own, "UPDATE.json"), JSON.stringify({ schemaVersion: 1, version: "1.2.3", platform: "linux-x64" }));
    pack(own);
    await assert.rejects(list(), /cannot be listed as server-blood\./);
  } finally {
    await rm(fixture, { recursive: true, force: true });
  }
});

test("A Blood server that is behind with the data format is not packaged", async () => {
  const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-package-behind-"));
  try {
    await cp("release", path.join(fixture, "release"), { recursive: true });
    const source = "apps/server-blood/server/schema.blood";
    await mkdir(path.join(fixture, path.dirname(source)), { recursive: true });
    await writeFile(path.join(fixture, source), (await readFile(source, "utf8")).replace(/(SCHEMA_VERSION: \w+ = )\d+/, "$14"));
    await writeFile(path.join(fixture, "server"), "operalibre-blood-server/1.2.3;");
    const refused = spawnSync(process.execPath, [path.resolve("script/package_release.mjs"), "--kind", "blood", "--platform", "linux-x64",
      "--binary", "server", "--launcher", "server", "--web", "release", "--output", "out", "--version", "1.2.3"], { cwd: fixture, encoding: "utf8" });
    assert.equal(refused.status, 1);
    assert.match(refused.stderr, /does not use the data format of this release yet: SCHEMA_VERSION/);
  } finally {
    await rm(fixture, { recursive: true, force: true });
  }
});

for (const [installed, target, allowed] of [
  ["0.5.0", "0.5.1", true],
  ["0.5.0", "0.5.1-nightly.20260927.1", false],
  ["0.5.1-nightly.20260927.1", "0.5.0", false],
  ["0.5.1-nightly.20260927.1", "0.5.1-nightly.20260928.2", false],
]) {
  test(`Installer ${installed} -> ${target} ${allowed ? "continues" : "requires the compatible updater"}`, async () => {
    const fixture = await mkdtemp(path.join(os.tmpdir(), "operalibre-installer-channel-"));
    try {
      await writeFile(path.join(fixture, "operalibre-server"), "unchanged binary");
      await writeFile(path.join(fixture, "VERSION.txt"), installed);
      await writeFile(path.join(fixture, "server.config"), "web_dist_dir =\n");
      const selection = installer.slice(installer.indexOf("UPGRADE=0"), installer.indexOf('[ -n "$KIND" ] || KIND=combined'));
      const result = spawnSync("sh", ["-eu", "-c", `
        say() { :; }
        fail() { printf '%s\\n' "$*" >&2; exit 1; }
        confirm() { return 0; }
        ${selection}
        printf 'CONTINUED'
      `], { encoding: "utf8", env: { ...process.env, INSTALL_DIR: fixture, VERSION: target,
        os: "linux", KIND: "", KIND_REQUESTED: "" } });
      assert.equal(result.status, allowed ? 0 : 1, result.stderr);
      assert.equal(result.stdout.includes("CONTINUED"), allowed);
      if (!allowed) assert.match(result.stderr, /Administration/);
      assert.equal(await readFile(path.join(fixture, "operalibre-server"), "utf8"), "unchanged binary");
      assert.equal(await readFile(path.join(fixture, "VERSION.txt"), "utf8"), installed);
    } finally {
      await rm(fixture, { recursive: true, force: true });
    }
  });
}
