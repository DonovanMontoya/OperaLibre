/** Lets node load the web app's own .ts modules as its tests do, and, with RECORD set, writes down what the tests pass to them. */
import { registerHooks } from "node:module";
import { existsSync, appendFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
const deps = process.env.DEPS ? pathToFileURL(process.env.DEPS).href : new URL("../web/package.json", import.meta.url).href;
const src = pathToFileURL(process.env.SRC + "/").href;
/** What the browser would answer; verify_rules.mjs sets these. */
globalThis.__serverUrl = "http://server.test";
const stubs = { "./api": "export const getServerUrl = () => globalThis.__serverUrl; export const getServerStorageKey = () => \"s\"; export const getServerType = () => \"operalibre\";",
  // fflate is not installed here, and nothing compared opens an archive.
  // The rule in this one stands beside a hook, and is asked without React.
  "shelfBooks:react": "export const useRef = current => ({ current });",
  "./epub/zip.ts": "export class EpubAssetLimitError extends Error {}", "./epub/archive.ts": "export class ZipEpubArchive {}",
};
// A normal web build already supplies the generated module. A separate
// checkout can provide the compiled reader instead.
if (process.env.CHAPTER_WASM) {
  stubs["./generated/chapterWasm.ts"] = `import { readFileSync } from "node:fs"; export default readFileSync(${JSON.stringify(process.env.CHAPTER_WASM)}).toString("base64");`;
}
const seen = new Set();
/** JSON, but NaN, the infinities, -0 and undefined keep their identity. Functions and such are refused. */
export function tag(v) {
  if (v === undefined) return { $: "undefined" };
  if (typeof v === "number" && (!Number.isFinite(v) || Object.is(v, -0))) return { $: Object.is(v, -0) ? "-0" : String(v) };
  if (typeof v === "function" || typeof v === "symbol" || typeof v === "bigint") throw new Error("not data");
  if (Array.isArray(v)) return v.map(tag);
  if (v && typeof v === "object") {
    if (v instanceof Map) return { $: "map", v: tag([...v]) };
    if (v instanceof Set) return { $: "set", v: tag([...v]) };
    if (ArrayBuffer.isView(v)) return { $: "bytes", v: [...new Uint8Array(v.buffer, v.byteOffset, v.byteLength)] };
    const p = Object.getPrototypeOf(v);
    if (p !== Object.prototype && p !== null) throw new Error("not data");
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, tag(x)]));
  }
  return v;
}
export function untag(v) {
  if (Array.isArray(v)) return v.map(untag);
  if (v && typeof v === "object") {
    if (typeof v.$ === "string") {
      if (v.$ === "undefined") return undefined;
      if (v.$ === "map") return new Map(untag(v.v));
      if (v.$ === "set") return new Set(untag(v.v));
      if (v.$ === "bytes") return new Uint8Array(v.v);
      return Number(v.$);
    }
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, untag(x)]));
  }
  return v;
}
globalThis.__record = (module, name, f) => typeof f !== "function" || /^class\s/.test(Function.prototype.toString.call(f)) ? f : new Proxy(f, {
  apply(target, self, args) {
    try {
      const line = JSON.stringify({ m: module, f: name, a: tag(args) });
      if (line.length < 200_000 && !seen.has(line) && seen.size < 40_000) { seen.add(line); appendFileSync(process.env.RECORD, line + "\n"); }
    } catch { /* takes a callback or a browser object */ }
    return Reflect.apply(target, self, args);
  }
});
registerHooks({
  resolve(specifier, context, next) {
    const from = context.parentURL ?? "";
    if (specifier === "react" && from.startsWith(`${src}shelfBooks.ts`)) return { url: "stub:shelfBooks:react", shortCircuit: true };
    if ((process.env.STUB_API || specifier.includes("generated")) && specifier in stubs && from.startsWith(src)) return { url: `stub:${specifier}`, shortCircuit: true };
    if (specifier.startsWith(".") && !/\.[a-z]+$/.test(specifier)) {
      const url = new URL(specifier + ".ts", from);
      if (existsSync(fileURLToPath(url))) return { url: url.href, shortCircuit: true };
      const tsx = new URL(specifier + ".tsx", from);
      if (existsSync(fileURLToPath(tsx))) return { url: tsx.href, shortCircuit: true };
    }
    let found;
    try { found = next(specifier, context); }
    catch (e) { if (specifier.startsWith(".")) throw e; found = next(specifier, { ...context, parentURL: deps }); }
    if (process.env.RECORD && found.url.startsWith(src) && /\/test\//.test(from) && /^[A-Za-z]+\.ts$/.test(found.url.slice(src.length)))
      return { ...found, url: found.url + "?recorded", format: "module", shortCircuit: true };
    return found;
  },
  load(url, context, next) {
    if (url.startsWith("stub:")) return { format: "module", source: stubs[url.slice(5)], shortCircuit: true };
    if (url.endsWith("?recorded")) {
      const real = url.slice(0, -9), name = real.slice(src.length, -3);
      return { format: "module", shortCircuit: true, source: `import * as m from ${JSON.stringify(real)};\n` + names(real).map((n) => `export const ${n} = __record(${JSON.stringify(name)}, ${JSON.stringify(n)}, m.${n});`).join("\n") };
    }
    return next(url, context);
  }
});
import { readFileSync } from "node:fs";
export function names(url) {
  const text = readFileSync(fileURLToPath(url), "utf8"), out = new Set();
  for (const m of text.matchAll(/^export (?:async )?(?:function\*?|const|let|class) ([A-Za-z0-9_$]+)/gm)) out.add(m[1]);
  for (const m of text.matchAll(/^export \{([^}]*)\}(?! from "[^"]*types)/gm)) for (const p of m[1].split(",")) { const n = p.trim().split(/ as /).pop().trim(); if (n && !p.includes("type ")) out.add(n); }
  return [...out];
}
