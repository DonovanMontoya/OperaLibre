import { expect, test, type Locator } from '@playwright/test';
import { useViteServer } from './viteServer';

const site = useViteServer();

test('a safe-area change reveals the reader and returns to playback while the EPUB is pending', async ({ page }) => {
  await page.addInitScript(() => {
    let count = 0;
    Object.assign(window, {
      CapacitorCustomPlatform: { name: 'ios' },
      Capacitor: {
        PluginHeaders: [{ name: 'NativeTabs', methods: ['configure', 'hide', 'reveal', 'addListener', 'removeListener']
          .map(name => ({ name, rtype: 'promise' })) }],
        nativeCallback: () => '',
        nativePromise: async (_plugin: string, method: string) => {
          if (method === 'configure') return { viewportChanged: false };
          if (method === 'reveal') document.documentElement.dataset.reveals = String(++count);
        }
      }
    });
  });
  await page.route('**/entries/META-INF/container.xml', async route => {
    await new Promise<void>(resolve => page.once('close', () => resolve()));
    await route.abort();
  });
  await page.goto(site.url + 'test/reader-catch-up.html?tabs&immersive&narration&streaming');
  const reveals = () => page.evaluate(() => Number(document.documentElement.dataset.reveals));
  await expect.poll(reveals).toBe(1);
  await page.clock.install();
  await page.clock.pauseAt(new Date(Date.now() + 1000));
  await page.getByText('Open ebook').click();
  // Allow the layout and paint frames, without reaching the resize fallback.
  await page.clock.runFor(150);
  expect(await reveals()).toBe(2);
  await expect(page.locator('.epub-loading')).toBeVisible();
  await page.getByLabel('Close the reader', { exact: true }).click();
  await page.clock.runFor(150);
  expect(await reveals()).toBe(3);
  await expect(page.locator('.epub-reader')).toHaveCount(0);
});

test.describe('iOS reader controls', () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });

  test.beforeEach(async ({ page }) => {
    await page.addInitScript(() => {
      Object.assign(window, {
        CapacitorCustomPlatform: { name: 'ios' },
        Capacitor: {
          PluginHeaders: [{ name: 'Haptics', methods: [{ name: 'impact', rtype: 'promise' }] }],
          nativePromise: async (plugin: string, method: string, options: { style: string }) => {
            if (plugin === 'Haptics' && method === 'impact') document.documentElement.dataset.impact = options.style;
          }
        }
      });
      document.addEventListener('readystatechange', () => document.documentElement.classList.add('platform-ios'));
    });
    await page.goto(site.url + 'test/reader-catch-up.html?immersive&narration');
    await expect(page.locator('.epub-stage iframe')).toHaveCount(1);
    await page.getByRole('button', { name: 'Play', exact: true }).tap();
    await expect(page.getByRole('button', { name: 'Pause', exact: true })).toBeVisible();
  });

  const hold = (control: Locator, order: 'before' | 'after') => control.evaluate(async (button, order) => {
    const box = button.getBoundingClientRect();
    const finger = { clientX: box.left + box.width / 2, clientY: box.top + box.height / 2 };
    const touch = (type: string) => button.dispatchEvent(Object.assign(
      new Event(type, { bubbles: true, cancelable: true }),
      { touches: type === 'touchstart' ? [finger] : [], changedTouches: [finger] }
    ));
    const click = () => button.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 }));
    touch('touchstart');
    await new Promise(resolve => setTimeout(resolve, 650));
    if (order === 'before') click();
    touch('touchend');
    if (order === 'after') click();
  }, order);

  test('holding skip moves once and the next tap still works', async ({ page }) => {
    const position = page.getByLabel('Narration position');
    const back = page.getByRole('button', { name: 'Back 15 seconds' });
    await hold(page.getByRole('button', { name: 'Forward 30 seconds' }), 'after');
    await expect(position).toHaveValue('30');
    await hold(back, 'before');
    await expect(position).toHaveValue('15');
    await back.tap();
    await expect(position).toHaveValue('0');
  });

  for (const order of ['before', 'after'] as const) {
    test(`holding Pause toggles once when a browser click arrives ${order} touchend`, async ({ page }) => {
      const transport = page.locator('.epub-audiobar-play');
      await hold(transport, order);
      await expect(transport).toHaveAccessibleName('Play', { timeout: 1000 });
      await transport.tap();
      await expect(transport).toHaveAccessibleName('Pause');
    });
  }

  test('a touch activates once, sliding off cancels, and X works without a browser click', async ({ page }) => {
    const close = page.getByLabel('Close the reader', { exact: true });
    const release = (outside: boolean) => close.evaluate((button, outside) => {
      const box = button.getBoundingClientRect();
      const finger = { clientX: box.left + box.width / 2, clientY: box.top + box.height / 2 };
      const send = (type: string, touches: typeof finger[]) => {
        const event = new Event(type, { bubbles: true, cancelable: true });
        Object.assign(event, { touches, changedTouches: [finger] });
        return button.dispatchEvent(event);
      };
      send('touchstart', [finger]);
      if (outside) finger.clientY += 100;
      return send('touchend', []);
    }, outside);
    expect(await release(true)).toBe(false);
    await expect(close).toBeVisible();
    await expect(page.locator('html')).not.toHaveAttribute('data-impact');
    expect(await release(false)).toBe(false);
    await expect(close).toHaveCount(0);
    await expect(page.locator('html')).toHaveAttribute('data-impact', 'LIGHT');
  });
});
