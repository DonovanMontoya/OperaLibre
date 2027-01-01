// The test copies this file into a folder of its own, so it says where everything is by itself.
import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";
const root = path.resolve(path.dirname(process.argv[1]), "../..");
mkdirSync(path.join(root, "apps/server"), { recursive: true }); writeFileSync(path.join(root, "apps/server/Cargo.toml"), "");
const done = spawnSync(process.env.BLOOD_TOOLS, ["performance", "run", ...process.argv.slice(2)], { cwd: root, stdio: "inherit" });
if (done.error) throw done.error;
process.exit(done.status);
