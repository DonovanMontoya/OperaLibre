import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = fileURLToPath(new URL("../", import.meta.url));
const webDir = path.join(rootDir, "apps", "web");
const env = { ...process.env, OPERALIBRE_PACKAGED_BUILD: "1" };

const result = process.env.npm_execpath
  ? spawnSync(process.execPath, [process.env.npm_execpath, "run", "build"], {
      cwd: webDir,
      env,
      stdio: "inherit"
    })
  : spawnSync(process.platform === "win32" ? "npm.cmd" : "npm", ["run", "build"], {
      cwd: webDir,
      env,
      stdio: "inherit",
      shell: process.platform === "win32"
    });

if (result.error) throw result.error;
process.exit(result.status ?? 1);
