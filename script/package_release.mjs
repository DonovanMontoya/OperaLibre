import { readFile, chmod, copyFile, cp, mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";

function parseArguments(argv) {
  const options = {};
  for (let index = 0; index < argv.length; index += 2) {
    const key = argv[index];
    const value = argv[index + 1];
    if (!key?.startsWith("--") || value === undefined) {
      throw new Error(`Expected --name value arguments, received: ${argv.join(" ")}`);
    }
    options[key.slice(2)] = value;
  }
  return options;
}

function requireOption(options, key) {
  const value = options[key];
  if (!value) {
    throw new Error(`Missing required --${key} option.`);
  }
  return value;
}

async function copyExecutable(source, destination) {
  await copyFile(source, destination);
  await chmod(destination, 0o755);
}

async function stageFrontend({ output, version, web }) {
  await cp(web, path.join(output, "web"), { recursive: true });
  await copyFile("release/START-HERE-frontend.txt", path.join(output, "START-HERE.txt"));
  await copyFile("LICENSE.md", path.join(output, "LICENSE.md"));
  await writeFile(path.join(output, "VERSION.txt"), `${version}\n`);
}

async function writeMacApp({ destination, executable, name }) {
  const contents = path.join(destination, "Contents");
  const macos = path.join(contents, "MacOS");
  await mkdir(macos, { recursive: true });
  await copyExecutable(executable, path.join(macos, "operalibre-launcher"));
  await writeFile(
    path.join(contents, "Info.plist"),
    `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key>
  <string>${name}</string>
  <key>CFBundleExecutable</key>
  <string>operalibre-launcher</string>
  <key>CFBundleIdentifier</key>
  <string>com.donovanmontoya.operalibre.${name.startsWith("Stop") ? "stop" : "open"}</string>
  <key>CFBundleName</key>
  <string>${name}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSBackgroundOnly</key>
  <true/>
</dict>
</plist>
`,
  );
}

// The one package per platform, following the usual self-hosted media server
// layout: the server with its web app, which server.config can switch off for
// a headless install. It also carries what an in-app update applies
// (operalibre-updater and UPDATE.json), so the update manifest points at it
// directly; see docs/update-manifest.md.
//
// `engine: "blood"` marks the package of the server written in Blood, which is
// listed as `server-blood` and must never be taken for the Rust one.
async function stageCombined({ binary, engine, launcher, output, platform, version, web }) {
  const windows = platform.startsWith("windows");
  const macos = platform.startsWith("macos");
  const binaryName = windows ? "operalibre-server.exe" : "operalibre-server";
  const updaterName = windows ? "operalibre-updater.exe" : "operalibre-updater";

  await copyExecutable(binary, path.join(output, binaryName));
  await copyExecutable(launcher, path.join(output, updaterName));
  await copyFile("release/combined.config", path.join(output, "server.config"));
  await copyFile("release/START-HERE-combined.txt", path.join(output, "START-HERE.txt"));
  await copyFile("LICENSE.md", path.join(output, "LICENSE.md"));
  await writeFile(path.join(output, "VERSION.txt"), `${version}\n`);
  await writeFile(
    path.join(output, "UPDATE.json"),
    `${JSON.stringify({ schemaVersion: 1, version, platform, ...(engine ? { engine } : {}), dataCompatibility: JSON.parse(await readFile("release/data-compatibility.json", "utf8")) }, null, 2)}\n`,
  );
  await mkdir(path.join(output, "audiobooks"), { recursive: true });
  await writeFile(
    path.join(output, "audiobooks", "PUT_AUDIOBOOKS_HERE.txt"),
    "Copy audiobook files or book folders here, then rescan the library.\n",
  );
  await mkdir(path.join(output, "data"), { recursive: true });

  if (platform.startsWith("linux")) {
    await copyExecutable(launcher, path.join(output, "operalibre-service"));
    await cp("release/systemd", path.join(output, "systemd"), { recursive: true });
  }

  await cp(web, path.join(output, "web"), { recursive: true });
  if (windows) {
    await copyExecutable(launcher, path.join(output, "Open OperaLibre.exe"));
    await copyExecutable(launcher, path.join(output, "Stop OperaLibre.exe"));
    // Runs the server in a console window, for headless or scripted setups.
    await copyFile("release/start.cmd", path.join(output, "start.cmd"));
  } else {
    if (macos) {
      await writeMacApp({
        destination: path.join(output, "Open OperaLibre.app"),
        executable: launcher,
        name: "Open OperaLibre",
      });
      await writeMacApp({
        destination: path.join(output, "Stop OperaLibre.app"),
        executable: launcher,
        name: "Stop OperaLibre",
      });
    } else {
      await copyExecutable(launcher, path.join(output, "open-operalibre"));
      await copyExecutable(launcher, path.join(output, "stop-operalibre"));
    }
    await copyExecutable("release/start.sh", path.join(output, "start.sh"));
  }
}

// Legacy update package for servers older than the update manifest, which
// look up operalibre-<version>-update-<platform>.zip. Built only while
// release/update-policy.json keeps legacyAssets on.
async function stageUpdate({ binary, launcher, output, platform, version, web }) {
  const windows = platform.startsWith("windows");
  const binaryName = windows ? "operalibre-server.exe" : "operalibre-server";
  const updaterName = windows ? "operalibre-updater.exe" : "operalibre-updater";

  await copyExecutable(binary, path.join(output, binaryName));
  await copyExecutable(launcher, path.join(output, updaterName));
  await cp(web, path.join(output, "web"), { recursive: true });
  await writeFile(path.join(output, "VERSION.txt"), `${version}\n`);
  await writeFile(
    path.join(output, "UPDATE.json"),
    `${JSON.stringify({ schemaVersion: 1, version, platform, dataCompatibility: JSON.parse(await readFile("release/data-compatibility.json", "utf8")) }, null, 2)}\n`,
  );
}

// UPDATE.json promises that both servers can use the same data, so an owner can
// change from one to the other. The Rust server's tests hold the promise for it.
async function requireSameData() {
  const promised = JSON.parse(await readFile("release/data-compatibility.json", "utf8"));
  const source = "apps/server-blood/server/schema.blood";
  const schema = await readFile(source, "utf8");
  for (const [name, key] of [["SCHEMA_VERSION", "databaseSchema"], ["STORAGE_VERSION", "storageVersion"]]) {
    const own = schema.match(new RegExp(`const ${name}: \\w+ = (\\d+)`))?.[1];
    if (Number(own) !== promised[key]) {
      throw new Error(`The Blood server does not use the data format of this release yet: ${name} in ${source} is ${own ?? "missing"}, not ${promised[key]}.`);
    }
  }
}

async function main() {
  const options = parseArguments(process.argv.slice(2));
  const kind = requireOption(options, "kind");
  const output = path.resolve(requireOption(options, "output"));
  const version = requireOption(options, "version");

  if (!["frontend", "combined", "blood", "update"].includes(kind)) {
    throw new Error(`Unsupported package kind: ${kind}`);
  }

  const clear = async () => {
    await rm(output, { recursive: true, force: true });
    await mkdir(output, { recursive: true });
  };

  if (kind === "frontend") {
    await clear();
    await stageFrontend({
      output,
      version,
      web: requireOption(options, "web"),
    });
    return;
  }

  const platform = requireOption(options, "platform");
  const binary = requireOption(options, "binary");
  // What `--version` prints on the Blood server, and nothing else contains.
  const mark = (await readFile(binary)).toString("latin1").match(/operalibre-blood-server\/([^;\0]{1,80});/);
  const isBlood = mark !== null;
  if (isBlood !== (kind === "blood")) {
    throw new Error(isBlood
      ? `The Blood server can only be packaged with --kind blood, not ${kind}.`
      : "--kind blood needs the server written in Blood.");
  }
  // It compares its version with VERSION.txt, and with another one it could neither be updated nor replaced.
  if (isBlood && mark[1] !== version) {
    throw new Error(`This Blood server was built as ${mark[1]}, not ${version}. Run apps/server-blood/set_version.sh ${version} and build it again.`);
  }
  if (isBlood) await requireSameData();
  await clear();

  if (kind === "update") {
    await stageUpdate({
      binary,
      launcher: requireOption(options, "launcher"),
      output,
      platform,
      version,
      web: requireOption(options, "web"),
    });
    return;
  }

  await stageCombined({
    binary,
    engine: kind === "blood" ? "blood" : undefined,
    launcher: requireOption(options, "launcher"),
    output,
    platform,
    version,
    web: requireOption(options, "web"),
  });
}

main().catch((error) => {
  console.error(error instanceof Error ? error.message : error);
  process.exitCode = 1;
});
