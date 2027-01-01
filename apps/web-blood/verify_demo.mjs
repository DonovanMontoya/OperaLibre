// The demo that comes with the app, without any server. Usage: see verify_lib.mjs.
import { scenario, done } from "./verify_lib_settings.mjs"; import { inside } from "./reader_books.mjs";
const wait = ms => p => p.waitForTimeout(ms), all = (...l) => async p => { for (const f of l) await f(p); }, press = n => p => p.getByRole("button", { name: n }).first().click();
const NOW = "2026-06-17T09:30:00Z", base = { now: NOW, settle: 12, width: 1200, height: 900, api: {}, ignore: [] };
const enter = all(p => p.getByRole("button", { name: /Explore the/ }).first().click(), wait(500)), book = p => p.locator('[data-book-id="demo-alice-wonderland"]').first().click();
const ledger = all(p => p.locator(".account-button").click(), p => p.getByRole("menuitem", { name: "Reader's ledger" }).click(), wait(300)), away = p => p.evaluate(() => { for (const k of Object.keys(localStorage)) if (!/demoMode|serverUrl|offlineUser/.test(k)) localStorage.removeItem(k); });
const place = (seconds, finished = null) => ({ "operalibre.demoMode": "true", "operalibre.demoProgress.demo-alice-wonderland": JSON.stringify({ bookId: "demo-alice-wonderland", trackId: "demo-alice-t1", positionSeconds: seconds, bookPositionSeconds: seconds, durationSeconds: 127.2, updatedAt: "2026-06-16T09:30:00.000Z", finishedOverride: finished }) });
for (const [width, height] of [[1200, 900], [390, 844]]) scenario(`demo at ${width}`, { ...base, width, height, steps: [["entered", enter], ["reload", all(p => p.reload(), wait(500))]] });
scenario("demo, a book", { ...base, store: { "operalibre.demoMode": "true" }, steps: [["its page", book], ["the ledger", ledger], ["closed", p => p.locator(".profile-back").click()]] });
scenario("demo, begun", { ...base, store: place(63.5), steps: [["its page", book], ["the ledger", ledger]] });
scenario("demo, finished", { ...base, store: place(127.2, true), steps: [["its page", book], ["the ledger", ledger]] });
scenario("demo, left", { ...base, store: place(20), steps: [["left", all(p => p.locator(".account-button").click(), p => p.getByRole("menuitem", { name: "Sign out" }).click(), wait(400))]] });
// The book that comes with it can be read, and followed while it is read aloud.
const read = all(p => p.locator(".book-action-read").first().click(), p => p.locator(".epub-pagefoot").waitFor(), wait(1200));
const shut = p => p.locator(".epub-room-button[aria-label='Close the reader']").first().click();
const seen = { ...base, hide: [".epub-container"], also: inside, store: { "operalibre.demoMode": "true" } };
const to = s => all(p => p.locator("main > audio").evaluate((x, s) => { x.currentTime = s; }, s), wait(400)), begin = all(book, wait(300), p => p.locator("main > audio").evaluate(x => { x.muted = true; }), p => p.getByRole("button", { name: /^Play / }).first().click(), wait(700), p => p.locator("main > audio").evaluate(x => x.pause()), to(1));
// The place is that of a sound that really played, a little further in one than in the other.
scenario("demo, following", { ...seen, unkept: "progress", hide: [".epub-container", ".library-pane", ".player-pane"], steps: [["open", all(begin, p => p.locator(".native-now-read").first().click(), p => p.locator(".epub-pagefoot").waitFor(), wait(1200))], ["follow", all(p => p.locator("[aria-label='Follow narration']").first().click(), wait(600))], ["a later sentence", to(40.2)], ["near the end", to(115)]] });
scenario("demo, reading", { ...seen, steps: [["open", all(book, read)], ["the next page", all(p => p.keyboard.press("ArrowRight"), wait(600))], ["closed", all(shut, wait(300))]] });
// The year in review, told of the one book. It is on offer in December.
const play = p => p.keyboard.press("Space"), next = p => p.keyboard.press("ArrowRight"), year = { ...base, noGl: true, settle: 14, store: { "operalibre.demoMode": "true" } }, told = all(ledger, p => p.locator(".wrapped-entry").click(), wait(700), play);
for (const [name, now, zone] of [["", "2025-12-20T20:15:00Z", "UTC"], [" in Tokyo", "2027-11-30T23:30:00Z", "Asia/Tokyo"]]) scenario(`demo, its year${name}`, { ...year, now, zone, steps: [["opened", told], ...Array.from({ length: 13 }, (_, i) => [`page ${i + 2}`, all(next, wait(150))]), ["again", all(press("Replay"), play)], ["closed", p => p.keyboard.press("Escape")], ["reload", p => p.reload()]] });
scenario("demo, its year on a phone", { ...year, now: "2025-12-20T20:15:00Z", width: 390, height: 844, steps: [["opened", all(p => p.locator(".library-open-btn, .empty-player-browse").first().click(), told)], ...Array.from({ length: 13 }, (_, i) => [`page ${i + 2}`, all(next, wait(150))])] });
await done();
