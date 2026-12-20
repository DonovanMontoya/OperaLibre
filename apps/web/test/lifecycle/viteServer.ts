import { test, type BrowserContext, type Page } from '@playwright/test';
import { createServer, type ViteDevServer } from 'vite';

const ENV_KEY = 'OPERALIBRE_LIFECYCLE_VITE_URL';

const sleep = (ms: number) => new Promise<void>(resolve => setTimeout(resolve, ms));

// Probe: if a page stops answering Runtime.evaluate, pause its debugger and
// print where the main thread is. paused=false means it is stuck outside JS.
async function watchPage(page: Page, label: string) {
  let cdp;
  try {
    cdp = await page.context().newCDPSession(page);
    await cdp.send('Debugger.enable');
  } catch { return () => undefined; }
  const session = cdp;
  let stopped = false;
  let reported = false;
  void (async () => {
    while (!stopped) {
      await sleep(2000);
      if (stopped || reported) return;
      const answered = await Promise.race([
        session.send('Runtime.evaluate', { expression: '1' }).then(() => true, () => true),
        sleep(8000).then(() => false)
      ]);
      if (answered || stopped) continue;
      reported = true;
      console.log(`HANG-WATCHDOG ${label}: page did not answer evaluate for 8s (${new Date().toISOString()}, ${page.url()})`);
      const paused = new Promise<any>(resolve => session.once('Debugger.paused', resolve));
      await Promise.race([session.send('Debugger.pause').catch(error => console.log(`HANG-WATCHDOG pause failed: ${error}`)), sleep(5000)]);
      const event = await Promise.race([paused, sleep(15000).then(() => null)]);
      console.log(`HANG-WATCHDOG ${label}: paused=${!!event} reason=${event?.reason ?? '-'}`);
      for (const frame of event?.callFrames ?? []) {
        console.log(`HANG-WATCHDOG   at ${frame.functionName || '<anonymous>'} ${frame.url}:${frame.location.lineNumber + 1}:${(frame.location.columnNumber ?? 0) + 1}`);
      }
      let parent = event?.asyncStackTrace;
      while (parent) {
        console.log(`HANG-WATCHDOG   -- async ${parent.description ?? ''}`);
        for (const frame of parent.callFrames ?? []) console.log(`HANG-WATCHDOG   at ${frame.functionName || '<anonymous>'} ${frame.url}:${frame.lineNumber + 1}:${frame.columnNumber + 1}`);
        parent = parent.parent;
      }
      if (event) await session.send('Debugger.resume').catch(() => undefined);
    }
  })();
  return () => { stopped = true; void session.detach().catch(() => undefined); };
}

/** Uses the shared lifecycle Vite server, or starts one when a spec runs standalone. */
export function useViteServer() {
  let server: ViteDevServer | undefined;
  test.beforeAll(async () => {
    if (process.env[ENV_KEY]) return;
    server = await createServer({ server: { host: '127.0.0.1', port: 0 } });
    await server.listen();
  });
  test.afterAll(async () => { await server?.close(); });
  const stops: (() => void)[] = [];
  test.beforeEach(async ({ context }: { context: BrowserContext }, testInfo) => {
    const watch = (page: Page) => { void watchPage(page, testInfo.titlePath.join(' > ')).then(stop => stops.push(stop)); };
    context.pages().forEach(watch);
    context.on('page', watch);
  });
  test.afterEach(() => { stops.splice(0).forEach(stop => stop()); });
  return {
    get url() { return process.env[ENV_KEY] ?? server!.resolvedUrls!.local[0]; }
  };
}
