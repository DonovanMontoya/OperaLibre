import type { Page } from '@playwright/test';
import { library } from '../performance/fixtures';

export type Answer = { status?: number; json?: unknown; headers?: Record<string, string> };

/** Opens Administration as the owner. `answers` replaces what a path answers. */
export async function openAdministration(page: Page, url: string, answers: Record<string, () => Answer | 'gone'> = {}) {
  const user = { id: 'u', username: 'Ann', isAdmin: true, isOwner: true, allowedBookIds: null, libationAccess: 'none', createdAt: '1700000000' };
  const lists = { accounts: [], books: [], jobs: [], checks: [], recentBooks: [], streakCalendar: [] };
  const standing: Record<string, unknown> = {
    '/api/auth/status': { setupRequired: false, user, mediaToken: 'fixture' },
    '/api/auth/me': user,
    '/api/books': library(1),
    '/api/users': [user],
    '/api/update/channel': { channel: 'stable', currentVersion: '0.6.0' },
    '/api/frontend-update': { currentVersion: '0.6.0', latestVersion: '0.6.0', updateAvailable: false, canAutoUpdate: true, releaseUrl: '', publishedAt: null, notes: null, message: null },
    '/api/library/faststart': { available: false, books: [], pendingFiles: 0, pendingBytes: 0 },
    '/api/profile/stats': lists, '/api/libation/status': lists, '/api/libation/setup': lists, '/api/me/libro': lists
  };
  await page.addInitScript(() => localStorage.setItem('operalibre.serverUrl', location.origin));
  await page.route('**/api/**', route => {
    const path = new URL(route.request().url()).pathname;
    const answer = answers[path]?.();
    if (answer === 'gone') return route.abort();
    if (answer) return route.fulfill({ status: 200, ...answer });
    return route.fulfill({ json: path in standing ? standing[path] : path.startsWith('/api/experimental-features/') ? {} : [] });
  });
  await page.goto(url);
  await page.getByRole('button', { name: 'Account menu' }).click();
  await page.getByRole('menuitem', { name: /^Administration/ }).click();
}
