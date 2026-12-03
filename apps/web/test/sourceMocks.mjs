import { register } from "node:module";
import { extname } from "node:path";

const sourceRoot = new URL("../src/", import.meta.url).href;
let target;
let replacements;

export function mockSourceImports(file, mocks) {
  register(import.meta.url, { data: { target: new URL(file, sourceRoot).href, replacements: mocks } });
}

// Node runs these two hooks in the loader thread.
export function initialize(settings) {
  ({ target, replacements } = settings);
}

export function resolve(specifier, context, nextResolve) {
  const parent = context.parentURL?.split("?")[0];
  if (parent === target && Object.hasOwn(replacements, specifier)) {
    return { url: "data:text/javascript," + encodeURIComponent(replacements[specifier]), shortCircuit: true };
  }
  if (parent?.startsWith(sourceRoot) && specifier.startsWith("./") && !extname(specifier)) {
    return nextResolve(specifier + ".ts", context);
  }
  return nextResolve(specifier, context);
}
