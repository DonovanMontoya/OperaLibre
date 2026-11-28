import { readFileSync } from "node:fs";

const IMPORT_RULE = /^\s*@import\s+["']([^"']+)["']\s*;\s*$/gm;

/** Reads a CSS entrypoint and expands relative `@import` partials in cascade order. */
export function readStylesheet(entry: URL): string {
  const css = readFileSync(entry, "utf8");
  return css.replace(IMPORT_RULE, (_match, target: string) => readStylesheet(new URL(target, entry)));
}
