#!/usr/bin/env node
// `gh` and `git` for blood.mjs.
import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";
const place = process.env.BLOOD_PLACE, args = process.argv.slice(2), at = path.join(place, "at");
const number = Number(readFileSync(at, "utf8")), reply = JSON.parse(readFileSync(path.join(place, "answers.json"), "utf8"))[number];
writeFileSync(at, String(number + 1));
if (!reply) {
  if (existsSync(path.join(place, "question.json"))) process.exit(97);   // The program went on without an answer: the first question counts.
  const files = {};
  for (const arg of args) try { if (statSync(arg).isFile()) files[arg] = readFileSync(arg, "utf8"); } catch {}
  writeFileSync(path.join(place, "question.json"), JSON.stringify({ program: path.basename(process.argv[1]), args, files }));
  process.exit(97);
}
if (reply.asked !== args.length + 1) { console.error("asked something else this time"); process.exit(98); }
for (const [name, text] of Object.entries(reply.files)) writeFileSync(path.join(args[args.indexOf("--dir") + 1], name), text);
if (reply.failed !== undefined) { process.stderr.write(reply.failed); process.exit(1); }
process.stdout.write(reply.out ? `${reply.out}\n` : "");
