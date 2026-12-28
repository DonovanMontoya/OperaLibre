import { defineConfig } from '@playwright/test';

// Specs that start the real server from ./server need the debug server binary
// and a production web build. Every other spec runs against a Vite fixture
// server, so a new spec lands in the browser project unless it is listed here.
const serverSpecs = ['playback.spec.ts', 'reading-queue.spec.ts', 'book-preview.spec.ts', 'layout.spec.ts', 'library-migration.spec.ts'];

export default defineConfig({
  testDir: './test/lifecycle',
  testMatch: '*.spec.ts',
  globalSetup: './test/lifecycle/globalSetup.ts',
  fullyParallel: true,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  // GitHub ubuntu-latest runners provide 4 vCPUs; use all 4 in CI and
  // Playwright's default (50% of local CPUs) for local runs.
  workers: process.env.CI ? 4 : undefined,
  retries: 0,
  outputDir: '../../output/lifecycle',
  reporter: 'list',
  use: {
    browserName: 'chromium',
    viewport: { width: 1440, height: 900 },
    // Keep DOM snapshots and network history for failures. Recording a
    // screencast of every frame also costs time on every passing test.
    trace: { mode: 'retain-on-failure', screenshots: false },
    screenshot: 'only-on-failure'
  },
  projects: [
    { name: 'browser', testIgnore: serverSpecs },
    { name: 'server', testMatch: serverSpecs }
  ]
});
