// The parts of the app that load later: when they are fetched, what happens to clicks meanwhile, and when one does not come or
// belongs to another build. Only the Blood app is looked at. Usage: see verify_lib.mjs.
import fs from "node:fs"; import path from "node:path";
import { serve, browser, known } from "./verify_lib_admin.mjs"; import { server, library } from "./shelf_books.mjs";
const dist = process.argv[3], books = library(6); let good = 0, bad = 0; const check = (n, ok) => { ok ? good++ : bad++; console.log(`${ok ? "ok  " : "FAIL"} ${n}`); };
const part = n => fs.readFileSync(path.join(dist, "assets", `app-${n}.wasm`)), other = b => { const at = b.indexOf("build "); const x = Buffer.from(b); x[at] = 66; return x; };
// `answer` says how the n-th request for the rooms is answered; without one it comes as it is.
async function open(o, act) {
  const s = await serve(dist, server(books, { "GET /api/profile/wrapped": [404, {}] })), c = await browser.newContext({ viewport: o.phone ? { width: 390, height: 844 } : { width: 1300, height: 900 }, reducedMotion: "reduce" }), p = await c.newPage(), got = [], wrong = []; let loads = 0;
  p.on("pageerror", x => wrong.push(String(x))); p.on("load", () => loads++); p.setDefaultTimeout(5000);
  await p.route(/app-\w+\.wasm/, async r => { const n = /app-(\w+)/.exec(r.request().url())[1]; got.push(n); const x = await o.answer?.(got.filter(y => y === n).length); x === "gone" ? r.abort() : r.fulfill({ contentType: "application/wasm", body: x ?? part(n) }); });
  await p.addInitScript(([o, saves]) => { for (const [k, v] of Object.entries(o)) localStorage.setItem(k, v.replaceAll("ORIGIN", location.origin)); if (saves) Object.defineProperty(navigator, "connection", { value: { saveData: true } }); }, [known, o.saves]);
  await p.goto(s.url); await p.waitForSelector(o.phone ? ".empty-player-book" : "[data-book-id]"); await act(p, { got, loads: () => loads }); check(`${o.name}: no errors`, wrong.length === 0); if (wrong.length) console.log(wrong); await c.close(); s.stop();
}
const pick = async (p, n) => { await p.locator(".account-button").click(); await p.getByRole("menuitem", { name: n, exact: true }).click(); }, wait = ms => new Promise(r => setTimeout(r, ms));
const admin = p => p.locator(".admin-nav"), there = l => l.waitFor({ timeout: 4000 }).then(() => true, () => false);
await open({ name: "nothing else to do" }, async (p, { got }) => { await wait(1500); check("the rooms come by themselves", String([...got].sort()) === "extras,rooms"); await pick(p, "Administration"); check("and open at once", await there(admin(p)) && got.length === 2); });
await open({ name: "data is spared", saves: true }, async (p, { got }) => { await wait(1500); check("nothing comes unasked", got.length === 0); await pick(p, "Administration"); check("but when it is wanted", await there(admin(p)) && got.length === 1); });
await open({ name: "a slow line", saves: true, answer: async () => { await wait(1200); } }, async (p, { got }) => {
  await p.getByRole("button", { name: "Upload audiobook" }).click(); await wait(200); check("nothing opens yet", await p.locator(".upload-audiobook-card").count() === 0); await p.locator("[data-book-id]").nth(2).click(); check("the shelf goes on", await there(p.locator(".book-row.active")));
  await pick(p, "Administration"); check("the first one opens", await there(p.locator(".upload-audiobook-card"))); check("and the second, both from one request", await there(admin(p)) && got.length === 1); });
await open({ name: "a line that drops", saves: true, answer: n => n === 1 ? "gone" : undefined }, async (p, { got }) => {
  await pick(p, "Administration"); await wait(500); check("nothing opens without it", await admin(p).count() === 0 && await p.locator("[data-book-id]").count() > 0); await pick(p, "Administration"); check("the next click tries again", await there(admin(p)) && got.length === 2); });
await open({ name: "a server that was updated meanwhile", saves: true, answer: n => n === 1 ? other(part("rooms")) : undefined }, async (p, { got, loads }) => {
  await pick(p, "Administration"); await wait(1500); check("the page is loaded again", loads() === 2); await p.waitForSelector("[data-book-id]"); await pick(p, "Administration"); check("and then it opens", await there(admin(p)) && got.length === 2); });
await open({ name: "the player's sheets on a slow line", saves: true, phone: true, answer: async () => { await wait(800); } }, async (p, { got }) => {
  await p.locator(".empty-player-book").first().click(); await p.locator(".native-now-utility button").nth(1).click(); await wait(100); check("no sheet yet", await p.locator(".sheet-presence [role=dialog]").count() === 0);
  check("then it opens", await there(p.locator(".sheet-presence [role=dialog]")) && String(got) === "extras"); });
await browser.close(); console.log(`${good} ok, ${bad} failed`); process.exit(bad ? 1 : 0);
