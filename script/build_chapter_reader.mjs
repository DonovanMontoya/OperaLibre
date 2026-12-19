import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync,
} from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptPath = fileURLToPath(import.meta.url);
const root = fileURLToPath(new URL("../", import.meta.url));
const crate = path.join(root, "crates/m4b-chapters");
const file = path.join(root, "apps/web/src/generated/chapterWasm.ts");

// Include the output in the digest so a truncated or edited module is rebuilt.
const inputs = createHash("sha256").update(readFileSync(scriptPath));
const sources = readdirSync(path.join(crate, "src"), { recursive: true, withFileTypes: true })
  .filter(entry => entry.isFile())
  .map(entry => path.relative(crate, path.join(entry.parentPath, entry.name)))
  .sort();
for (const name of ["Cargo.toml", "Cargo.lock", ...sources]) {
  const bytes = readFileSync(path.join(crate, name));
  inputs.update(JSON.stringify([name, bytes.length])).update(bytes);
}
const signature = source => `// chapter-reader ${inputs.copy().update(source).digest("hex")}`;
try {
  const current = readFileSync(file, "utf8");
  const newline = current.indexOf("\n");
  if (newline > 0 && current.slice(0, newline) === signature(current.slice(newline + 1))) {
    process.exit(0);
  }
} catch (error) {
  if (error.code !== "ENOENT") throw error;
}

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
const source = `export default "${wasm.toString("base64")}";\n`;
// Publish in one rename so concurrent builds never see partial TypeScript.
const directory = path.dirname(file);
mkdirSync(directory, { recursive: true });
const temporary = mkdtempSync(path.join(directory, ".chapter-reader-"));
try {
  const staged = path.join(temporary, "module");
  writeFileSync(staged, `${signature(source)}\n${source}`, { flag: "wx" });
  renameSync(staged, file);
} finally {
  rmSync(temporary, { recursive: true, force: true });
}
