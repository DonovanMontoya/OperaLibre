import { test } from '@playwright/test';
import { createServer, type ViteDevServer } from 'vite';
import { refuseUnmockedApi } from '../unmockedApi';

const ENV_KEY = 'OPERALIBRE_LIFECYCLE_VITE_URL';

/** Uses the shared lifecycle Vite server, or starts one when a spec runs standalone. */
export function useViteServer() {
  let server: ViteDevServer | undefined;
  test.beforeAll(async () => {
    if (process.env[ENV_KEY]) return;
    server = await createServer({ plugins: [refuseUnmockedApi()], server: { host: '127.0.0.1', port: 0 } });
    await server.listen();
  });
  test.afterAll(async () => { await server?.close(); });
  return {
    get url() { return process.env[ENV_KEY] ?? server!.resolvedUrls!.local[0]; }
  };
}
