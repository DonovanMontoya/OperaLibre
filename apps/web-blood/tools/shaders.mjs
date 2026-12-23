// Writes host/year.glsl: the shaders of the year in review, as apps/web has them. Usage: node tools/shaders.mjs WEB_SRC
import fs from "node:fs"; import path from "node:path";
const s = fs.readFileSync(path.join(process.argv[2], "wrappedGl.ts"), "utf8"), of = n => new RegExp(`const ${n} = \`([^\`]*)\``).exec(s)[1];
const slim = x => x.split("\n").map(l => l.replace(/\s*\/\/.*$/, "").trim()).filter(Boolean).join("\n");
fs.writeFileSync(new URL("../host/year.glsl", import.meta.url), ["VERTEX", "FRAGMENT", "PARTICLE_VERTEX", "PARTICLE_FRAGMENT"].map(of).map(slim).join("\n----\n"));
