import { cp, mkdir, readdir, readFile, rm, stat, writeFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = fileURLToPath(new URL('../', import.meta.url));
const publicDir = path.join(root, 'public');
const distDir = path.join(root, 'dist');
for (const file of ['index.html', 'demo.html', 'app.js', 'styles.css', 'assets/icon.png', 'product-demo/index.html', 'product-demo/demo-bootstrap.js', 'media-credits.html', 'product-demo/demo/alice/alice-demo.mp3', 'product-demo/demo/alice/alice.epub', 'product-demo/demo/alice/alice.sync.json']) {
  if (!(await stat(path.join(publicDir, file))).isFile()) throw new Error(`Missing build input: ${file}`);
}
await rm(distDir, { recursive: true, force: true });
await mkdir(distDir);
await cp(publicDir, distDir, { recursive: true });
// Give shared assets new URLs when their contents change, even with cached CSS.
for (const asset of ['styles.css', 'app.js']) {
  const content = await readFile(path.join(distDir, asset));
  const hash = createHash('sha256').update(content).digest('hex').slice(0, 12);
  const extension = path.extname(asset);
  const versioned = `${path.basename(asset, extension)}.${hash}${extension}`;
  await writeFile(path.join(distDir, versioned), content);
  for (const file of await readdir(distDir)) {
    if (!file.endsWith('.html')) continue;
    const htmlPath = path.join(distDir, file);
    const html = await readFile(htmlPath, 'utf8');
    await writeFile(htmlPath, html.replaceAll(`"/${asset}"`, `"/${versioned}"`));
  }
}
console.log('Built static site in dist/');
