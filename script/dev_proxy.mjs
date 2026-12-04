import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const repositoryRoot = fileURLToPath(new URL("../", import.meta.url));

const LOOPBACK_HOSTS = new Set(["localhost", "127.0.0.1", "::1", "[::1]", "0.0.0.0"]);

export function validateViteApiBase({ command, isPreview = false, env = process.env } = {}) {
  const configured = env.VITE_API_BASE?.trim();
  if (!configured) return;

  if (command === "serve" && !isPreview) {
    throw new Error(
      "VITE_API_BASE must stay unset in development; Vite proxies /api to the configured server."
    );
  }

  if (env.OPERALIBRE_PACKAGED_BUILD === "1") {
    throw new Error(
      "VITE_API_BASE must stay unset for packaged native and desktop builds; apps choose their server at runtime."
    );
  }

  let parsed;
  try {
    parsed = new URL(configured);
  } catch {
    throw new Error(`Invalid VITE_API_BASE "${configured}": expected a full http(s) origin.`);
  }

  const host = parsed.hostname.toLowerCase();
  if (LOOPBACK_HOSTS.has(host) || host.endsWith(".localhost")) {
    throw new Error(
      `VITE_API_BASE must not bake in a loopback address ("${configured}"); leave it unset instead.`
    );
  }
}

export function devServerEnvironment(env = process.env, cwd = process.cwd()) {
  return {
    ...env,
    ...(env.OPERALIBRE_SERVER_CONFIG !== undefined
      ? { OPERALIBRE_SERVER_CONFIG: path.resolve(cwd, env.OPERALIBRE_SERVER_CONFIG) }
      : {})
  };
}

export function devProxyTarget(env = process.env, cwd = repositoryRoot) {
  const explicit = env.OPERALIBRE_SERVER_CONFIG !== undefined;
  const configPath = path.resolve(cwd, env.OPERALIBRE_SERVER_CONFIG ?? "server.config");
  let contents;
  try {
    contents = readFileSync(configPath, "utf8");
  } catch (error) {
    if (error.code !== "ENOENT" || explicit) throw error;
    contents = "";
  }
  const values = new Map();
  for (const rawLine of contents.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const separator = line.indexOf("=");
    if (separator < 0) throw new Error("Invalid server.config: expected key = value");
    const key = line.slice(0, separator).trim().toLowerCase().replaceAll("-", "_");
    let value = line.slice(separator + 1).trim();
    if (value.length >= 2 && ((value.startsWith('"') && value.endsWith('"'))
      || (value.startsWith("'") && value.endsWith("'")))) {
      value = value.slice(1, -1);
    }
    values.set(key, value.trim());
  }
  const port = values.get("port") || env.PORT?.trim() || "4920";
  if (!/^\+?\d+$/.test(port) || Number(port) > 65535) {
    throw new Error("Invalid development server port: expected an unsigned 16-bit integer");
  }
  const host = values.get("host") || env.HOST?.trim() || "127.0.0.1";
  const targetHost = host === "0.0.0.0" ? "127.0.0.1" : host === "::" ? "::1" : host;
  return `http://${targetHost.includes(":") ? `[${targetHost}]` : targetHost}:${Number(port)}`;
}
