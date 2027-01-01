import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { mkdir } from "node:fs/promises";
import path from "node:path";

const origin = process.env.OPERALIBRE_GIFT_TEST_ORIGIN ?? "http://127.0.0.1:5199";
const inventory = { bookId: "server-book", title: "The server's trusted title", maxBytes: 5000, assets: [
  { id: "metadata", kind: "metadata", fileName: "metadata.json", sizeBytes: 10, available: true },
  { id: "ebook", kind: "ebook", fileName: "book.epub", sizeBytes: 100, available: true },
  { id: "cover", kind: "cover", fileName: "cover.jpg", sizeBytes: 20, available: true },
  { id: "audio", kind: "audio", fileName: "audio.m4b", sizeBytes: 1000, available: true },
  { id: "alignment", kind: "alignment", fileName: "sync.json", sizeBytes: 30, available: true, requiresAssetIds: ["ebook", "audio"] },
  { id: "protected", kind: "ebook", fileName: "protected.epub", sizeBytes: 100, available: false, disabledReason: "DRM-protected; unavailable." },
], defaultSelectedAssetIds: ["metadata", "ebook", "cover", "audio"] };
const gift = { giftUrl: `https://owner.example/gift#gift=${"a".repeat(64)}&broker=https%3A%2F%2Fowner.example&key=${"b".repeat(43)}&signing=${"c".repeat(43)}&id=gift____________`, expiresAt: 2000000000, managementToken: "PRIVATE_MANAGEMENT_TOKEN__________" };

async function fixture(browser, options = {}) {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 } });
  const page = await context.newPage();
  const requests = [], errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route("**/api/books/server-book/gift-inventory", async route => {
    requests.push({ type: "inventory", method: route.request().method() });
    if (options.inventory) return options.inventory(route);
    await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(inventory) });
  });
  await page.route("**/api/shares/selected", async route => {
    requests.push({ type: "create", method: route.request().method(), body: route.request().postDataJSON() });
    if (options.create) return options.create(route);
    await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(gift) });
  });
  return { page, context, requests, errors };
}

async function fullyVisibleInSheet(control) {
  return control.evaluate(element => {
    const area = element.closest(".gift-share-body").getBoundingClientRect();
    const bounds = element.getBoundingClientRect();
    return bounds.top >= area.top - 1 && bounds.bottom <= area.bottom + 1
      && bounds.left >= area.left - 1 && bounds.right <= area.right + 1;
  });
}

test("the relay warning follows the link's actual settings and stays out of the request", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    for (const [before, after] of [[false, true], [true, false], [undefined, undefined]]) {
      const f = await fixture(browser, {
        inventory: route => route.fulfill({ json: { ...inventory, relayConfigured: before } }),
        create: route => route.fulfill({ json: { ...gift, relayConfigured: after } }),
      });
      await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
      await f.page.getByRole("button", { name: "Gift this book" }).click();
      await f.page.getByRole("heading", { name: inventory.title }).waitFor();
      const warning = f.page.getByText(/the cover may load while the download fails/);
      assert.equal(await warning.isVisible(), before === false);
      await f.page.getByLabel(/I have the right to share/).check();
      await f.page.getByRole("button", { name: "Create gift link" }).click();
      await f.page.getByLabel("Private gift URL").waitFor();
      assert.equal(await warning.isVisible(), after === false);
      assert.equal("relayConfigured" in f.requests.at(-1).body, false);
      await f.context.close();
    }
  } finally { await browser.close(); }
});

test("a rejected long link can be retried at 15 minutes without losing the selection or note", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const f = await fixture(browser, { create: route => route.request().postDataJSON().expiresInSeconds > 900
      ? route.fulfill({ status: 409, json: { message: "The gift broker rejected this link duration. PRIVATE_DIAGNOSTICS" } })
      : route.fulfill({ json: gift }) });
    await f.page.setViewportSize({ width: 320, height: 568 });
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    const expiry = f.page.getByLabel("Link works for");
    await expiry.selectOption("3600");
    await f.page.getByLabel("Personal message (optional)").fill("Keep this note");
    await f.page.getByLabel(/I have the right to share/).check();
    const create = f.page.getByRole("button", { name: "Create gift link" });
    await create.click();
    const advice = f.page.getByRole("alert").filter({ hasText: /Choose 15 minutes/ });
    await advice.waitFor();
    assert.ok(await fullyVisibleInSheet(advice));
    assert.ok(await fullyVisibleInSheet(expiry));
    assert.equal((await f.page.locator("body").innerText()).includes("PRIVATE_DIAGNOSTICS"), false);
    await expiry.selectOption("900");
    assert.equal(await f.page.getByRole("alert").count(), 0);
    await create.click();
    await f.page.getByLabel("Private gift URL").waitFor();
    const attempts = f.requests.filter(r => r.type === "create");
    assert.deepEqual(attempts[1].body, { ...attempts[0].body, expiresInSeconds: 900 });
    assert.equal(attempts[1].body.personalMessage, "Keep this note");
    await f.context.close();
  } finally { await browser.close(); }
});

test("on a small screen, blocked slots and busy transfers give distinct, visible recovery steps", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const messages = ["Too many retained share invitations.", "Share transfer capacity is full."];
    const f = await fixture(browser, { create: route => route.fulfill({ status: 429, json: { message: messages.shift() + " PRIVATE_DIAGNOSTICS" } }) });
    await f.page.setViewportSize({ width: 320, height: 568 });
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    for (const advice of ["Retry broker cleanup", "after a gift finishes or expires"]) {
      await f.page.getByLabel(/I have the right to share/).check();
      await f.page.getByRole("button", { name: "Create gift link" }).click();
      const alert = f.page.getByRole("alert").filter({ hasText: advice });
      await alert.waitFor();
      await f.page.waitForFunction(() => {
        const bounds = document.querySelector(".gift-share-body").getBoundingClientRect();
        const message = document.querySelector('[role="alert"]').getBoundingClientRect();
        return message.top >= bounds.top - 1 && message.bottom <= bounds.bottom + 1;
      });
      assert.doesNotMatch(await alert.innerText(), /PRIVATE_DIAGNOSTICS/);
      assert.equal(await f.page.getByLabel("Private gift URL").count(), 0);
    }
    assert.deepEqual(f.errors, []);
    await f.context.close();
  } finally { await browser.close(); }
});

test("a reopened sheet can free an earlier link without losing the new gift or crossing servers", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    for (const switchServer of [false, true]) {
      const previous = { id: "A".repeat(43), title: "Earlier book", expiresAt: 2000000000 };
      const f = await fixture(browser, {
        inventory: route => route.fulfill({ json: { ...inventory, pendingGifts: [previous] } }),
      });
      const calls = [];
      await f.page.route("**/api/shares/sent/**", route => {
        calls.push([route.request().method(), new URL(route.request().url()).pathname]);
        return route.fulfill({ status: 204 });
      });
      await f.page.setViewportSize({ width: 320, height: 568 });
      await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
      await f.page.getByRole("button", { name: "Gift this book" }).click();
      const pending = f.page.getByText("Your pending gifts (1)");
      await pending.waitFor();
      assert.ok(await fullyVisibleInSheet(pending));
      await f.page.getByLabel("Personal message (optional)").fill("Keep the new note");
      await f.page.getByLabel("Link works for").selectOption("3600");
      await pending.click();
      const revoke = f.page.getByRole("button", { name: "Revoke Earlier book" });
      await revoke.click();
      await f.page.getByRole("button", { name: "Keep", exact: true }).click();
      assert.deepEqual(calls, []);
      await revoke.click();
      if (switchServer) await f.page.evaluate(() => window.senderSwitchServer("https://different.test", "another-reader"));
      await f.page.getByRole("button", { name: "Confirm revoke" }).click();
      if (switchServer) {
        await f.page.getByRole("alert").filter({ hasText: /sign-in changed/ }).waitFor();
        assert.deepEqual(calls, []);
      } else {
        await f.page.getByRole("status").filter({ hasText: "Gift revoked" }).waitFor();
        assert.deepEqual(calls, [["DELETE", `/api/shares/sent/${previous.id}`]]);
        assert.equal(await f.page.getByText("Earlier book").count(), 0);
        await f.page.getByLabel(/I have the right to share/).check();
        await f.page.getByRole("button", { name: "Create gift link" }).click();
        await f.page.getByLabel("Private gift URL").waitFor();
        const request = f.requests.find(item => item.type === "create");
        assert.equal(request.body.personalMessage, "Keep the new note");
        assert.equal(request.body.expiresInSeconds, 3600);
        assert.equal(JSON.stringify(request.body).includes(previous.id), false);
      }
      assert.deepEqual(f.errors, []);
      await f.context.close();
    }
  } finally { await browser.close(); }
});

test("changing servers cannot redirect a pending private note or selection", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const f = await fixture(browser);
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    await f.page.getByRole("heading", { name: inventory.title }).waitFor();
    await f.page.getByLabel("Personal message (optional)").fill("Private note for the original server");
    await f.page.evaluate(() => window.senderSwitchServer("https://different-server.example", "new-test-session"));
    await f.page.getByLabel(/I have the right to share/).check();
    await f.page.getByRole("button", { name: "Create gift link" }).click();
    await f.page.getByText(/connected server or sign-in changed/).waitFor();
    assert.equal(f.requests.filter(request => request.type === "create").length, 0);
    assert.deepEqual(f.errors, []);
    await f.context.close();
  } finally { await browser.close(); }
});

test("disabled sender makes no request; sender offers both direct and original links for the same gift", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const f = await fixture(browser);
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=0`);
    await f.page.getByRole("heading", { name: "Book details fixture" }).waitFor();
    assert.equal(await f.page.getByRole("button", { name: "Gift this book" }).count(), 0);
    assert.deepEqual(f.requests, []);
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
    assert.deepEqual(f.requests, []);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    await f.page.getByRole("heading", { name: inventory.title }).waitFor();
    // The existing API may migrate its empty credential vault on first use;
    // gift selections, notes and returned capabilities must not be persisted.
    const storedBefore = await f.page.evaluate(() => JSON.stringify(Object.entries(localStorage)));
    assert.deepEqual(f.requests, [{ type: "inventory", method: "GET" }]);
    assert.equal(await f.page.getByRole("checkbox", { name: /metadata.json/ }).isChecked(), true);
    assert.equal(await f.page.getByRole("checkbox", { name: /metadata.json/ }).isDisabled(), true);
    assert.equal(await f.page.getByRole("checkbox", { name: /book.epub/ }).isChecked(), true);
    assert.equal(await f.page.getByRole("checkbox", { name: /cover.jpg/ }).isChecked(), true);
    assert.equal(await f.page.getByRole("checkbox", { name: /audio.m4b/ }).isChecked(), true);
    assert.equal(await f.page.getByRole("checkbox", { name: /sync.json/ }).isDisabled(), true);
    assert.equal(await f.page.getByRole("checkbox", { name: /protected.epub/ }).isDisabled(), true);
    await f.page.getByText(/Gift size: 1.1 KiB/).waitFor();
    if (process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR) {
      await mkdir(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, { recursive: true });
      await f.page.getByRole("dialog").evaluate(dialog => Promise.all(dialog.getAnimations().map(animation => animation.finished)));
      await f.page.screenshot({ path: path.join(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, "gift-sender-selection-mobile.png"), fullPage: true });
    }
    assert.equal(await f.page.getByRole("button", { name: "Create gift link" }).isDisabled(), true);
    await f.page.getByLabel(/I have the right to share/).check();
    await f.page.getByLabel("Personal message (optional)").fill("🎁".repeat(1001));
    assert.equal(await f.page.getByRole("button", { name: "Create gift link" }).isDisabled(), true);
    await f.page.getByLabel("Personal message (optional)").fill("I thought you'd enjoy this. <script>plain text</script>");
    await f.page.getByRole("checkbox", { name: /audio.m4b/ }).check();
    await f.page.getByRole("checkbox", { name: /cover.jpg/ }).uncheck();
    await f.page.getByLabel(/I have the right to share/).check();
    await f.page.getByRole("button", { name: "Create gift link" }).click();
    await f.page.getByRole("heading", { name: "Your gift link" }).waitFor();
    assert.equal(await f.page.getByLabel("Private gift URL").inputValue(), gift.giftUrl.replace("owner.example/", "gift.operalibre.com/"));
    await f.page.getByLabel(/Use the sender’s link/).check();
    assert.equal(await f.page.getByLabel("Private gift URL").inputValue(), gift.giftUrl);
    assert.equal((await f.page.locator("body").innerText()).includes(gift.managementToken), false);
    const create = f.requests.find(request => request.type === "create");
    assert.equal(create.method, "POST");
    assert.deepEqual(create.body, { bookId: "server-book", selectedAssetIds: ["metadata", "ebook", "audio"], personalMessage: "I thought you'd enjoy this. <script>plain text</script>", expiresInSeconds: 900 });
    assert.equal(JSON.stringify(create.body).includes("sha256"), false);
    assert.equal(await f.page.evaluate(() => JSON.stringify(Object.entries(localStorage))), storedBefore);
    assert.deepEqual(f.errors, []);
    await f.page.getByRole("button", { name: "Done" }).click();
    assert.equal(await f.page.getByRole("button", { name: "Gift this book" }).evaluate(button => document.activeElement === button), true);
    await f.context.close();
  } finally { await browser.close(); }
});

test("revocation stays bound to original server and authentication after a server switch", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const f = await fixture(browser);
    const revoked = [];
    await f.page.route("**/api/shares/PRIVATE_MANAGEMENT_TOKEN__________", async route => {
      revoked.push({ url: route.request().url(), method: route.request().method(), authorization: (await route.request().allHeaders()).authorization });
      if (revoked.length === 1) await route.fulfill({ status: 401, contentType: "application/json", body: JSON.stringify({ message: "original auth expired" }) });
      else await route.fulfill({ status: 204 });
    });
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
    await f.page.evaluate(origin => window.senderSwitchServer(origin, "original-sender-auth"), origin);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    await f.page.getByRole("heading", { name: inventory.title }).waitFor();
    await f.page.getByLabel(/I have the right to share/).check();
    await f.page.getByRole("button", { name: "Create gift link" }).click();
    await f.page.getByRole("heading", { name: "Your gift link" }).waitFor();
    await f.page.evaluate(() => window.senderSwitchServer("https://new-server.example", "new-server-auth"));
    await f.page.getByRole("button", { name: "Revoke gift", exact: true }).click();
    await f.page.getByRole("alert").filter({ hasText: "Revocation could not be confirmed by the original server" }).waitFor();
    assert.deepEqual(revoked, [{ url: `${origin}/api/shares/${gift.managementToken}`, method: "DELETE", authorization: "Bearer original-sender-auth" }]);
    assert.equal(await f.page.evaluate(() => window.senderUnauthorizedCount), 0);
    assert.equal((await f.page.locator("body").innerText()).includes(gift.managementToken), false);
    assert.equal((await f.page.getByLabel("Private gift URL").inputValue()).includes(gift.managementToken), false);
    assert.equal(await f.page.evaluate(token => JSON.stringify(Object.entries(localStorage)).includes(token), gift.managementToken), false);
    await f.page.getByRole("button", { name: "Revoke gift", exact: true }).click();
    await f.page.getByRole("button", { name: "Gift revoked", exact: true }).waitFor();
    assert.equal(await f.page.getByRole("button", { name: "Gift revoked", exact: true }).isDisabled(), true);
    assert.equal(await f.page.getByRole("button", { name: "Copy gift link" }).isDisabled(), true);
    await f.page.getByRole("status").filter({ hasText: "Downloaded or offline copies cannot be recalled" }).waitFor();
    assert.equal(revoked.length, 2);
    assert.deepEqual(revoked[1], revoked[0]);
    assert.deepEqual(f.errors, []);
    await f.context.close();
  } finally { await browser.close(); }
});

test("load failure and unavailable creation never fabricate a gift link", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    let fail = true;
    const f = await fixture(browser, {
      inventory: async route => route.fulfill({ status: fail ? 503 : 200, contentType: "application/json", body: JSON.stringify(fail ? { message: "disabled" } : inventory) }),
      create: async route => route.fulfill({ status: 503, contentType: "application/json", body: JSON.stringify({ message: "runtime unconfigured" }) }),
    });
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    await f.page.getByRole("alert").filter({ hasText: "Gift inventory is unavailable" }).waitFor();
    assert.equal(f.requests.filter(request => request.type === "create").length, 0);
    fail = false;
    await f.page.getByRole("button", { name: "Reload contents" }).click();
    await f.page.getByRole("heading", { name: inventory.title }).waitFor();
    await f.page.getByLabel(/I have the right to share/).check();
    await f.page.getByRole("button", { name: "Create gift link" }).click();
    await f.page.getByRole("alert").filter({ hasText: "Gift creation could not be confirmed" }).waitFor();
    await f.page.getByLabel("Link works for").selectOption("3600");
    assert.match(await f.page.getByRole("alert").innerText(), /invitation might still exist/);
    assert.equal(await f.page.getByLabel("Private gift URL").count(), 0);
    await f.page.getByRole("button", { name: "Cancel", exact: true }).click();
    assert.deepEqual(f.errors, []);
    await f.context.close();
  } finally { await browser.close(); }
});

test("explicitly integrated alignment selection adds matching EPUB and all audio; broken dependencies block creation", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const f = await fixture(browser);
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1&alignmentReady=1`);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    await f.page.getByRole("heading", { name: inventory.title }).waitFor();
    const map = f.page.getByRole("checkbox", { name: /sync.json/ });
    const ebook = f.page.getByRole("checkbox", { name: /book.epub/ });
    const audio = f.page.getByRole("checkbox", { name: /audio.m4b/ });
    assert.equal(await map.isChecked(), false);
    assert.equal(await audio.isChecked(), true);
    await ebook.uncheck();
    await map.check();
    assert.equal(await ebook.isChecked(), true);
    assert.equal(await audio.isChecked(), true);
    await audio.uncheck();
    assert.equal(await f.page.getByRole("button", { name: "Create gift link" }).isDisabled(), true);
    await audio.check();
    await f.page.getByLabel(/I have the right to share/).check();
    await f.page.getByRole("button", { name: "Create gift link" }).click();
    await f.page.getByRole("heading", { name: "Your gift link" }).waitFor();
    assert.deepEqual(f.requests.find(request => request.type === "create").body.selectedAssetIds, ["metadata", "ebook", "cover", "audio", "alignment"]);
    assert.deepEqual(f.errors, []);
    await f.context.close();
  } finally { await browser.close(); }
});

test("cancelled in-flight creation ignores a late valid response and does not claim revocation", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    let release;
    const waiting = new Promise(resolve => { release = resolve; });
    const f = await fixture(browser, { create: async route => { await waiting; await route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify(gift) }).catch(() => {}); } });
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    await f.page.getByRole("heading", { name: inventory.title }).waitFor();
    await f.page.getByLabel(/I have the right to share/).check();
    await f.page.getByRole("button", { name: "Create gift link" }).click();
    await f.page.getByRole("button", { name: "Stop waiting", exact: true }).click();
    release();
    await f.page.getByRole("alert").filter({ hasText: "Stopping does not revoke it" }).waitFor();
    assert.equal(await f.page.getByLabel("Private gift URL").count(), 0);
    assert.equal(f.requests.filter(request => request.type === "create").length, 1);
    await f.page.keyboard.press("Escape");
    assert.equal(await f.page.getByRole("dialog").count(), 0);
    assert.deepEqual(f.errors, []);
    await f.context.close();
  } finally { await browser.close(); }
});

test("mounted gift actions react to enablement, installation, removal and late status responses without reloading", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage();
    let enabled = false, configured = false, reads = 0, releaseOld;
    const setups = [];
    const oldResponse = new Promise(resolve => { releaseOld = resolve; });
    page.setDefaultTimeout(5000);
    await page.addInitScript(() => {
      localStorage.setItem("operalibre.serverUrl", "https://gift-api.test");
      localStorage.setItem("operalibre.serverType", "operalibre");
    });
    await page.route("https://gift-*.test/**", async route => {
      const request = route.request(), url = new URL(request.url());
      const status = () => ({ enabled, configured, canSend: enabled && configured && url.hostname !== "gift-reader.test" });
      const headers = { "access-control-allow-origin": "https://gift-owner.test", "access-control-allow-credentials": "true", "access-control-allow-headers": "Content-Type, Authorization", "access-control-allow-methods": "GET, POST, PUT, DELETE" };
      if (request.method() === "OPTIONS") return route.fulfill({ status: 204, headers });
      if (url.pathname === "/api/experimental-features/book-gifts") {
        const snapshot = status();
        if (++reads === 1) await oldResponse;
        return route.fulfill({ headers, json: snapshot });
      }
      if (url.pathname.endsWith("/book-gifts/enabled")) {
        enabled = request.postDataJSON().enabled;
        return route.fulfill({ headers, json: status() });
      }
      if (url.pathname === "/api/admin/shares/config/cloudflare") {
        setups.push(request.postDataJSON());
        configured = true;
        return route.fulfill({ headers, json: { configured: true, brokerOrigin: "https://broker.example", ownerSecretConfigured: true, allowReaders: false, productionEnabled: false, connectivity: { iceServers: [], relayAllowed: false, requireRelay: false } } });
      }
      if (url.pathname === "/api/admin/shares/config" && request.method() === "DELETE") {
        configured = false;
        return route.fulfill({ status: 204, headers });
      }
      const response = await route.fetch({ url: `${origin}${url.pathname}${url.search}` });
      return route.fulfill({ response });
    });
    await page.goto("https://gift-owner.test/test/gift-sender.html?reactive=1");
    const action = page.getByRole("button", { name: "Gift this book", exact: true });
    await page.getByRole("button", { name: "Enable gifts", exact: true }).waitFor();
    await page.getByRole("button", { name: "Enable gifts", exact: true }).click();
    await page.getByRole("button", { name: "Install broker", exact: true }).click();
    await action.waitFor();
    const stale = page.waitForResponse(response => response.url().endsWith("/api/experimental-features/book-gifts"));
    releaseOld();
    await stale;
    assert.equal(await action.isVisible(), true);
    const update = page.waitForResponse(response => response.url().endsWith("/api/admin/shares/config/cloudflare") && response.request().method() === "POST");
    await page.getByRole("button", { name: "Update broker", exact: true }).click();
    await update;
    assert.deepEqual(setups, [
      { apiToken: "cloudflare-test-token-0123456789abcdef" },
      { apiToken: "cloudflare-test-token-0123456789abcdef", updateOnly: true, accountId: "a".repeat(32) },
    ]);
    await page.getByRole("button", { name: "Disable gifts", exact: true }).click();
    await action.waitFor({ state: "hidden" });
    await page.getByRole("button", { name: "Enable gifts", exact: true }).click();
    await action.waitFor();
    await page.getByRole("button", { name: "Remove setup", exact: true }).click();
    await action.waitFor({ state: "hidden" });
    await page.getByRole("button", { name: "Install broker", exact: true }).click();
    await action.waitFor();
    await page.evaluate(() => window.senderSwitchServer("https://gift-reader.test", "reader-session"));
    await action.waitFor({ state: "hidden" });
    assert.ok(reads >= 6);
    await page.close();
  } finally { await browser.close(); }
});

test("a narrow-screen sender can choose 24 hours and sends that lifetime to the server", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const f = await fixture(browser);
    await f.page.setViewportSize({ width: 320, height: 667 });
    await f.page.goto(`${origin}/test/gift-sender.html?enabled=1`);
    await f.page.getByRole("button", { name: "Gift this book" }).click();
    const duration = f.page.getByLabel("Link works for", { exact: true });
    await duration.waitFor();
    assert.equal(await duration.inputValue(), "900");
    assert.ok(await fullyVisibleInSheet(duration));
    await duration.selectOption("86400");
    const box = await duration.boundingBox();
    assert.ok(box.x >= 0 && box.x + box.width <= 320);
    await f.page.getByLabel(/I have the right to share/).check();
    await f.page.getByRole("button", { name: "Create gift link" }).click();
    await f.page.getByRole("heading", { name: "Your gift link" }).waitFor();
    assert.equal(f.requests.find(request => request.type === "create").body.expiresInSeconds, 86400);
    assert.deepEqual(f.errors, []);
    await f.context.close();
  } finally { await browser.close(); }
});
