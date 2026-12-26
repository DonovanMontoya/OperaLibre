// verify_served.mjs REACT_DIST BLOOD_DIST NODE_MODULES CHROMIUM   opens both web apps from real servers, which tell a browser what a
// page may do. The made-up server of the other tests does not, and so an app that stayed empty on every real one passed them all.
// SERVERS names the programs, with a comma between them. Each gets a folder of its own under the system's temporary one.
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";

const [react, blood, modules, chromium] = process.argv.slice(2).map(p => path.resolve(p)), servers = (process.env.SERVERS ?? "").split(",").filter(Boolean).map(p => path.resolve(p));
if (!servers.length) { console.log("SERVERS is not set: nothing was opened"); process.exit(1); }
const browser = await createRequire(modules + "/")("playwright").chromium.launch({ executablePath: chromium });
let good = 0, bad = 0;
const ok = (is, what, more = "") => { if (is) good++; else bad++; console.log(`${is ? "ok  " : "FAIL"} ${what}${is ? "" : ` ${more}`}`); };
const free = () => new Promise(done => { const s = createServer().listen(0, "127.0.0.1", () => { const { port } = s.address(); s.close(() => done(port)); }); });

async function served(server, web, look) {
  const at = mkdtempSync(path.join(tmpdir(), "opl-served-")), port = await free(), origin = `http://127.0.0.1:${port}`;
  for (const f of ["library", "home"]) mkdirSync(path.join(at, f));
  writeFileSync(path.join(at, "server.config"), `host = 127.0.0.1\nport = ${port}\nlibrary_root = ${at}/library\ndata_dir = ${at}/data\nweb_dist_dir = ${web}\n`);
  // No programs in its reach, so it cannot find the Libation of whoever runs this.
  const run = spawn(server, { env: { PATH: "/nowhere", HOME: `${at}/home`, OPERALIBRE_SERVER_CONFIG: `${at}/server.config` }, stdio: "ignore" }), over = new Promise(done => run.on("exit", done));
  const page = await browser.newPage(), said = [];
  page.on("console", m => { if (m.type() === "error") said.push(m.text()); }); page.on("pageerror", x => said.push(String(x)));
  try {
    for (let i = 0; ; i++) { try { if ((await (await fetch(`${origin}/api/health`)).json()).ready) break; } catch { /* not yet */ } if (i === 300) throw Error(`${server} did not start`); await new Promise(done => setTimeout(done, 100)); }
    await page.goto(origin); await look(page, said, origin);
  } finally { await page.close(); run.kill("SIGTERM"); await over; rmSync(at, { recursive: true, force: true }); }
}

for (const [k, server] of servers.entries()) for (const [name, web] of [["React", react], ["Blood", blood]]) {
  const what = `server ${k + 1}, ${name}:`;
  await served(server, web, async (page, said, origin) => {
    await page.getByRole("heading").first().waitFor({ timeout: 10000 }).catch(() => { });
    const words = (await page.innerText("body")).replace(/\s+/g, " ").trim();
    ok(words.length > 20, `${what} there is a page`, `(${words}) ${said.slice(0, 2).join(" | ")}`);
    if (!words) return;
    // The first account is made in the page, and leads to the empty shelf.
    await page.getByLabel(/server address/i).fill(origin).catch(() => { });
    await page.getByRole("button", { name: /connect/i }).first().click().catch(() => { });
    await page.locator("input[type=password]").first().waitFor({ timeout: 10000 }).catch(() => { });
    const user = page.locator("input[autocomplete=username]").first();
    ok(await user.count() === 1, `${what} it finds its server`, (await page.innerText("body")).slice(0, 200));
    await user.fill("ann"); for (const x of await page.locator("input[type=password]").all()) await x.fill("a long enough word");
    await page.locator("form button[type=submit]").first().click();
    const shelf = await page.locator("main.shell").waitFor({ timeout: 15000 }).then(() => true, () => false);
    ok(shelf, `${what} an account is made, and there is the shelf`, (await page.innerText("body")).slice(0, 300));
    const refused = said.filter(x => /Content Security Policy|WebAssembly|Refused/.test(x));
    ok(refused.length === 0, `${what} the browser refused nothing`, refused.slice(0, 2).join(" | "));
  });
}
await browser.close(); console.log(`${good} ok, ${bad} failed`); process.exit(bad ? 1 : 0);
