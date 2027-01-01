import { test, expect, type CDPSession, type Page } from '@playwright/test';
import { useViteServer } from './viteServer';
import { library } from '../performance/fixtures';

const site = useViteServer();

// Playwright hides scrollbars, which also hides this bug: it needs the kind
// that takes up space, as desktop browsers on Windows and Linux have.
test.use({ launchOptions: { ignoreDefaultArgs: ['--hide-scrollbars'] } });

async function openShelf(page: Page, books: number) {
  await page.addInitScript(() => localStorage.setItem('operalibre.serverUrl', location.origin));
  const user = { id: 'shelf-reader', username: 'Reader', isAdmin: false, isOwner: false,
    allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
  await page.route('**/api/**', route => {
    const path = new URL(route.request().url()).pathname;
    let body: unknown = [];
    if (path === '/api/auth/status') body = { setupRequired: false, user, mediaToken: 'fixture' };
    else if (path === '/api/auth/me') body = user;
    else if (path === '/api/books') body = library(books);
    else if (path.endsWith('/progress')) body = null;
    return route.fulfill({ json: body });
  });
  await page.goto(site.url);
  // macOS overlays the scrollbar even when Chromium shows it. Give the
  // fixture a gutter that takes up space so the control exercises layout.
  await page.addStyleTag({ content: '.library-pane::-webkit-scrollbar { width: 15px; }' });
  await expect(page.locator('.book-row').first()).toBeVisible();
}

type TraceEvent = { name: string; args: { data?: { reason?: string; nodeName?: string } } };

/** How often the shelf's scrollbar comes or goes while the player's text changes ten times. */
async function shelfScrollbarChanges(page: Page, cdp: CDPSession) {
  const events: TraceEvent[] = [];
  const collect = ({ value }: { value: unknown[] }) => { events.push(...value as TraceEvent[]); };
  cdp.on('Tracing.dataCollected', collect);
  const complete = new Promise(resolve => cdp.once('Tracing.tracingComplete', resolve));
  await cdp.send('Tracing.start', { transferMode: 'ReportEvents',
    categories: 'devtools.timeline,disabled-by-default-devtools.timeline.invalidationTracking' });
  await page.locator('.player-pane').evaluate(async pane => {
    const clock = pane.appendChild(document.createElement('span'));
    for (let second = 0; second < 10; second += 1) {
      clock.textContent = `0:0${second}`;
      await new Promise(requestAnimationFrame);
    }
    clock.remove();
  });
  await cdp.send('Tracing.end');
  await complete;
  cdp.off('Tracing.dataCollected', collect);
  return events.filter(({ name, args }) => name === 'LayoutInvalidationTracking'
    && args.data?.reason === 'Scrollbar changed' && args.data.nodeName?.includes('library-pane')).length;
}

test('the player\'s clock does not lay out the shelf again', async ({ page }) => {
  await openShelf(page, 100);
  const cdp = await page.context().newCDPSession(page);
  expect(await shelfScrollbarChanges(page, cdp)).toBe(0);

  // A row sized by its content takes the shelf's scrollbar away and puts it
  // back on every change. Seeing that here shows the count above can fail.
  await page.locator('.web-shell').evaluate(shell => { (shell as HTMLElement).style.gridTemplateRows = 'auto'; });
  expect(await shelfScrollbarChanges(page, cdp)).toBeGreaterThanOrEqual(10);
});
