// What the stand-ins share. The originals' tests answer `gh` and `git` with functions in their own process, so a command
// is answered by playing it over: a question nobody has answered yet ends the run, the test's function answers it, and the
// program starts again with every answer so far. Each question therefore reaches the test once.
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";

export const { BLOOD_TOOLS: TOOLS, BLOOD_PROBE: PROBE, BLOOD_ROOT: HOME, BLOOD_WORK: WORK } = process.env;
export const folder = () => mkdtempSync(path.join(WORK, "f-"));

export function failed(done) {
  if (done.error) throw done.error;
  if (done.status !== 0) throw new Error(done.stderr || `ended with ${done.status ?? done.signal}`);
  return done.stdout;
}
export const probe = (name, ...parts) =>
  failed(spawnSync(PROBE, [name], { encoding: "utf8", input: parts.map((part) => `${part}\0`).join("") })).replace(/\n$/, "");
export const tools = (args, options = {}) => spawnSync(TOOLS, args, { encoding: "utf8", cwd: HOME, maxBuffer: 1 << 28, ...options });

// A checkout of its own, with the files of `release/` as the test wants them.
export function checkout(files = {}) {
  const root = folder();
  cpSync(path.join(HOME, "release"), path.join(root, "release"), { recursive: true });
  for (const [name, text] of Object.entries({ "apps/server/Cargo.toml": "", ...files })) {
    mkdirSync(path.dirname(path.join(root, name)), { recursive: true });
    writeFileSync(path.join(root, name), text);
  }
  return root;
}

// `answer(program, args, files)` returns text or throws; `files` holds what the named files had in them at that moment.
export function played(args, { env, cwd, answer, after = () => false }) {
  const place = folder(), answers = [];
  const known = path.join(place, "answers.json"), at = path.join(place, "at"), question = path.join(place, "question.json");
  for (;;) {
    writeFileSync(known, JSON.stringify(answers)); writeFileSync(at, "0"); rmSync(question, { force: true });
    const done = tools(args, { cwd, env: { ...process.env, PATH: `${path.join(HOME, "bin")}:${process.env.PATH}`, BLOOD_PLACE: place, ...env } });
    if (done.error) throw done.error;
    if (!existsSync(question)) { if (after()) continue; return done; }
    const { program, args: asked, files } = JSON.parse(readFileSync(question, "utf8"));
    const reply = { asked: [program, ...asked].length, files: {} };
    try { reply.out = String(answer(program, asked, files, reply.files) ?? ""); }
    catch (error) { reply.failed = `${error.message}\n${error.stderr ?? ""}`; }
    answers.push(reply);
  }
}
