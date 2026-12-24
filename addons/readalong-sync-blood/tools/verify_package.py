#!/usr/bin/env python3
"""verify_package.py ARCHIVE.zip KIND SERVER [KEEP]   a server installs the package from a made-up release.

KIND is rust or blood. SERVER is a copy that takes its release server and keys from OPERALIBRE_TEST_UPDATES and
OPERALIBRE_TEST_UPDATE_KEYS (see verify_updates.py). KEEP is where the installed add-on is copied to, for verify_server.py."""
import base64, hashlib, http.client, http.server, json, os, pathlib, shutil, signal, socket, subprocess, sys, tempfile, threading, time, zipfile
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
archive, kind, server = pathlib.Path(sys.argv[1]).resolve(), sys.argv[2], pathlib.Path(sys.argv[3]).resolve(); keep = pathlib.Path(sys.argv[4]).resolve() if len(sys.argv) > 4 else None
work = pathlib.Path(tempfile.mkdtemp(prefix='opl-pack-')); good = bad = 0; PW = 'correct horse battery'
def check(what, ok, more=''):
    global good, bad; good += bool(ok); bad += not ok; print('ok  ' if ok else 'FAIL', what, '' if ok else str(more)[:1200], flush=True)
key = Ed25519PrivateKey.from_private_bytes(bytes([11]) * 32); raw = key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw); keyid = hashlib.sha256(raw).hexdigest()[:16]
inside = zipfile.ZipFile(archive); root = inside.namelist()[0].split('/')[0]; facts = json.loads(inside.read(f'{root}/ADDON.json'))
sha = hashlib.file_digest(open(archive, 'rb'), 'sha256').hexdigest(); offered = {'version': facts['version'], 'sha': sha}

class Page(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(s, *a): pass
    def do_GET(s):
        at = f'http://127.0.0.1:{s.server.server_address[1]}/'
        if s.path.endswith('addon.zip'):
            s.send_response(200); s.send_header('Content-Length', str(archive.stat().st_size)); s.end_headers()
            with open(archive, 'rb') as f: shutil.copyfileobj(f, s.wfile, 1 << 20)
            return
        text = json.dumps({'type': 'manifest', 'schema': 1, 'version': '1.0.0', 'published': '2026-12-01T00:00:00.000Z', 'releaseUrl': 'https://example.com/r', 'notes': '', 'packages': [{'component': 'readalong-sync', 'platform': 'linux-x64', 'version': offered['version'], 'url': f'{at}addon.zip', 'sha256': offered['sha'], 'size': archive.stat().st_size, 'format': 'zip', 'root': root, 'protocol': 1}]})
        found = 'latest/download/operalibre-manifest-v1.json' in s.path
        d = json.dumps({'payload': text, 'signatures': [{'keyid': keyid, 'sig': base64.b64encode(key.sign(b'operalibre-signed-v1\nmanifest\n' + text.encode())).decode()}]}).encode() if found else b''
        s.send_response(200 if found else 404); s.send_header('Content-Length', str(len(d))); s.end_headers(); s.wfile.write(d)
web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Page); threading.Thread(target=web.serve_forever, daemon=True).start()

app = work / 'app'; lib = work / 'library'; tools = work / 'bin'
for d in (app / 'web', lib, tools): d.mkdir(parents=True)
for n in ('ffmpeg', 'ffprobe', 'kill'): (tools / n).symlink_to(shutil.which(n))
exe = app / 'operalibre-server'; shutil.copy2(server, exe); (app / 'VERSION.txt').write_text('1.0.0\n'); (app / 'web/index.html').write_text('<title>web</title>'); (app / 'web/VERSION.txt').write_text('1.0.0\n')
with socket.socket() as k: k.bind(('127.0.0.1', 0)); port = k.getsockname()[1]
(app / 'server.config').write_text(f'port = {port}\nlibrary_root = {lib}\ndata_dir = {app}/data\nweb_dist_dir = {app}/web\nlibation_auto_refresh_hours = 0\nmin_download_free_gib = 0\n')
NOWHERE = {k: 'http://127.0.0.1:9' for k in ('HTTPS_PROXY', 'https_proxy', 'ALL_PROXY', 'all_proxy')} | {'NO_PROXY': '127.0.0.1,localhost', 'no_proxy': '127.0.0.1,localhost'}
log = open(work / 'log', 'w'); token = ''
p = subprocess.Popen([exe], cwd=app, env={'PATH': str(tools), 'HOME': str(work), 'OPERALIBRE_SERVER_CONFIG': str(app / 'server.config'), 'OPERALIBRE_NO_BROWSER': '1', 'OPERALIBRE_TEST_FAULTS': '1', 'OPERALIBRE_TEST_UPDATES': f'http://127.0.0.1:{web.server_address[1]}/', 'OPERALIBRE_TEST_UPDATE_KEYS': base64.b64encode(raw).decode(), 'OPERALIBRE_TEST_VERSION': '1.0.0', **NOWHERE}, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
def ask(m, path, b=None):
    c = http.client.HTTPConnection('127.0.0.1', port, timeout=90); c.request(m, path, None if b is None else json.dumps(b), {'Content-Type': 'application/json', **({'Authorization': f'Bearer {token}'} if token else {})}); x = c.getresponse(); d = x.read(); c.close()
    try: return x.status, json.loads(d)
    except ValueError: return x.status, d.decode('utf-8', 'replace')
D = '/api/experimental-features/readalong-sync'; at = app / 'addons/readalong-sync'
try:
    for _ in range(900):
        try:
            if ask('GET', '/api/health')[1].get('ready'): break
        except (OSError, AttributeError, http.client.HTTPException): pass
        time.sleep(.05)
    token = ask('POST', '/api/auth/setup', {'username': 'Ann', 'password': PW})[1]['token']
    r = ask('GET', f'{D}?refresh=true'); check('the server offers it', r[0] == 200 and r[1]['canInstall'] and r[1]['latestVersion'] == facts['version'] and r[1]['packageBytes'] == archive.stat().st_size, r)
    offered['sha'] = '0' * 64; ask('GET', f'{D}?refresh=true'); r = ask('POST', f'{D}/install'); check('with another hash in the release it is refused', r[0] == 400 and not at.exists(), r)
    offered['sha'] = sha; ask('GET', f'{D}?refresh=true'); t = time.time(); r = ask('POST', f'{D}/install'); check(f'installed in {time.time() - t:.1f} s', r[0] == 200 and r[1]['installed'] and r[1]['installedVersion'] == facts['version'], r)
    names = {n[len(root) + 1:] for n in inside.namelist() if not n.endswith('/')}; there = {str(x.relative_to(at)) for x in at.rglob('*') if x.is_file()}; check(f'all {len(names)} files and no others', names == there, names ^ there)
    check('with the right bytes', all(hashlib.sha256(inside.read(f'{root}/{n}')).digest() == hashlib.sha256((at / n).read_bytes()).digest() for n in names)); check('its programs may run', all(os.access(at / facts[n], os.X_OK) for n in ('cli', 'ffmpeg')))
    r = ask('PUT', f'{D}/enabled', {'enabled': True}); s = ask('GET', '/api/alignment/status'); check('switched on and in use', r[0] == 200 and s[1] == {'enabled': True, 'cliPath': str(at / facts['cli'])}, (r, s)); r = ask('GET', f'{D}/gpu'); print('     the graphics card switch:', r[1])
    q = subprocess.run([at / facts['cli'], 'check'], env={'HOME': str(work), 'PATH': '/nonexistent'}, capture_output=True, text=True); check('it hears where it was installed', q.returncode == 0, q.stderr)
    if keep: shutil.copytree(at, keep)
    r = ask('DELETE', D); check('and it can be removed', r[0] == 200 and not at.exists(), r)
finally:
    p.send_signal(signal.SIGTERM); p.wait(30); web.shutdown()
    if bad: print((work / 'log').read_text()[-2500:]); print('kept:', work)
    else: shutil.rmtree(work)
print(f'{kind}: {good} ok, {bad} failed'); sys.exit(bad > 0)
