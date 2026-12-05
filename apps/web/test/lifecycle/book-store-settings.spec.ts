import { expect, test } from "@playwright/test";
import { useViteServer } from "./viteServer";

const site = useViteServer();

for (const [target, other] of [["audible", "Libro.fm"], ["libro", "Audible"]] as const) {
  test(`opening Settings for ${target} brings Book stores to the top and expands only that store`, async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(`${site.url}test/book-store-settings.html?target=${target}`);
    const wanted = page.locator("details.store-settings-group", { hasText: target === "audible" ? "Audible" : "Libro.fm" });
    const unwanted = page.locator("details.store-settings-group", { hasText: other });
    await expect(wanted).toHaveAttribute("open", "");
    await expect(unwanted).not.toHaveAttribute("open", "");
    await expect(wanted.locator("summary")).toBeInViewport({ ratio: 1 });
    await expect.poll(async () => {
      const box = await page.locator(".purchase-provider-settings").boundingBox();
      return box !== null && box.y >= 0 && box.y < 48;
    }).toBe(true);
  });
}

test("a book store taller than the screen keeps its heading on screen", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`${site.url}test/book-store-settings.html?target=audible&tall`);
  await expect(page.locator("details.store-settings-group[open] > summary")).toBeInViewport({ ratio: 1 });
});

test("Settings opened without a destination leaves the book stores collapsed", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(`${site.url}test/book-store-settings.html`);
  await expect(page.locator("details.store-settings-group")).toHaveCount(2);
  await expect(page.locator("details.store-settings-group[open]")).toHaveCount(0);
});
