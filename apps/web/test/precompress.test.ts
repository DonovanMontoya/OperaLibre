import assert from "node:assert/strict";
import { mkdtemp, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { brotliDecompressSync, gunzipSync } from "node:zlib";
import { precompressDirectory } from "../vite.config.ts";

test("text assets get Brotli and gzip siblings that decode to the original", async (t) => {
  const dist = await mkdtemp(join(tmpdir(), "operalibre-precompress-"));
  t.after(() => rm(dist, { recursive: true, force: true }));
  await mkdir(join(dist, "assets"));
  const script = "export const shelf = 'books';\n".repeat(200);
  await writeFile(join(dist, "assets", "index-abc.js"), script);
  await writeFile(join(dist, "index.html"), `<!doctype html>${"<div></div>".repeat(200)}`);
  await writeFile(join(dist, "manifest.webmanifest"), JSON.stringify({ name: "OperaLibre", icons: Array(60).fill({ src: "icon.png" }) }));
  await writeFile(join(dist, "VERSION.txt"), "1.0.0\n".repeat(400));
  await writeFile(join(dist, "assets", "cover.png"), Buffer.alloc(4096, 1));
  await writeFile(join(dist, "assets", "tiny.css"), ".a{color:red}");

  assert.equal(await precompressDirectory(dist), 3);
  const assets = (await readdir(join(dist, "assets"))).sort();
  assert.deepEqual(assets, ["cover.png", "index-abc.js", "index-abc.js.br", "index-abc.js.gz", "tiny.css"]);
  assert.equal(brotliDecompressSync(await readFile(join(dist, "assets", "index-abc.js.br"))).toString(), script);
  assert.equal(gunzipSync(await readFile(join(dist, "assets", "index-abc.js.gz"))).toString(), script);
  const root = await readdir(dist);
  assert.ok(root.includes("index.html.br") && root.includes("manifest.webmanifest.gz"));
  assert.ok(!root.some((name) => name.startsWith("VERSION.txt.")), "only the listed text types");
});
