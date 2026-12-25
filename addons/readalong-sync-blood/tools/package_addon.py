#!/usr/bin/env python3
"""Builds the add-on's package without Node: the program, its ffmpeg, the small speech model, notices and licences.

    package_addon.py --program RECOGNIZER --ffmpeg FOLDER --license LICENSE.md --version 2.0.0 --platform linux-x64 --output STAGING
                     [--quick RECOGNIZER] [--models FOLDER] [--archive FILE.zip]

--program is the build for any processor (`BLOOD_CPU=generic`). On Windows and Linux --quick is the usual one, which needs AVX2 or
ARM's dot product: the first starts it where it can. Every Mac has these. FOLDER of --ffmpeg holds `ffmpeg` with its `ffmpeg.LICENSE` and `ffmpeg.README`, as the npm package `ffmpeg-static` unpacks them.
--models takes the speech model from FOLDER/parakeet-tdt-110m; without it the program fetches it. Either way the program itself
checks every file's SHA-256. As script/package_sync_addon.mjs does for the add-on with Node, this fails when a packaged
program cannot start or cannot hear with the packaged model. The archive is the same, byte for byte, for the same files."""
import argparse, json, os, pathlib, platform, re, shutil, subprocess, sys, tempfile, zipfile
here = pathlib.Path(__file__).resolve().parent.parent
def stop(why): sys.exit(f'package_addon.py: {why}')

a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
for n in ('program', 'ffmpeg', 'license', 'version', 'platform', 'output'): a.add_argument(f'--{n}', required=True)
a.add_argument('--quick'); a.add_argument('--models'); a.add_argument('--archive'); o = a.parse_args(); out = pathlib.Path(o.output).resolve()
machine = f"{platform.system().lower().replace('darwin', 'macos')}-{ {'x86_64': 'x64', 'AMD64': 'x64', 'aarch64': 'arm64'}.get(platform.machine(), platform.machine()) }"; END = '.exe' if os.name == 'nt' else ''
if o.platform != machine: stop(f'Build {o.platform} on a machine of its own; this one is {machine}.')
if o.platform not in ('linux-x64', 'linux-arm64', 'macos-x64', 'macos-arm64', 'windows-x64'): stop(f'There is no add-on for {o.platform}.')
if o.platform.startswith('macos') == bool(o.quick): stop('--quick belongs to Linux and Windows, and not to Macs.')
if not re.fullmatch(r'(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?', o.version): stop(f'{o.version} is not a version.')
if out.exists(): stop(f'Output already exists: {out}. Choose a fresh staging directory.')
if o.archive and pathlib.Path(o.archive).exists(): stop(f'Archive already exists: {o.archive}.')

out.mkdir(parents=True)
try:
    def put(source, name, mode=0o644):
        source = pathlib.Path(source)
        if not source.is_file(): stop(f'{source} is missing.')
        shutil.copyfile(source, out / name); (out / name).chmod(mode)
    facts = json.loads((here / 'ADDON.json').read_text()); facts.update(version=o.version, platform=o.platform, **{k: facts[k] + END for k in ('cli', 'ffmpeg', 'recognizer')})
    if o.quick: put(o.quick, f'recognizer-quick{END}', 0o755)
    put(o.program, facts['cli'], 0o755); put(pathlib.Path(o.ffmpeg) / f'ffmpeg{END}', facts['ffmpeg'], 0o755)
    for n in ('ffmpeg.LICENSE', 'ffmpeg.README'): put(pathlib.Path(o.ffmpeg) / n, n)
    put(o.license, 'LICENSE.md'); put(here / 'notices/THIRD-PARTY.md', 'THIRD-PARTY.md')
    small = out / 'models/parakeet-tdt-110m'; small.mkdir(parents=True)
    if o.models:
        for n in ('encoder.int8.onnx', 'decoder.int8.onnx', 'joiner.int8.onnx', 'tokens.txt'): put(pathlib.Path(o.models) / 'parakeet-tdt-110m' / n, f'models/parakeet-tdt-110m/{n}')
    program = str(out / facts['cli'])
    # Nothing of this machine may help: an empty home, no other models, no other programs but `tar` for fetching.
    with tempfile.TemporaryDirectory(prefix='opl-package-') as home:
        env = {**{k: v for k, v in os.environ.items() if k.upper() in ('SYSTEMROOT', 'TEMP', 'TMP')}, 'HOME': home, 'USERPROFILE': home, 'LOCALAPPDATA': home, 'PATH': os.environ.get('PATH', '/usr/bin') if not o.models else '/nonexistent'}
        def run(what, *cmd):
            p = subprocess.run(cmd, env=env, capture_output=True, text=True)
            if p.returncode: stop(f'{what}: {(p.stderr or p.stdout).strip() or p.returncode}')
        if not o.models: run('The speech model could not be fetched', program, 'fetch', 'parakeet-tdt-110m', str(out / 'models'))
        run('The speech model is not the pinned one', program, 'verify', 'parakeet-tdt-110m', str(out / 'models'))
        run('The packaged ffmpeg does not start', str(out / facts['ffmpeg']), '-version')
        run('The packaged program does not hear', program, 'check')
    put(here / 'notices/MODELS.md', 'models/NOTICE.md')
    (out / 'ADDON.json').write_text(json.dumps(facts, indent=2) + '\n')
    for p in out.rglob('*'):
        if p.is_symlink() or not (p.is_file() or p.is_dir()): stop(f'{p} is neither a file nor a folder.')
except BaseException:
    shutil.rmtree(out, ignore_errors=True); raise

if o.archive:
    part = pathlib.Path(o.archive + '.part'); part.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(part, 'w', zipfile.ZIP_DEFLATED) as z:
        for p in sorted(q for q in out.rglob('*') if q.is_file()):
            i = zipfile.ZipInfo(f'{out.name}/{p.relative_to(out)}', (2026, 1, 1, 0, 0, 0)); i.compress_type = zipfile.ZIP_DEFLATED; i.create_system = 3; i.external_attr = (0o100000 | p.stat().st_mode & 0o777) << 16
            with p.open('rb') as f, z.open(i, 'w') as t: shutil.copyfileobj(f, t, 1 << 20)
    part.rename(o.archive); print(f'{o.archive}: {os.path.getsize(o.archive) / 1e6:.0f} MB, {sum(p.stat().st_size for p in out.rglob("*") if p.is_file()) / 1e6:.0f} MB unpacked')
