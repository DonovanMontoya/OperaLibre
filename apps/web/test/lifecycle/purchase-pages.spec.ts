import { expect, test, type Page } from "@playwright/test";
import type { JobStatus, LibationBook, LibroAccountStatus } from "../../src/types";
import { useViteServer } from "./viteServer";

const site = useViteServer();

/** Every seventh title is long enough to wrap, so rows are not all one height. */
const title = (store: string, index: number) =>
  `${store} purchase ${String(index).padStart(3, "0")}${index % 7 === 3 ? " and the long road back over the mountains in winter with everyone they had left behind" : ""}`;

function audible(count: number): LibationBook[] {
  return Array.from({ length: count }, (_, index) => ({
    catalogId: `reader:A${index}`, profileId: "reader", profileName: "Reader", accountId: "reader", asin: `A${index}`,
    title: title("Audible", index), subtitle: null, authors: `Author ${index % 9}`, narrators: "Narrator", lengthMinutes: 300 + index,
    description: null, publisher: null, bookStatus: "NotLiberated", pdfStatus: null, contentType: "Product", locale: "us",
    lastDownloaded: null, isAudiblePlus: false, coverArtUrl: null, localBookId: null
  }));
}

function libro(count: number): LibroAccountStatus {
  return { connected: true, email: "reader@example.test", syncedAt: "1700000000", jobs: [],
    accounts: [{ email: "reader@example.test", syncedAt: "1700000000" }],
    books: Array.from({ length: count }, (_, index) => ({
      accountEmail: "reader@example.test", isbn: `978${String(index).padStart(10, "0")}`, title: title("Libro", index), authors: [`Author ${index % 9}`],
      cover_url: null, audiobook_info: { narrators: ["Narrator"], duration: 36_000 }, description: "", localBookId: null
    })) };
}

async function openPurchases(page: Page, { store, count, view = "list", width = 390 }: {
  store: "Audible" | "Libro.fm"; count: number; view?: "list" | "compact" | "grid"; width?: number;
}) {
  await page.setViewportSize({ width, height: 900 });
  await page.addInitScript(mode => {
    localStorage.setItem("operalibre.serverUrl", location.origin);
    localStorage.setItem("operalibre.purchaseViewMode", mode);
  }, view);
  const user = { id: "owner", username: "Owner", isAdmin: true, isOwner: true, allowedBookIds: null, libationAccess: "direct", createdAt: "1700000000" };
  const purchases = libro(count);
  await page.route("**/api/**", async route => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/profile/wrapped" || path === "/api/libation/setup") return route.fulfill({ status: 404, json: { message: "Not found" } });
    let body: unknown = [];
    if (path === "/api/auth/status") body = { setupRequired: false, user, mediaToken: "fixture" };
    else if (path === "/api/auth/me") body = user;
    else if (path === "/api/libation/status") body = { enabled: true, cliPath: "/fixture", libationFilesDir: null, libraryRoot: "/fixture",
      accounts: [{ id: "reader", accountId: "reader", name: "Reader", locale: "us", authenticated: true }], authenticated: true, message: null, autoRefreshHours: null, manualRefreshesPerHour: 6 };
    else if (path === "/api/libation/books") body = audible(count);
    else if (path === "/api/me/libro") body = purchases;
    await route.fulfill({ json: body });
  });
  await page.goto(site.url);
  const open = page.getByRole("button", { name: "Open library", exact: true });
  await expect(page.locator(".library-pane")).toBeAttached();
  if (await open.isVisible()) await open.click();
  await page.getByRole("button", { name: "Get books" }).click();
  await page.getByRole("tab", { name: store, exact: true }).click();
  await expect(page.locator(".purchase-book-row").first()).toBeVisible();
  return purchases;
}

const row = (page: Page, name: string) => page.locator(".purchase-book-row").filter({ hasText: name });

for (const store of ["Audible", "Libro.fm"] as const) {
  const name = store === "Audible" ? "Audible" : "Libro";
  test(`a long ${store} list draws the purchases near the reader and reaches every one`, async ({ page }) => {
    test.setTimeout(90_000);
    await openPurchases(page, { store, count: 300 });
    const rows = page.locator(".purchase-book-row");
    expect(await rows.count()).toBeLessThan(130);
    const last = row(page, `${name} purchase 299`);
    await expect(last).toHaveCount(0);

    // WebKit scrolls to a focused button a frame or two later, which would undo End.
    await rows.first().getByRole("button").first().focus();
    await page.evaluate(async () => { for (let frame = 0; frame < 10; frame++) await new Promise(requestAnimationFrame); });
    await page.keyboard.press("End");
    await expect(last).toBeInViewport();
    expect(await rows.count()).toBeLessThan(130);

    const seen = await page.locator(".library-pane").evaluate(async pane => {
      const titles = new Set<string>();
      pane.scrollTop = 0;
      for (;;) {
        for (let frame = 0; frame < 3; frame++) await new Promise(requestAnimationFrame);
        const view = pane.getBoundingClientRect();
        for (const element of pane.querySelectorAll(".purchase-book-row")) {
          const box = element.getBoundingClientRect();
          if (box.bottom > view.top && box.top < view.bottom) titles.add(element.querySelector(".purchase-book-open")!.textContent);
        }
        const before = pane.scrollTop;
        pane.scrollTop += 600;
        if (pane.scrollTop === before) return titles.size;
      }
    });
    expect(seen).toBe(300);
  });
}

test("Tab crosses from a drawn page into the next one, and back from below the list", async ({ page }) => {
  await openPurchases(page, { store: "Audible", count: 300 });
  await page.locator(".purchase-book-row").nth(39).getByRole("button").last().focus();
  await page.keyboard.press("Tab");
  await expect(row(page, "Audible purchase 040").getByRole("button").first()).toBeFocused();

  await page.locator(".library-pane").evaluate(pane => { pane.scrollTop = 0; });
  await page.locator(".purchase-pages").evaluate(list => {
    const below = document.createElement("button");
    below.textContent = "Below the list";
    list.after(below);
    below.focus({ preventScroll: true });
  });
  await expect(row(page, "Audible purchase 299")).toHaveCount(0);
  await page.keyboard.press("Shift+Tab");
  await expect(row(page, "Audible purchase 299").getByRole("button").last()).toBeFocused();
});

test("a download that starts in a page left behind keeps the reader's place", async ({ page }) => {
  const purchases = await openPurchases(page, { store: "Libro.fm", count: 300 });
  const pane = page.locator(".library-pane");
  // Draw the first pages, then leave them.
  for (const top of [3000, 6000, 12_000]) {
    await pane.evaluate((element, y) => { element.scrollTop = y; }, top);
    await page.evaluate(async () => { for (let frame = 0; frame < 6; frame++) await new Promise(requestAnimationFrame); });
  }
  await expect(row(page, "Libro purchase 045")).toHaveCount(0);
  const reading = () => pane.evaluate(element => {
    const top = element.getBoundingClientRect().top;
    return [...element.querySelectorAll(".purchase-book-row")].find(item => item.getBoundingClientRect().bottom > top + 1)!.querySelector(".purchase-book-open")!.textContent;
  });
  const before = await reading();
  const job: JobStatus = { id: "job", kind: "libro-download", targetId: "owner:9780000000045", status: "running", startedAt: "1700000000", finishedAt: null,
    exitCode: null, output: "", error: null, progress: { step: "Downloading the book", fraction: null, completed: null, total: null } };
  purchases.jobs = [job];
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await page.waitForResponse("**/api/me/libro");
  expect(await reading()).toBe(before);
  await pane.evaluate(element => { element.scrollTop = 3800; });
  await expect(row(page, "Libro purchase 045").getByRole("status")).toHaveText("Downloading the book");
});

test("searching and clearing the search shows the right purchases", async ({ page }) => {
  await openPurchases(page, { store: "Audible", count: 300 });
  const search = page.getByRole("searchbox").first();
  // A search that leaves a short list keeps the rows it already has.
  const first = await page.locator(".purchase-book-row").first().elementHandle();
  await search.fill("purchase 0");
  await expect(page.locator(".library-pane")).toContainText("100 of 300 books");
  expect(await first!.evaluate(element => element.isConnected)).toBe(true);
  await page.locator(".library-pane").evaluate(pane => { pane.scrollTop = pane.scrollHeight; });
  await expect(row(page, "Audible purchase 099")).toBeInViewport();
  await search.fill("purchase 29");
  await expect(page.locator(".purchase-book-row")).toHaveCount(10);
  await search.fill("nothing like this");
  await expect(page.locator(".purchase-book-row")).toHaveCount(0);
  await search.fill("");
  await expect(page.locator(".purchase-book-row").first()).toContainText("Audible purchase 000");
});

test("short purchase lists and covers are drawn whole", async ({ page }) => {
  await openPurchases(page, { store: "Audible", count: 199 });
  await expect(page.locator(".purchase-book-row")).toHaveCount(199);
  await page.unrouteAll();
  await openPurchases(page, { store: "Audible", count: 300, view: "grid" });
  await page.getByRole("button", { name: "Grid view" }).click();
  await expect(page.locator(".purchase-book-row")).toHaveCount(300);
});
