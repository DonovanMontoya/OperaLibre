// pack.mjs FOLDER: writes compressed copies beside the files of a web app, as apps/web/vite.config.ts does. Both servers send those to
// browsers that take them, and a program that has none as it is. build.sh calls it with OPERALIBRE_PRECOMPRESS=1, which is for a
// folder that a server will serve; the phone apps read their files from the phone.
import { constants as z, brotliCompressSync, gzipSync } from "node:zlib"; import fs from "node:fs"; import path from "node:path";
for (const e of fs.readdirSync(process.argv[2], { recursive: true, withFileTypes: true })) {
  const f = path.join(e.parentPath ?? e.path, e.name); if (!e.isFile() || !/\.(wasm|js|css|html|svg|json|webmanifest|glsl)$/.test(f)) continue;
  const b = fs.readFileSync(f); if (b.length < 1024) continue;
  const br = brotliCompressSync(b, { params: { [z.BROTLI_PARAM_QUALITY]: 11, [z.BROTLI_PARAM_SIZE_HINT]: b.length, [z.BROTLI_PARAM_LGWIN]: 24 } }), gz = gzipSync(b, { level: 9 });
  if (br.length < b.length) fs.writeFileSync(`${f}.br`, br); if (gz.length < b.length) fs.writeFileSync(`${f}.gz`, gz);
}
