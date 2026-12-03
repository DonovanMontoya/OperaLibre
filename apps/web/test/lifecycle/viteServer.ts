import { test } from '@playwright/test';
import { createServer, type ViteDevServer } from 'vite';

/** Each suite gets its own origin and Vite plugin state. */
export function useViteServer() {
  let server: ViteDevServer;
  test.beforeAll(async () => {
    server = await createServer({ server: { host: '127.0.0.1', port: 0 } });
    await server.listen();
  });
  test.afterAll(async () => { await server?.close(); });
  return {
    get url() { return server.resolvedUrls!.local[0]; }
  };
}
