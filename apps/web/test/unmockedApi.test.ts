import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer as createHttpServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import { refuseUnmockedApi } from "./unmockedApi.ts";

test("a test's Vite server answers API calls itself, whatever server is configured", async (t) => {
  const reached: string[] = [];
  const live = createHttpServer((request, response) => {
    reached.push(`${request.method} ${request.url}`);
    response.end("{}");
  });
  live.listen(0, "127.0.0.1");
  await once(live, "listening");
  const port = (live.address() as AddressInfo).port;
  const directory = await mkdtemp(join(tmpdir(), "operalibre-unmocked-api-"));
  await writeFile(join(directory, "server.config"), `host = 127.0.0.1\nport = ${port}\n`);
  const previous = process.env.OPERALIBRE_SERVER_CONFIG;
  process.env.OPERALIBRE_SERVER_CONFIG = join(directory, "server.config");
  const named = t.mock.method(console, "error", () => {});
  const web = fileURLToPath(new URL("../", import.meta.url));
  // The proxy is set to the live server, so only the plugin can keep a call from it.
  const vite = await createServer({
    root: web, configFile: join(web, "vite.config.ts"), logLevel: "silent", plugins: [refuseUnmockedApi()],
    server: { host: "127.0.0.1", port: 0, watch: null, ws: false }, optimizeDeps: { noDiscovery: true }
  });
  try {
    await vite.listen();
    assert.equal(Object.values(vite.config.server.proxy!).map((rule) => typeof rule === "string" ? rule : rule.target)[0],
      `http://127.0.0.1:${port}`);
    const origin = `http://127.0.0.1:${(vite.httpServer!.address() as AddressInfo).port}`;
    for (const method of ["GET", "PUT", "PUT"]) {
      const response = await fetch(`${origin}/api/books/one/progress?x=1`, { method, body: method === "PUT" ? "{}" : undefined });
      assert.equal(response.status, 501);
      assert.deepEqual(await response.json(), { error: `No mock for ${method} /api/books/one/progress` });
    }
    assert.deepEqual(reached, []);
    assert.deepEqual(named.mock.calls.map((call) => call.arguments[0]),
      ["No mock for GET /api/books/one/progress", "No mock for PUT /api/books/one/progress"]);
  } finally {
    await vite.close();
    live.close();
    if (previous === undefined) delete process.env.OPERALIBRE_SERVER_CONFIG;
    else process.env.OPERALIBRE_SERVER_CONFIG = previous;
    await rm(directory, { recursive: true, force: true });
  }
});
