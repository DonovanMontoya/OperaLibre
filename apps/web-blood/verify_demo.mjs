// The demo that comes with the app, without any server. Usage: see verify_lib.mjs.
import { scenario, done } from "./verify_lib_settings.mjs";
const wait = ms => p => p.waitForTimeout(ms), all = (...l) => async p => { for (const f of l) await f(p); }, press = n => p => p.getByRole("button", { name: n }).first().click();
const NOW = "2026-06-17T09:30:00Z", base = { now: NOW, settle: 12, width: 1200, height: 900, hide: [".sentence-follow-toggle", ".spine-tabs"], api: {}, ignore: [] };
const enter = all(p => p.getByRole("button", { name: /Explore the/ }).first().click(), wait(500)), book = p => p.locator('[data-book-id="demo-alice-wonderland"]').first().click();
const ledger = all(p => p.locator(".account-button").click(), p => p.getByRole("menuitem", { name: "Reader's ledger" }).click(), wait(300)), away = p => p.evaluate(() => { for (const k of Object.keys(localStorage)) if (!/demoMode|serverUrl|offlineUser/.test(k)) localStorage.removeItem(k); });
const place = (seconds, finished = null) => ({ "operalibre.demoMode": "true", "operalibre.demoProgress.demo-alice-wonderland": JSON.stringify({ bookId: "demo-alice-wonderland", trackId: "demo-alice-t1", positionSeconds: seconds, bookPositionSeconds: seconds, durationSeconds: 127.2, updatedAt: "2026-06-16T09:30:00.000Z", finishedOverride: finished }) });
for (const [width, height] of [[1200, 900], [390, 844]]) scenario(`demo at ${width}`, { ...base, width, height, steps: [["entered", enter], ["reload", all(p => p.reload(), wait(500))]] });
scenario("demo, a book", { ...base, store: { "operalibre.demoMode": "true" }, steps: [["its page", book], ["the ledger", ledger], ["closed", p => p.locator(".profile-back").click()]] });
scenario("demo, begun", { ...base, store: place(63.5), steps: [["its page", book], ["the ledger", ledger]] });
scenario("demo, finished", { ...base, store: place(127.2, true), steps: [["its page", book], ["the ledger", ledger]] });
scenario("demo, left", { ...base, store: place(20), steps: [["left", all(p => p.locator(".account-button").click(), p => p.getByRole("menuitem", { name: "Sign out" }).click(), wait(400))]] });
await done();
