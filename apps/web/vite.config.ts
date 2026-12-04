import path from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, loadEnv, type ViteDevServer } from "vite";
import react from "@vitejs/plugin-react";
import { devProxyTarget, validateViteApiBase } from "../../script/dev_proxy.mjs";

const webRoot = path.dirname(fileURLToPath(import.meta.url));

const frontendVersion = (process.env.OPERALIBRE_VERSION ?? "dev")
  .trim()
  .replace(/^[vV]/, "");

export default defineConfig(({ command, mode, isPreview }) => {
  const viteEnv = loadEnv(mode, webRoot, "VITE_");
  validateViteApiBase({ command, isPreview, env: { ...viteEnv, ...process.env } });
  const proxyTarget = command === "serve" ? devProxyTarget() : undefined;
  // Set by `npm run testenv` to sign every request in as a test account
  // instead of the browser's own session.
  // `vite preview` also counts as serve and reuses this proxy, so it is left out.
  const sessionToken = command === "serve" && !isPreview ? process.env.OPERALIBRE_DEV_SESSION_TOKEN : undefined;
  // Once the browser signs out or in, its own session takes over until the
  // dev server restarts.
  let injectSession = Boolean(sessionToken);
  return {
    // Relative asset URLs let this production bundle run inside the macOS app.
    base: "./",
    define: {
      __OPERALIBRE_FRONTEND_VERSION__: JSON.stringify(frontendVersion),
      // Lets the browser recognize a saved server address as this same
      // proxied backend even when server.config sets a custom port. URL
      // elides the default http port (80), so recover it explicitly —
      // devProxyTarget always returns an http:// target.
      __OPERALIBRE_DEV_PROXY_PORT__: JSON.stringify(proxyTarget ? new URL(proxyTarget).port || "80" : "")
    },
    plugins: [
      react(),
      {
        name: "operalibre-frontend-version",
        generateBundle() {
          this.emitFile({
            type: "asset",
            fileName: "VERSION.txt",
            source: `${frontendVersion}\n`
          });
        }
      },
      ...(sessionToken ? [{
        name: "operalibre-testenv-session",
        configureServer(server: ViteDevServer) {
          // Signing out would end the shared test session, so it stops being
          // injected instead of being ended on the server.
          server.middlewares.use("/api/auth/logout", (_request, response, next) => {
            if (!injectSession) return next();
            injectSession = false;
            response.statusCode = 204;
            response.end();
          });
        }
      }] : [])
    ],
    server: {
      proxy: {
        "/api": {
          target: proxyTarget,
          // Browser sessions are cookies, and the server only accepts a
          // cookie-authenticated write whose Origin is its own. Present the
          // proxied request as coming from the server itself, as it would in
          // production where the server serves the app.
          changeOrigin: true,
          configure(proxy) {
            proxy.on("proxyReq", (proxyRequest, request) => {
              if (proxyRequest.getHeader("origin")) {
                proxyRequest.setHeader("origin", proxyTarget!);
              }
              if (proxyRequest.getHeader("referer")) {
                proxyRequest.setHeader("referer", `${proxyTarget}/`);
              }
              if (injectSession && request.url?.startsWith("/api/auth/login")) injectSession = false;
              // An AI agent pointed at this address brings its own token.
              const agentRequest = String(proxyRequest.getHeader("authorization") ?? "")
                .startsWith("Bearer olagent_");
              if (injectSession && !agentRequest) {
                proxyRequest.removeHeader("cookie");
                proxyRequest.setHeader("authorization", `Bearer ${sessionToken}`);
              }
            });
          }
        }
      }
    }
  };
});
