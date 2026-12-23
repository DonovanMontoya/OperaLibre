// Writes app/icons.blood: the shapes of the icons the web app uses, from lucide-react.
// Usage: node tools/icons.mjs WEB_SRC LUCIDE_REACT_FOLDER
import fs from "node:fs"; import path from "node:path"; import { pathToFileURL } from "node:url";
const [src, lucide] = process.argv.slice(2), names = new Set();
for (const f of fs.readdirSync(src, { recursive: true })) if (/\.tsx?$/.test(f)) for (const m of fs.readFileSync(path.join(src, f), "utf8").matchAll(/import (type )?\{([^}]*)\} from "lucide-react"/g)) if (!m[1]) for (const n of m[2].split(",")) { const x = n.trim().split(" as ")[0].trim(); if (x && !x.startsWith("type ")) names.add(x); }
globalThis.React ??= {};
const all = await import(pathToFileURL(path.join(lucide, "dist/esm/lucide-react.mjs")).href).catch(e => { console.error(e.message); process.exit(1); });
const React = (await import(pathToFileURL(path.join(lucide, "../react/index.js")).href)).default, { renderToStaticMarkup } = (await import(pathToFileURL(path.join(lucide, "../react-dom/server.js")).href)).default;
let out = `/// Icons from lucide (ISC licence, https://lucide.dev), written by tools/icons.mjs. Do not edit.\nnamespace app\n\n/// An icon's class names and what is in it.\nstruct Icon { class: str, inside: str }\n`;
for (const n of [...names].sort()) {
  if (!all[n]) { console.error("missing", n); continue; }
  const h = renderToStaticMarkup(React.createElement(all[n])), cls = /class="([^"]*)"/.exec(h)[1], inside = h.slice(h.indexOf(">") + 1, -6);
  const shapes = [...inside.matchAll(/<(\w+)((?: [\w-]+="[^"]*")*)><\/\1>/g)].map(m => [m[1], ...[...m[2].matchAll(/ ([\w-]+)="([^"]*)"/g)].map(a => a[1] + "=" + a[2])].join("|"));
  if (shapes.join("").length === 0) throw Error(n);
  out += `fn icon_${n.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase()}() -> Icon { Icon { class: ${JSON.stringify(cls)}, inside: ${JSON.stringify(shapes.join("~"))} } }\n`;
}
fs.writeFileSync(new URL("../app/icons.blood", import.meta.url), out); console.log(names.size, "icons");
