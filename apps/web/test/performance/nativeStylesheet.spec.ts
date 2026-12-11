import { test, expect } from '@playwright/test';

// The built page links a stylesheet without the phone apps' rules. A phone app
// must swap in the complete copy before its first render (stylesheetSplit.ts).
// Only this suite serves the built dist, so the swap is checked here.
for (const platform of ['web', 'android'] as const) {
  test(`${platform} page ends up with the stylesheet it needs`, async ({ page }) => {
    const errors: string[] = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/api/**', route => route.fulfill({ status: 503, json: { message: 'offline fixture' } }));
    if (platform !== 'web') {
      await page.addInitScript(() => {
        const bridge = window as typeof window & { CapacitorCustomPlatform: unknown; Capacitor: unknown };
        bridge.CapacitorCustomPlatform = { name: 'android' };
        // Every native call answers with nothing; the launch needs only the page.
        bridge.Capacitor = { PluginHeaders: [], nativePromise: async () => undefined, nativeCallback: () => '' };
      });
    }
    await page.goto('/');
    await expect(page.locator('#root > *').first()).toBeAttached();
    const sheets = await page.evaluate(() => Array.from(document.styleSheets).map(sheet => ({
      href: sheet.href ?? '',
      marked: Array.from(sheet.cssRules).slice(0, 8).some(rule => (rule as CSSStyleRule).selectorText === '#operalibre-trimmed-stylesheet'),
      rules: sheet.cssRules.length
    })));
    const complete = sheets.filter(sheet => sheet.href.endsWith('/assets/native-app-styles.css'));
    const trimmed = sheets.filter(sheet => sheet.marked);
    if (platform === 'web') {
      expect(complete).toHaveLength(0);
      expect(trimmed).toHaveLength(1);
    } else {
      expect(complete).toHaveLength(1);
      expect(complete[0]!.rules).toBeGreaterThan(1000);
      expect(trimmed, 'the trimmed copy is dropped once the complete one applies').toHaveLength(0);
      expect(await page.evaluate(() => document.documentElement.classList.contains('native-app'))).toBe(true);
    }
    expect(errors).toEqual([]);
  });
}
