import { test, expect } from '@playwright/test';
import config from '../../capacitor.config';

// Check the entry point Capacitor ships, plus shells still opening index.html.
for (const [platform, entry] of [
  ['web', '/'], ['android', '/'], ['android', config.server!.appStartPath!], ['ios', config.server!.appStartPath!]
] as const) {
  test(`${platform} page at ${entry} loads the stylesheet it needs`, async ({ page }) => {
    const errors: string[] = [];
    const requests: string[] = [];
    page.on('request', request => requests.push(new URL(request.url()).pathname));
    page.on('pageerror', error => errors.push(error.message));
    await page.route('**/api/**', route => route.fulfill({ status: 503, json: { message: 'offline fixture' } }));
    if (platform !== 'web') {
      await page.addInitScript(platform => {
        const bridge = window as typeof window & { CapacitorCustomPlatform: unknown; Capacitor: unknown };
        bridge.CapacitorCustomPlatform = { name: platform };
        // Every native call answers with nothing; the launch needs only the page.
        bridge.Capacitor = { PluginHeaders: [], nativePromise: async () => undefined, nativeCallback: () => '' };
      }, platform);
    }
    await page.goto(entry);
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
      if (entry !== '/') {
        expect(requests.filter(path => /\/assets\/(index-.*|native-app-styles)\.css$/.test(path)))
          .toEqual(['/assets/native-app-styles.css']);
      }
    }
    expect(errors).toEqual([]);
  });
}
