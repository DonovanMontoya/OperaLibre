import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const crate = path.join(root, "crates/m4b-chapters");
const target = "wasm32-unknown-unknown";
const tool = name => execFileSync("rustup", ["which", name], { encoding: "utf8" }).trim();
const rustc = tool("rustc");
const targetLib = execFileSync(rustc, ["--print", "target-libdir", "--target", target], { encoding: "utf8" }).trim();
if (!existsSync(targetLib)) execFileSync("rustup", ["target", "add", target], { stdio: "inherit" });
execFileSync(tool("cargo"), ["build", "--locked", "--release", "--target", target, "--target-dir", "target"], {
  cwd: crate, stdio: "inherit", env: { ...process.env, RUSTC: rustc }
});

// Node tests and the offline web bundle load the same bytes without a network request.
const wasm = readFileSync(path.join(crate, "target", target, "release/m4b_chapters.wasm"));
const file = path.join(root, "apps/web/src/generated/chapterWasm.ts");
const source = `export default "${wasm.toString("base64")}";\n`;
// Read once and write only when the contents differ, with no separate existence check.
let current;
try {
  current = readFileSync(file, "utf8");
} catch (error) {
  if (error.code !== "ENOENT") throw error;
}
if (current !== source) {
  mkdirSync(path.dirname(file), { recursive: true });
  writeFileSync(file, source);
}
