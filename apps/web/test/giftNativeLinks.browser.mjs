import test from "node:test";
import assert from "node:assert/strict";
import { chromium } from "playwright";
import { mkdir } from "node:fs/promises";
import path from "node:path";

const fragment = `gift=${"a".repeat(64)}&broker=${encodeURIComponent("https://owner.example")}&key=${"b".repeat(43)}&signing=${"c".repeat(43)}&id=gift____________`;
const uri = `https://owner.example/gift#${fragment}`;
const base = `${process.env.OPERALIBRE_GIFT_TEST_ORIGIN ?? "http://127.0.0.1:5199"}/test/gift-native-links.html`;

test("stock HTTPS gifts go straight to consent and preview on cold and warm launches", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage();
    const direct = `https://gift.operalibre.com/gift#${fragment}`;
    await page.goto(`${base}?enabled=1&screen=connect`);
    await page.waitForFunction(() => window.nativeGiftTest?.metrics.launches === 1);
    await page.evaluate(url => window.nativeGiftTest.finish(url), direct);
    await page.getByRole("button", { name: "Not now" }).click();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 0);
    await page.evaluate(url => window.nativeGiftTest.open(url), direct);
    await page.getByRole("button", { name: "Turn on gifts and open" }).click();
    await page.getByRole("heading", { name: "Alex sent you a book" }).waitFor();
    const metrics = await page.evaluate(() => window.nativeGiftTest.metrics);
    assert.equal(metrics.lastGiftId, "gift____________");
    assert.equal(metrics.receives, 0);
  } finally { await browser.close(); }
});

test("the stock app opens only the empty gift form on cold and warm shortcuts", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage();
    page.setDefaultTimeout(8000);
    await page.goto(`${base}?enabled=1&screen=connect&progress`);
    await page.waitForFunction(() => window.nativeGiftTest?.metrics.launches === 1);
    await page.evaluate(() => window.nativeGiftTest.finish("operalibre://open-gift"));
    const input = page.getByLabel("Private gift link");
    assert.equal(await input.inputValue(), "");
    await page.getByRole("button", { name: "Cancel" }).click();
    const open = page.getByRole("button", { name: "Open a gift" });
    await open.waitFor();
    await page.evaluate(fragment => {
      for (const suffix of ["#" + fragment, "?" + fragment, "/other"]) window.nativeGiftTest.open("operalibre://open-gift" + suffix);
    }, fragment);
    await open.waitFor();
    assert.equal(await input.count(), 0);
    await page.evaluate(() => window.nativeGiftTest.open("operalibre://open-gift"));
    assert.equal(await input.inputValue(), "");
    await input.fill(uri);
    await page.getByRole("button", { name: "Preview gift" }).click();
    await page.getByRole("button", { name: "Turn on gifts and open" }).click();
    await page.getByRole("button", { name: "Skip animation" }).click();
    await page.getByRole("button", { name: "Accept book" }).click();
    await page.getByText("Connecting to the sender…").waitFor();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.receives), 1);
  } finally { await browser.close(); }
});

test("the recipient sees connection, saved bytes and verification before success", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 320, height: 568 }, reducedMotion: "reduce" });
    await page.goto(`${base}?enabled=1&progress`);
    await page.waitForFunction(() => window.nativeGiftTest?.metrics.launches === 1);
    await page.evaluate(uri => window.nativeGiftTest.finish(uri), uri);
    await page.getByRole("button", { name: "Skip animation" }).click();
    await page.getByRole("button", { name: "Accept book" }).click();
    await page.getByText("Connecting to the sender…").waitFor();
    const progress = page.getByRole("progressbar", { name: "Book download" });
    assert.equal(await progress.getAttribute("value"), null);
    await page.evaluate(() => window.reportGiftProgress(3, 12));
    await page.getByText(/Downloading your book · 25%/).waitFor();
    assert.equal(await progress.getAttribute("value"), "25");
    await page.evaluate(() => window.reportGiftProgress(12, 12));
    await page.getByText("Checking and saving your book…").waitFor();
    assert.equal(await page.getByText("Your book is in your library").count(), 0);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.receives), 1);
  } finally { await browser.close(); }
});

test("native launch boundary precedes onboarding and never receives content without acceptance", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 }, reducedMotion: "reduce" });
    const apiRequests = [];
    page.on("request", request => { if (new URL(request.url()).pathname.startsWith("/api/")) apiRequests.push(request.url()); });
    await page.goto(`${base}?enabled=1`);
    await page.getByRole("status", { name: "Opening OperaLibre" }).waitFor();
    await page.waitForFunction(() => window.nativeGiftTest.metrics.launches === 1);
    assert.equal(await page.getByRole("heading", { name: "Server onboarding fallback" }).count(), 0);
    await page.evaluate(uri => window.nativeGiftTest.finish(uri), uri);
    await page.getByRole("heading", { name: "Alex sent you a book" }).waitFor();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.fallbackMounts), 0);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.receives), 0);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.lastGiftId), "gift____________");
    assert.deepEqual(apiRequests, []);
    assert.equal(await page.evaluate(() => localStorage.length), 0);
    if (process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR) {
      await mkdir(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, { recursive: true });
      await page.screenshot({ path: path.join(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, "gift-wrapped-mobile.png"), fullPage: true });
    }
    await page.getByRole("button", { name: "Skip animation" }).click();
    const acceptBounds = await page.getByRole("button", { name: "Accept book" }).boundingBox();
    assert.ok(acceptBounds && acceptBounds.height >= 44, "mobile acceptance needs a usable touch target");
    if (process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR) await page.screenshot({ path: path.join(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, "gift-revealed-mobile.png"), fullPage: true });
    await page.getByRole("button", { name: "Decline" }).click();
    await page.getByRole("heading", { name: "Gift declined" }).waitFor();
    await page.getByRole("button", { name: "Done" }).click();
    await page.getByRole("heading", { name: "Server onboarding fallback" }).waitFor();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.receives), 0);
    // A warm launch is independent of server setup and invalid URIs do nothing.
    await page.evaluate(uri => window.nativeGiftTest.open(uri), uri.replace("gift#", "gift?server=evil#"));
    assert.equal(await page.getByRole("heading", { name: "Server onboarding fallback" }).count(), 1);
    await page.evaluate(uri => window.nativeGiftTest.open(uri), uri);
    await page.getByRole("heading", { name: "Alex sent you a book" }).waitFor();
    assert.deepEqual(apiRequests, []);
  } finally { await browser.close(); }
});

test("a missing transfer screen can be closed without losing the running app", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage();
    await page.route("**/ExperimentalGiftRoute.tsx*", route => route.abort());
    await page.goto(`${base}?enabled=1`);
    await page.waitForFunction(() => window.nativeGiftTest.metrics.launches === 1);
    await page.evaluate(() => window.nativeGiftTest.finish());
    const app = page.getByRole("heading", { name: "Server onboarding fallback" });
    await app.waitFor();
    await page.evaluate(uri => window.nativeGiftTest.open(uri), uri);
    await page.getByText("This gift could not be opened.").waitFor();
    await page.getByRole("button", { name: "Close" }).click();
    await app.waitFor();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.fallbackMounts), 1);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 0);
  } finally { await browser.close(); }
});

test("disabled gift gate performs no native lookup and rejects query URI injection", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage();
    await page.goto(`${base}?enabled=0#${fragment}`);
    await page.getByRole("heading", { name: "Server onboarding fallback" }).waitFor();
    assert.equal(await page.getByRole("button", { name: "Open a gift" }).count(), 0);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.registrations), 0);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.launches), 0);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 0);
    await page.goto(`${base}?enabled=1`);
    await page.waitForFunction(() => window.nativeGiftTest.metrics.launches === 1);
    await page.evaluate(uri => window.nativeGiftTest.finish(uri), uri.replace("gift#", "gift?gift=malicious#"));
    await page.getByRole("heading", { name: "Server onboarding fallback" }).waitFor();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 0);
  } finally { await browser.close(); }
});

test("a gift link contacts nothing until this device turns receiving on, and a later gift keeps the app running", { timeout: 15000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 }, reducedMotion: "reduce" });
    const routeRequests = [];
    page.on("request", request => {
      if (new URL(request.url()).pathname.endsWith("/ExperimentalGiftRoute.tsx")) routeRequests.push(request.url());
    });
    await page.goto(`${base}?enabled=1&receiving=off`);
    await page.waitForFunction(() => window.nativeGiftTest.metrics.launches === 1);
    await page.evaluate(() => window.nativeGiftTest.finish());
    await page.getByRole("heading", { name: "Server onboarding fallback" }).waitFor();
    await page.evaluate(uri => window.nativeGiftTest.open(uri), uri);
    await page.getByRole("heading", { name: "Someone sent you a book" }).waitFor();
    await page.locator('[data-native-tabs="hidden"]').waitFor({ state: "attached" });
    assert.equal(routeRequests.length, 0, "the app and consent prompt load without the transfer screen");
    assert.match(await page.locator("main").innerText(), /owner\.example/);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 0);
    if (process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR) {
      await mkdir(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, { recursive: true });
      await page.screenshot({ path: path.join(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, "gift-receiving-off-mobile.png"), fullPage: true });
    }
    await page.getByRole("button", { name: "Not now" }).click();
    await page.locator('[data-native-tabs="visible"]').waitFor();
    await page.getByRole("heading", { name: "Server onboarding fallback" }).waitFor();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 0);
    await page.evaluate(uri => window.nativeGiftTest.open(uri), uri);
    await page.getByRole("button", { name: "Turn on gifts and open" }).click();
    await page.getByRole("heading", { name: "Alex sent you a book" }).waitFor();
    await page.locator('[data-native-tabs="hidden"]').waitFor({ state: "attached" });
    assert.equal(routeRequests.length, 1);
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 1);
    // The app under the gift was never unmounted, so what it was doing carries on.
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.fallbackMounts), 1);
    await page.getByRole("button", { name: "Skip animation" }).click();
    await page.getByRole("button", { name: "Decline" }).click();
    await page.getByRole("button", { name: "Done" }).click();
    await page.getByRole("heading", { name: "Server onboarding fallback" }).waitFor();
    await page.locator('[data-native-tabs="visible"]').waitFor();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.fallbackMounts), 1);
  } finally { await browser.close(); }
});

test("stock recipients can paste a private HTTPS link without automatic routing or clipboard access", { timeout: 20000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 }, reducedMotion: "reduce" });
    const requests = [];
    page.on("request", request => {
      if (new URL(request.url()).hostname.endsWith(".example")) requests.push(request.url());
    });
    await page.addInitScript(() => {
      window.clipboardReads = 0;
      Object.defineProperty(navigator, "clipboard", { value: { readText() { window.clipboardReads++; return Promise.resolve(""); } } });
    });
    const custom = `operalibre://gift#${fragment}`;
    const unassociated = `https://gifts.example/gift#${fragment}`;
    await page.goto(`${base}?enabled=1&receiving=off`);
    await page.waitForFunction(() => window.nativeGiftTest?.metrics.launches === 1);
    await page.evaluate(value => window.nativeGiftTest.finish(value), custom);
    const open = page.getByRole("button", { name: "Open a gift" });
    await open.waitFor();
    await page.evaluate(value => window.nativeGiftTest.open(value), unassociated);
    await page.evaluate(value => window.nativeGiftTest.open(value), custom);
    await open.click();
    const input = page.getByLabel("Private gift link");
    await input.waitFor();
    if (process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR) {
      await mkdir(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, { recursive: true });
      await page.screenshot({ path: path.join(process.env.OPERALIBRE_GIFT_SCREENSHOT_DIR, "gift-entry-mobile.png"), fullPage: true });
    }
    await input.fill(custom);
    await page.getByRole("button", { name: "Preview gift" }).click();
    await page.getByText("Paste the complete HTTPS gift link from the sender.").waitFor();
    await input.fill(unassociated);
    await page.getByText("owner.example", { exact: true }).waitFor();
    await page.getByRole("button", { name: "Cancel" }).click();
    await open.click();
    assert.equal(await input.inputValue(), "");
    await input.fill(unassociated);
    await page.getByRole("button", { name: "Preview gift" }).click();
    await page.getByRole("heading", { name: "Someone sent you a book" }).waitFor();
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 0);
    assert.equal(await page.evaluate(() => window.clipboardReads), 0);
    assert.deepEqual(requests, []);
    assert.equal(page.url().includes(fragment), false);
    assert.equal(await page.evaluate(value => JSON.stringify([localStorage, sessionStorage]).includes(value), fragment), false);
    await page.getByRole("button", { name: "Turn on gifts and open" }).click();
    await page.getByRole("heading", { name: "Alex sent you a book" }).waitFor();
    const metrics = await page.evaluate(() => window.nativeGiftTest.metrics);
    assert.equal(metrics.previews, 1);
    assert.equal(metrics.receives, 0);
    assert.equal(metrics.fallbackMounts, 1);
  } finally { await browser.close(); }
});

test("real onboarding and Settings open gifts without signing in or resetting device preferences", { timeout: 30000 }, async () => {
  const browser = await chromium.launch({ executablePath: process.env.OPERALIBRE_TEST_CHROMIUM || undefined, headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 390, height: 844 }, reducedMotion: "reduce" });
    const apiRequests = [];
    page.on("request", request => {
      if (new URL(request.url()).pathname.startsWith("/api/")) apiRequests.push(request.url());
    });
    const open = page.getByRole("button", { name: "Open a gift" });
    await page.addInitScript(() => { window.CapacitorCustomPlatform = { name: "ios" }; });
    page.setDefaultTimeout(8000);
    const receiving = page.getByRole("switch", { name: "Receive book gifts" });
    for (const screen of ["connect", "login", "settings"]) {
      await page.goto(`${base}?enabled=1&screen=${screen}`);
      await page.waitForFunction(() => window.nativeGiftTest?.metrics.launches === 1);
      await page.evaluate(value => window.nativeGiftTest.finish(value), uri);
      if (screen === "settings") {
        await page.getByText("Behavior", { exact: true }).click();
        assert.equal(await receiving.getAttribute("aria-checked"), "false");
      }
      await open.click();
      await page.getByRole("button", { name: "Cancel" }).click();
      if (screen === "settings") assert.equal(await receiving.getAttribute("aria-checked"), "false");
      await open.waitFor();
      assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.fallbackMounts), 1);
      assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.previews), 0);
    }
    await open.click();
    await page.getByLabel("Private gift link").fill(uri);
    await page.getByRole("button", { name: "Preview gift" }).click();
    await page.getByRole("button", { name: "Turn on gifts and open" }).click();
    await page.getByRole("button", { name: "Skip animation" }).click();
    await page.getByRole("button", { name: "Decline" }).click();
    await page.getByRole("button", { name: "Done" }).click();
    await open.waitFor();
    assert.equal(await receiving.getAttribute("aria-checked"), "true");
    await receiving.click();
    assert.equal(await receiving.getAttribute("aria-checked"), "false");
    assert.equal(await page.evaluate(() => window.nativeGiftTest.metrics.fallbackMounts), 1);
    assert.deepEqual(apiRequests, []);
  } finally { await browser.close(); }
});
