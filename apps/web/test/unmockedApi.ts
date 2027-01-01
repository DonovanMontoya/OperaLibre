import type { Plugin } from 'vite';

/**
 * Answers every API call that reaches a test's Vite server, so that the dev
 * proxy never passes one on to a real server running on this machine. Each
 * call is named once: it is a mock the test is missing.
 */
export function refuseUnmockedApi(): Plugin {
  const named = new Set<string>();
  return {
    name: 'operalibre-refuse-unmocked-api',
    configureServer(server) {
      // Registered before Vite adds its proxy, and so reached first.
      server.middlewares.use((request, response, next) => {
        const path = request.originalUrl?.split('?')[0] ?? '';
        if (!path.startsWith('/api')) return next();
        const call = `${request.method} ${path}`;
        if (!named.has(call)) {
          named.add(call);
          console.error(`No mock for ${call}`);
        }
        request.resume();
        response.writeHead(501, { 'Content-Type': 'application/json' });
        response.end(JSON.stringify({ error: `No mock for ${call}` }));
      });
    }
  };
}
