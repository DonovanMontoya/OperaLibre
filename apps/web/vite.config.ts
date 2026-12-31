import { readdir, readFile, writeFile } from "node:fs/promises";
import { availableParallelism } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { brotliCompress, constants as zlibConstants, gzip } from "node:zlib";
import { defineConfig, loadEnv, type Plugin, type ViteDevServer } from "vite";
import react from "@vitejs/plugin-react";
import { devProxyTarget, validateViteApiBase } from "../../script/dev_proxy.mjs";
import { NATIVE_STYLESHEET_FILE, trimmedStylesheet } from "./src/stylesheetSplit.ts";

const webRoot = path.dirname(fileURLToPath(import.meta.url));

const frontendVersion = (process.env.OPERALIBRE_VERSION ?? "dev")
  .trim()
  .replace(/^[vV]/, "");

/**
 * Both the server and Capacitor take the same build. Give the phone apps
 * their own entry page so they parse the complete stylesheet just once.
 */
function nativeStylesheetSplit(): Plugin {
  return {
    name: "operalibre-native-stylesheet",
    apply: "build",
    // After Vite's own CSS plugin has emitted the stylesheets.
    enforce: "post",
    generateBundle(_options, bundle) {
      // The page's own entry script; index.html is its facade.
      const entry = Object.values(bundle).find((output) =>
        output.type === "chunk" && output.isEntry && output.facadeModuleId?.endsWith("/index.html"));
      const css = entry?.type === "chunk" ? [...(entry.viteMetadata?.importedCss ?? [])] : [];
      const asset = css.length === 1 ? bundle[css[0]] : undefined;
      if (!asset || asset.type !== "asset") {
        this.error(`Expected the entry script to import exactly one stylesheet, found ${css.length}.`);
      }
      const complete = typeof asset.source === "string" ? asset.source : new TextDecoder().decode(asset.source);
      const nativeCss = `assets/${NATIVE_STYLESHEET_FILE}`;
      this.emitFile({ type: "asset", fileName: nativeCss, source: complete });
      asset.source = trimmedStylesheet(complete);
      const page = bundle["index.html"];
      if (page?.type !== "asset" || typeof page.source !== "string" || !page.source.includes(asset.fileName)) {
        this.error("The built page must link the entry stylesheet.");
      }
      this.emitFile({ type: "asset", fileName: "native.html", source: page.source.replace(asset.fileName, nativeCss) });
    }
  };
}

const PRECOMPRESSED_FILE = /\.(js|mjs|css|html|svg|json|webmanifest)$/i;
// Below this, the compressed copy saves less than its own headers cost.
const PRECOMPRESS_MIN_BYTES = 1024;

/**
 * Writes Brotli (quality 11) and gzip siblings for every compressible file
 * under `directory`, so the server can send them without compressing on each
 * request. A sibling is written only when it is smaller than the original.
 * Returns the number of files compressed.
 */
export async function precompressDirectory(directory: string): Promise<number> {
  const brotli = promisify(brotliCompress);
  const gzipAsync = promisify(gzip);
  const files: string[] = [];
  const visit = async (folder: string) => {
    for (const entry of await readdir(folder, { withFileTypes: true })) {
      const file = path.join(folder, entry.name);
      if (entry.isDirectory()) {
        await visit(file);
      } else if (entry.isFile() && PRECOMPRESSED_FILE.test(entry.name)) {
        files.push(file);
      }
    }
  };
  await visit(directory);

  let nextIndex = 0;
  let compressed = 0;
  const concurrency = Math.max(1, Math.min(files.length, availableParallelism()));
  await Promise.all(Array.from({ length: concurrency }, async () => {
    while (nextIndex < files.length) {
      const file = files[nextIndex++];
      const source = await readFile(file);
      if (source.length < PRECOMPRESS_MIN_BYTES) continue;
      const [br, gz] = await Promise.all([
        brotli(source, { params: {
          [zlibConstants.BROTLI_PARAM_QUALITY]: zlibConstants.BROTLI_MAX_QUALITY,
          [zlibConstants.BROTLI_PARAM_SIZE_HINT]: source.length,
          [zlibConstants.BROTLI_PARAM_MODE]: zlibConstants.BROTLI_MODE_TEXT
        } }),
        gzipAsync(source, { level: zlibConstants.Z_BEST_COMPRESSION })
      ]);
      if (br.length < source.length) await writeFile(`${file}.br`, br);
      if (gz.length < source.length) await writeFile(`${file}.gz`, gz);
      compressed += 1;
    }
  }));
  return compressed;
}

/**
 * Precompression is opt-in: the phone apps are packaged from the same dist
 * folder (`cap sync`), and the siblings would only add weight to them. Set
 * OPERALIBRE_PRECOMPRESS=1 for a build the server will serve, or run
 * `npm run compress:dist` on a dist that has already been handed to the
 * phone apps. A packaged native or desktop build never compresses.
 */
function precompress(enabled: boolean): Plugin[] {
  if (!enabled) return [];
  let outDir = "";
  return [{
    name: "operalibre-precompress",
    apply: "build",
    configResolved(config) {
      outDir = path.resolve(config.root, config.build.outDir);
    },
    async closeBundle() {
      await precompressDirectory(outDir);
    }
  }];
}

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
      nativeStylesheetSplit(),
      ...precompress(process.env.OPERALIBRE_PRECOMPRESS === "1" && process.env.OPERALIBRE_PACKAGED_BUILD !== "1"),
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
    build: {
      rolldownOptions: {
        output: {
          // React changes far less often than the app. In a chunk of its own
          // it keeps its name across frontend updates, so a returning browser
          // downloads only the app code that changed.
          codeSplitting: {
            groups: [
              { name: "react", test: /[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/ },
              // Keep the API and its shared dependencies in one startup request.
              { name: "api", test: /[\\/]src[\\/]api\.ts$/ }
            ]
          }
        }
      }
    },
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
