// Runs the progress model with a new seed each time; tear's default seed never
// changes. Pass a seed to repeat a run: npm run test:tear -- 12345
import { spawnSync } from "node:child_process";
import { randomInt } from "node:crypto";

const seed = process.argv[2] ?? String(randomInt(2 ** 32));
console.log(`seed ${seed}`);
let failed = false;
// One action at a time first, since those failures are easier to read.
for (const [concurrency, runs] of [["1", "700"], ["2", "1400"]]) {
  const { status } = spawnSync("tear", ["test", "test/tear/progress.tear.ts", "--concurrency", concurrency,
    "--runs", runs, "--seed", seed], { stdio: "inherit", shell: process.platform === "win32" });
  failed ||= status !== 0;
}
process.exitCode = failed ? 1 : 0;
