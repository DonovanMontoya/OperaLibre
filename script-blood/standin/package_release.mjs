import { tools } from "./blood.mjs";
const done = tools(["package", ...process.argv.slice(2)]);
process.stdout.write(done.stdout); process.stderr.write(done.stderr); process.exit(done.status);
