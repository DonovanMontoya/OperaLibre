import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cp, mkdtemp, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';

test('build references existing fingerprinted assets and changes URLs with content', async () => {
  const root = await mkdtemp(path.join(tmpdir(), 'website-build-'));
  try {
    await cp(new URL('../public', import.meta.url), path.join(root, 'public'), { recursive: true });
    await cp(new URL('../scripts', import.meta.url), path.join(root, 'scripts'), { recursive: true });
    const build = () => execFileSync(process.execPath, ['scripts/build.mjs'], { cwd: root });
    const verify = async () => {
      const urls = {};
      for (const asset of ['styles.css', 'app.js']) {
        const content = await readFile(path.join(root, 'public', asset));
        const hash = createHash('sha256').update(content).digest('hex').slice(0, 12);
        const ext = path.extname(asset);
        urls[asset] = `/${path.basename(asset, ext)}.${hash}${ext}`;
        assert.deepEqual(await readFile(path.join(root, 'dist', urls[asset])), content);
      }
      for (const file of await readdir(path.join(root, 'public'))) {
        if (!file.endsWith('.html')) continue;
        const source = await readFile(path.join(root, 'public', file), 'utf8');
        const output = await readFile(path.join(root, 'dist', file), 'utf8');
        for (const asset of Object.keys(urls)) {
          assert.ok(!output.includes(`"/${asset}"`), `${file}: unversioned ${asset}`);
          if (source.includes(`"/${asset}"`)) assert.ok(output.includes(`"${urls[asset]}"`), `${file}: missing ${asset}`);
        }
      }
      return urls;
    };
    build();
    const original = await verify();
    build();
    assert.deepEqual(await verify(), original, 'identical content keeps URLs stable');
    for (const asset of Object.keys(original)) {
      const file = path.join(root, 'public', asset);
      await writeFile(file, `${await readFile(file, 'utf8')}\n/* cache regression fixture */\n`);
      build();
      const changed = await verify();
      assert.notEqual(changed[asset], original[asset], `${asset}: content change must change URL`);
      const other = asset === 'app.js' ? 'styles.css' : 'app.js';
      assert.equal(changed[other], original[other], 'unchanged asset keeps URL');
      original[asset] = changed[asset];
    }
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
