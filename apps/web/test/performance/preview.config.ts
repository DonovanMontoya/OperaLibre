// Serve only the built fixtures. WebKit can finish keepalive requests after
// Playwright releases the page routes. Never forward them to a dev server.
import { defineConfig } from 'vite';

export default defineConfig({ appType: 'mpa' });
