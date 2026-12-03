import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const [ndk, output] = process.argv.slice(2);
const crate = fileURLToPath(new URL("../crates/gift-archive", import.meta.url));
const targetDir = path.join(crate, "target");
const toolchains = path.join(ndk, "toolchains", "llvm", "prebuilt");
const host = { win32: "windows", linux: "linux", darwin: "darwin" }[process.platform];
const tools = path.join(toolchains, readdirSync(toolchains).find(entry => entry.startsWith(host + "-")), "bin");
const rustc = execFileSync("rustup", ["which", "rustc"], { encoding: "utf8" }).trim();
for (const [abi, target, clangTarget] of [
  ["arm64-v8a", "aarch64-linux-android", "aarch64-linux-android"],
  ["armeabi-v7a", "armv7-linux-androideabi", "armv7a-linux-androideabi"],
  ["x86", "i686-linux-android", "i686-linux-android"],
  ["x86_64", "x86_64-linux-android", "x86_64-linux-android"]
]) {
  execFileSync("rustup", ["target", "add", target], { stdio: "inherit" });
  const key = "CARGO_TARGET_" + target.toUpperCase().replaceAll("-", "_") + "_LINKER";
  const linker = path.join(tools, clangTarget + "24-clang" + (process.platform === "win32" ? ".cmd" : ""));
  const env = { ...process.env, RUSTC: rustc, [key]: linker };
  // Android devices with 16 KiB pages must be able to map every load segment.
  execFileSync("cargo", ["rustc", "--release", "--locked", "--features", "android-jni", "--target", target,
    "--target-dir", targetDir, "--", "-C", "link-arg=-Wl,-z,max-page-size=16384"], { cwd: crate, env, stdio: "inherit" });
  mkdirSync(path.join(output, abi), { recursive: true });
  copyFileSync(path.join(targetDir, target, "release/liboperalibre_gift_archive.so"), path.join(output, abi, "liboperalibre_gift_archive.so"));
}
