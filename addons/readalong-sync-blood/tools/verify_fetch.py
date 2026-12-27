#!/usr/bin/env python3
"""verify_fetch.py RECOGNIZER MODELS_FOLDER [CASE...]   fetching models from a made-up github.com and huggingface.co.

MODELS_FOLDER holds real copies of parakeet-tdt-110m and parakeet-tdt-0.6b-v2; they are only read. The program is the one that
ships: it has no switch for tests. Instead this script gives itself a network and a view of the disk of its own, in which the
two names lead to this script and its authority is the only one the system trusts. Nothing can leave the machine from there.
Each CASE has its own folder and server, so several may run at once. The whisper case also runs with an empty MODELS_FOLDER.
Set ARCHIVE to the small model's real archive (.tar.bz2) to see it unpacked.
Set WHISPER to echogarden's packages folder to include successful transcription with a local tiny model."""
import atexit, datetime, hashlib, json, os, pathlib, shutil, signal, socket, ssl, subprocess, sys, tempfile, threading, time, wave
if os.environ.get('OPL_APART') != '1':
    os.environ['OPL_APART'] = '1'; os.execvp('unshare', ['unshare', '-Urnm', sys.executable, *map(str, sys.argv)])
rec, models, cases = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve(), sys.argv[3:]
T = pathlib.Path(tempfile.mkdtemp(prefix='opl-fetch-')); atexit.register(shutil.rmtree, T, True); good = bad = 0
def sh(*a): subprocess.run([str(x) for x in a], check=True, capture_output=True)
HOSTS = {'github.com': '9.9.0.1', 'huggingface.co': '9.9.0.2', 'cdn.example': '9.9.0.3'}
sh('ip', 'link', 'set', 'lo', 'up'); sh('ip', 'link', 'add', 'own0', 'type', 'dummy'); sh('ip', 'link', 'set', 'own0', 'up')
for a in HOSTS.values(): sh('ip', 'addr', 'add', f'{a}/32', 'dev', 'own0')
(T / 'hosts').write_text('127.0.0.1 localhost\n' + ''.join(f'{a} {n}\n' for n, a in HOSTS.items())); (T / 'nss').write_text('hosts: files\n')
sh('mount', '--bind', T / 'hosts', '/etc/hosts'); sh('mount', '--bind', T / 'nss', '/etc/nsswitch.conf')

from cryptography import x509; from cryptography.hazmat.primitives import hashes, serialization as pem; from cryptography.hazmat.primitives.asymmetric import ec; from cryptography.x509.oid import NameOID
now = datetime.datetime.now(datetime.timezone.utc); name = lambda n: x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, n)])
def cert(n, by=None, names=(), days=9):
    k = ec.generate_private_key(ec.SECP256R1()); b = x509.CertificateBuilder().subject_name(name(n)).issuer_name(name(by[0] if by else n)).public_key(k.public_key()).serial_number(x509.random_serial_number()).not_valid_before(now - datetime.timedelta(days=20)).not_valid_after(now + datetime.timedelta(days=days)).add_extension(x509.BasicConstraints(not by, None), True)
    if names: b = b.add_extension(x509.SubjectAlternativeName([x509.DNSName(q) for q in names]), False)
    c = b.sign(by[1] if by else k, hashes.SHA256()); f = T / f'{n}.pem'; f.write_bytes(c.public_bytes(pem.Encoding.PEM) + k.private_bytes(pem.Encoding.PEM, pem.PrivateFormat.PKCS8, pem.NoEncryption())); return n, k, f, c
trusted, stranger = cert('trusted'), cert('stranger'); (T / 'roots.pem').write_bytes(trusted[3].public_bytes(pem.Encoding.PEM))
sh('mount', '--bind', T / 'roots.pem', '/etc/ssl/certs/ca-certificates.crt')
CERTS = {'fine': cert('fine', trusted, HOSTS), 'unknown': cert('unknown', stranger, HOSTS), 'other': cert('other', trusted, ['other.example']), 'old': cert('old', trusted, HOSTS, days=-1)}

class Server:
    """Answers each request with what `act(request, connection)` does. Remembers the requests as they came."""
    def __init__(s, act, crt='fine', host='huggingface.co'):
        s.act, s.seen = act, []; s.k = socket.create_server((HOSTS[host], 443)); s.c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); s.c.load_cert_chain(CERTS[crt][2]); threading.Thread(target=s.run, daemon=True).start()
    def run(s):
        while True:
            try: k, _ = s.k.accept()
            except OSError: return
            threading.Thread(target=s.one, args=(k,), daemon=True).start()
    def one(s, k):
        try:
            with s.c.wrap_socket(k, server_side=True) as t:
                head = b''
                while b'\r\n\r\n' not in head:
                    d = t.recv(4096)
                    if not d: return
                    head += d
                s.seen.append(head.decode()); s.act(head.decode(), t)
        except (OSError, ssl.SSLError): pass
    def close(s): s.k.shutdown(socket.SHUT_RDWR); s.k.close()

def path_of(q): return q.split(' ')[1]
def start_of(q):
    for l in q.split('\r\n'):
        if l.lower().startswith('range: bytes='): return int(l[13:].rstrip('-'))
    return 0
def send(t, status, headers, data=b''): t.sendall((f'HTTP/1.1 {status}\r\n' + ''.join(f'{a}: {b}\r\n' for a, b in headers.items()) + '\r\n').encode() + data)
BIG = models / 'parakeet-tdt-0.6b-v2'
def give(q, t, stop=None, slow=0):
    """An honest answer from the real files. `stop` ends the connection after so many bytes."""
    f = BIG / path_of(q).split('/')[-1].split('?')[0]; size = f.stat().st_size; at = start_of(q)
    send(t, '206 Partial Content' if at else '200 OK', {'Content-Length': size - at, **({'Content-Range': f'bytes {at}-{size - 1}/{size}'} if at else {})})
    with open(f, 'rb') as d:
        d.seek(at); sent = 0
        while x := d.read(1 << 18):
            if stop is not None and sent + len(x) > stop: t.sendall(x[:stop - sent]); return
            t.sendall(x); sent += len(x); slow and time.sleep(slow)

def check(what, ok, more=''):
    global good, bad; good += bool(ok); bad += not ok; print('ok  ' if ok else 'FAIL', what, '' if ok else str(more)[:900], flush=True)
class Home:
    """A cache folder in which all of the larger model is there but `missing`."""
    def __init__(s, n, missing=('tokens.txt',), root=None):
        s.root = (root or T) / n; s.at = s.root / 'parakeet-tdt-0.6b-v2'; s.at.mkdir(parents=True); s.missing = missing
        for f in BIG.iterdir() if BIG.exists() else ():
            if f.name not in missing: (s.at / f.name).symlink_to(f)
        s.env = {'HOME': str(s.root), 'PATH': '/usr/bin', 'OPERALIBRE_READALONG_MODELS': str(s.root)}
    def start(s, id='parakeet-tdt-0.6b-v2'): return subprocess.Popen([rec, 'fetch', id, s.root], env=s.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    def fetch(s, limit=60, **k): p = s.start(**k); o, e = p.communicate(timeout=limit); p.said = e.strip(); return p
    def whole(s): return all((s.at / n).is_file() and hashlib.file_digest(open(s.at / n, 'rb'), 'sha256').digest() == hashlib.file_digest(open(BIG / n, 'rb'), 'sha256').digest() for n in s.missing)
    def left(s): return sorted(x.name for x in s.at.iterdir() if not x.is_symlink())
BASE = 'https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/84b478d541cdbf0c296a7ab5f1e20a6f8f998114/'

def honest():
    s = Server(give); h = Home('honest', ('tokens.txt', 'joiner.int8.onnx', 'decoder.int8.onnx')); p = h.fetch(); check('three files are fetched', p.returncode == 0 and h.whole(), p.said); check('nothing else is left', h.left() == sorted(h.missing), h.left())
    lines = [l for l in s.seen[0].split('\r\n') if l]; names = sorted(l.split(':')[0].lower() for l in lines[1:]); print('     the request:', lines)
    check('a request says nothing about this server', lines[0].startswith('GET /csukuangfj/') and set(names) <= {'host', 'user-agent', 'accept', 'accept-encoding', 'connection'} and 'User-Agent: blood' in lines, lines)
    n = len(s.seen); p = h.fetch(); check('what is there is not fetched again', p.returncode == 0 and len(s.seen) == n, s.seen[n:])
    p = h.fetch(id='nothing'); check('an unknown model is refused', p.returncode == 1 and p.said == 'Unknown speech model: nothing', p.said); s.close()
def moved():
    cdn = Server(give, host='cdn.example'); to = {'x': 'https://cdn.example/a/../b/tokens.txt?sig=a%2Fb&x=1'}
    s = Server(lambda q, t: send(t, '302 Found', {'Location': to['x'], 'Content-Length': 0})); h = Home('moved'); p = h.fetch(); check('it goes where it is sent', p.returncode == 0 and h.whole(), p.said); check('and says no more there', path_of(cdn.seen[0]) == '/b/tokens.txt?sig=a%2Fb&x=1' and 'eferer' not in cdn.seen[0], cdn.seen)
    for what, a in (('to plain HTTP', 'http://cdn.example/tokens.txt'), ('nowhere', ''), ('to a file here', 'file:///etc/passwd'), ('to this machine', 'https://127.0.0.1/tokens.txt'), ('round and round', BASE + 'tokens.txt')):
        to['x'] = a; h = Home(what.replace(' ', '-')); p = h.fetch(); check(f'sent {what}: refused', p.returncode == 1 and BASE in p.said and not h.whole() and 'cdn' not in p.said, p.said); print('     ', p.said.replace(BASE, '.../'))
    s.close(); cdn.close()
def safe():
    for c, what in (('unknown', 'a stranger signed'), ('other', 'for another site'), ('old', 'expired')):
        s = Server(give, c); h = Home(c); (h.at / 'tokens.txt.part').write_bytes((BIG / 'tokens.txt').read_bytes()[:500]); p = h.fetch(); check(f'a certificate {what} is refused', p.returncode == 1 and 'certificate' in p.said and not s.seen and not h.whole(), (p.said, s.seen)); check('and the part stays', (h.at / 'tokens.txt.part').stat().st_size == 500); s.close()
    print('     ', p.said.replace(BASE, '.../'))
def resumed():
    size = (BIG / 'decoder.int8.onnx').stat().st_size; n = [0]
    def act(q, t): n[0] += 1; give(q, t, stop=2_000_000 if n[0] < 4 else None)
    s = Server(act); h = Home('cut', ('decoder.int8.onnx',)); p = h.fetch(); at = [start_of(q) for q in s.seen]; check('a line that breaks three times is taken up again', p.returncode == 0 and h.whole() and len(at) == 4 and at == sorted(set(at)) and at[-1] > 5_000_000, (p.said, at)); s.close()
    s = Server(lambda q, t: give(q, t, stop=1000 if not start_of(q) else 0)); h = Home('dead', ('decoder.int8.onnx',)); t0 = time.time(); p = h.fetch(); check(f'one that stays broken ends after {time.time() - t0:.0f} s and keeps the part', p.returncode == 1 and 'cut off' in p.said and h.left() == ['decoder.int8.onnx.part'], (p.said, h.left())); s.close()
    s = Server(give); p = h.fetch(); check('the next call goes on from there', p.returncode == 0 and h.whole() and start_of(s.seen[0]) == 1000 and len(s.seen) == 1, (p.said, s.seen)); s.close()
def spoiled():
    f = (BIG / 'tokens.txt').read_bytes(); S = len(f)
    for what, part, act, asked in (
        ('a part with wrong bytes', b'x' * 4000, give, [4000, 0]), ('a part that is too long', f + b'x', give, [0]), ('a whole part', f, give, []), ('a whole wrong part', b'x' * S, give, [0]),
        ('a server that begins again', f[:4000], lambda q, t: send(t, '200 OK', {'Content-Length': S}, f), [4000]),
        ('a server that knows no such place', f[:4000], lambda q, t: send(t, '416 Range Not Satisfiable', {'Content-Length': 0}) if start_of(q) else give(q, t), [4000, 0]),
        ('a server that goes on elsewhere', f[:4000], lambda q, t: send(t, '206 Partial Content', {'Content-Range': f'bytes 10-{S - 1}/{S}', 'Content-Length': S - 10}, f[10:]) if start_of(q) else give(q, t), [4000, 0])):
        s = Server(act); h = Home(what.replace(' ', '-')); (h.at / 'tokens.txt.part').write_bytes(part); p = h.fetch(); check(f'{what}: right in the end', p.returncode == 0 and h.whole() and [start_of(q) for q in s.seen] == asked and h.left() == ['tokens.txt'], (p.said, [start_of(q) for q in s.seen], h.left())); s.close()
    h = Home('link'); (T / 'precious').write_text('mine'); (h.at / 'tokens.txt.part').symlink_to(T / 'precious'); s = Server(give); p = h.fetch(); check('a link in the place of the part is not followed', p.returncode == 1 and (T / 'precious').read_text() == 'mine', p.said); s.close()
def lies():
    f = (BIG / 'tokens.txt').read_bytes(); S = len(f)
    for what, act, say in (
        ('the right size, wrong bytes', lambda q, t: send(t, '200 OK', {'Content-Length': S}, b'y' * S), 'SHA-256'), ('too long by its own word', lambda q, t: send(t, '200 OK', {'Content-Length': S + 1}, f + b'x'), 'pinned'),
        ('too long without saying so', lambda q, t: send(t, '200 OK', {}, f + b'x' * 100000), 'larger'), ('too short', lambda q, t: send(t, '200 OK', {}, f[:-1]), ''), ('nothing', lambda q, t: send(t, '200 OK', {'Content-Length': 0}), 'pinned'),
        ('a page to sign in', lambda q, t: send(t, '200 OK', {'Content-Type': 'text/html'}, b'<html>EVIL</html>'), ''), ('a part nobody asked for', lambda q, t: send(t, '206 Partial Content', {'Content-Range': f'bytes 5-{S - 1}/{S}', 'Content-Length': S - 5}, f[5:]), ''),
        ('no answer at all', lambda q, t: None, ''), ('noise', lambda q, t: t.sendall(os.urandom(5000)), ''), ('404', lambda q, t: send(t, '404 EVIL', {'Content-Length': 4}, b'EVIL'), 'was not found.'), ('403', lambda q, t: send(t, '403 EVIL', {'Content-Length': 0}), 'was refused.'), ('429', lambda q, t: send(t, '429 EVIL', {'Content-Length': 0}), 'too often'), ('503', lambda q, t: send(t, '503 EVIL', {'Content-Length': 0}), 'failed on its server')):
        s = Server(act); h = Home(what.replace(' ', '-').replace(',', '')); p = h.fetch(); check(f'a server that sends {what}: refused', p.returncode == 1 and p.said.startswith(BASE + 'tokens.txt ') and say in p.said and 'EVIL' not in p.said and '\n' not in p.said and 'tokens.txt' not in h.left(), (p.returncode, p.said, h.left())); s.close()
def together():
    s = Server(lambda q, t: give(q, t, slow=.03)); h = Home('together', ('decoder.int8.onnx',)); a = [h.start() for _ in range(4)]; r = [p.wait(60) for p in a]; check('four at once: one fetches, all end well', r == [0] * 4 and h.whole() and len(s.seen) == 1, (r, len(s.seen), [p.stderr.read() for p in a])); s.close()
def stopped():
    s = Server(lambda q, t: give(q, t, slow=.05)); size = (BIG / 'decoder.int8.onnx').stat().st_size
    for how in (signal.SIGTERM, signal.SIGKILL):
        h = Home(how.name, ('decoder.int8.onnx',)); p = h.start(); other = h.start(); time.sleep(.6); part = h.at / 'decoder.int8.onnx.part'; first = p if start_of(s.seen[-1]) == 0 else other; p.send_signal(how); p.wait(9); other.wait(60)
        check(f'{how.name} in the middle: the one waiting ends it', other.returncode == 0 and h.whole() and h.left() == ['decoder.int8.onnx'], (other.stderr.read(), h.left()))
    h = Home('left', ('decoder.int8.onnx',)); p = h.start(); time.sleep(.6); p.kill(); p.wait(); n = (h.at / 'decoder.int8.onnx.part').stat().st_size; p = h.fetch(); check('killed, and called again: it goes on', 0 < n < size and p.returncode == 0 and h.whole() and start_of(s.seen[-1]) == n, (n, p.said, s.seen[-1])); s.close()
def full():
    s = Server(give); d = T / 'small'; d.mkdir(); sh('mount', '-t', 'tmpfs', '-o', 'size=80m', 'tmpfs', d); h = Home('full', ('encoder.int8.onnx',), d); p = h.fetch(); check('no room: said before anything is fetched', p.returncode == 1 and 'not enough free space' in p.said and not s.seen and not h.left(), (p.said, h.left(), len(s.seen))); print('     ', p.said); s.close()
    # The room goes away while it is fetched.
    d2 = T / 'filling'; d2.mkdir(); sh('mount', '-t', 'tmpfs', '-o', 'size=80m', 'tmpfs', d2); h = Home('full', ('decoder.int8.onnx',), d2)
    def act(q, t):
        with open(d2 / 'fat', 'wb') as x:
            try:
                while True: x.write(b'0' * 65536); x.flush()
            except OSError: pass
        give(q, t)
    s = Server(act); p = h.fetch(); check('a disk that fills up: refused, and the part is gone', p.returncode == 1 and 'No space left' in p.said and not h.left(), (p.said, h.left())); s.close()
    h = Home('locked'); h.at.chmod(0o555); s = Server(give); p = h.fetch(); h.at.chmod(0o755); check('a folder it may not write to', os.getuid() == 0 or p.returncode == 1, p.said); s.close()
def alone():
    h = Home('alone'); t0 = time.time(); p = h.fetch(); check(f'nobody answers: a clear end after {time.time() - t0:.0f} s', p.returncode == 1 and 'could not be reached. Check this server' in p.said, p.said); print('     ', p.said.replace(BASE, '.../'))
    (T / 'hosts2').write_text('127.0.0.1 localhost\n'); sh('mount', '--bind', T / 'hosts2', '/etc/hosts'); h = Home('nameless'); p = h.fetch(); sh('umount', '/etc/hosts'); check('no names: the same', p.returncode == 1 and 'could not be reached. Check this server' in p.said, p.said)
def planned():
    """What `plan` and `serve` do when a model is missing, as the servers call them."""
    # A test may run under a limit that is too low for the larger model. The limit stays; only its description is out of sight.
    sh('mount', '-t', 'tmpfs', 'tmpfs', '/sys/fs/cgroup')
    s = Server(give); h = Home('planned'); (h.root / 'parakeet-tdt-110m').symlink_to(models / 'parakeet-tdt-110m'); o = h.root / 'o.json'
    plan = lambda: (subprocess.run([rec, 'x/recognizer', 'plan', o, '--language=en', '--overwrite'], env=h.env, capture_output=True, text=True, timeout=100), json.loads(o.read_text()))[1]
    x = plan(); check('a plan fetches the larger model', h.whole() and 'parakeet-tdt-0.6b-v2' in (x['model'], x['retryModel']) and x['note'] == f'Downloaded the larger English speech model to {h.at}.', x); x = plan(); check('and the next one says nothing of it', 'note' not in x and len(s.seen) == 1, x); s.close()
    (h.at / 'tokens.txt').unlink(); x = plan(); check('without a network the small model serves', x['model'] == 'parakeet-tdt-110m' and x['retryModel'] is None and x['note'].startswith('The larger speech model could not be downloaded: https://'), x); print('     ', x['note'].replace(BASE, '.../'))
    s = Server(give); p = subprocess.run([rec, 'x/recognizer', 'serve', '--model=parakeet-tdt-0.6b-v2'], env=h.env, input='', capture_output=True, text=True, timeout=100); check('serve fetches what it needs', p.returncode == 0 and h.whole(), p.stderr); s.close()
    (h.at / 'tokens.txt').unlink(); p = subprocess.run([rec, 'probe', 'parakeet-tdt-0.6b-v2', '--once'], env=h.env, capture_output=True, text=True, timeout=100); check('probe fetches nothing', p.returncode == 1 and 'is not installed' in p.stderr, p.stderr)
def archive():
    """The small model comes as an archive, pinned as a whole: only the right one is ever unpacked. ARCHIVE is a real copy of it."""
    real = os.environ.get('ARCHIVE', ''); size = 108035095; ident = 'parakeet-tdt-110m'
    def act(f, at_most=None):
        def a(q, t):
            n = f.stat().st_size; at = start_of(q); send(t, '206 Partial Content' if at else '200 OK', {'Content-Length': n - at, **({'Content-Range': f'bytes {at}-{n - 1}/{n}'} if at else {})})
            with open(f, 'rb') as x:
                x.seek(at); left = at_most if at_most and not at else n
                while left > 0 and (b := x.read(min(left, 1 << 18))): t.sendall(b); left -= len(b)
        return a
    h = Home('archive'); at = h.root / ident; names = lambda: sorted(x.name for x in at.iterdir())
    s = Server(lambda q, t: send(t, '200 OK', {'Content-Length': 9}, b'not a tar'), host='github.com'); p = h.fetch(id=ident); check('an archive of another size is refused unread', p.returncode == 1 and f'is not the pinned {size} bytes' in p.said and not (at / '.fetch').exists(), p.said); s.close()
    with open(T / 'other.bz2', 'wb') as f: f.truncate(size)
    s = Server(act(T / 'other.bz2'), host='github.com'); p = h.fetch(id=ident); check('one of the right size with other bytes is never unpacked, and goes', p.returncode == 1 and 'does not match its pinned SHA-256' in p.said and names() == [], (p.said, names())); s.close()
    if not real: print('     ARCHIVE is not set: the right archive was not tried'); return
    s = Server(act(pathlib.Path(real), 40_000_000), host='github.com'); p = h.fetch(id=ident); check('the small model comes out of its archive, also after a broken line', p.returncode == 0 and len(s.seen) == 2 and names() == ['decoder.int8.onnx', 'encoder.int8.onnx', 'joiner.int8.onnx', 'tokens.txt'] and hashlib.file_digest(open(at / 'encoder.int8.onnx', 'rb'), 'sha256').hexdigest().startswith('0f35509d'), (p.said, names()))
    (at / 'tokens.txt').unlink(); shutil.copyfile(real, at / 'model.tar.bz2'); p = h.fetch(id=ident); check('an archive that a stopped process left is used', p.returncode == 0 and len(s.seen) == 2 and len(names()) == 4, (p.said, names())); s.close()

def whisper():
    """Whisper fetches a missing model the first time a server requests it."""
    root = T / 'whisper'; root.mkdir()
    # Models beside the original executable would take precedence over our empty cache.
    program = shutil.copy2(rec, root / 'recognizer')
    env = {'HOME': str(root), 'PATH': '/usr/bin', 'OPERALIBRE_READALONG_MODELS': str(root)}
    o = root / 'o.json'; empty = root / 'empty.wav'
    with wave.open(str(empty), 'wb') as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(16000)
    def transcribe(wav, model='tiny'):
        return subprocess.run([program, 'transcribe', wav, o, '--engine=whisper', f'--whisper.model={model}',
                               '--language=en', '--overwrite'], env=env, capture_output=True, text=True, timeout=200)
    pinned = '/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/'
    s = Server(lambda q, t: send(t, '404 Not Found', {'Content-Length': 0}))
    try: p = transcribe(empty, 'base')
    finally: s.close()
    check('a missing base model is requested from its pinned address',
          [q.split(' ')[:2] for q in s.seen] == [['GET', pinned + 'ggml-base.bin']], s.seen)
    check('a failed base fetch leaves no model or transcript',
          p.returncode == 1 and 'ggml-base.bin was not found.' in p.stderr
          and not o.exists() and not (root / 'whisper.cpp-base/ggml-base.bin').exists(), p.stderr)
    p = transcribe(empty)
    check('without a network: a clear word and no file', p.returncode == 1 and 'could not be reached' in p.stderr and not o.exists(), p.stderr)
    p = subprocess.run([program, 'x/recognizer', 'serve', '--model=whisper.cpp-tiny'], env=env, input='', capture_output=True, text=True, timeout=60)
    check('it is no model for serve', p.returncode == 1 and 'does not recognize words by itself' in p.stderr, p.stderr)
    p = transcribe(empty, '../../x')
    check('an unknown name is refused', p.returncode == 1 and 'Unknown Whisper model' in p.stderr, p.stderr)

    real = pathlib.Path(os.environ.get('WHISPER', os.path.expanduser('~/.local/share/echogarden/packages'))); f = real / 'whisper.cpp-tiny-20240405/ggml-tiny.bin'
    if not f.is_file(): print('SKIP Whisper tiny transcription: missing local fixture', f); return
    size = f.stat().st_size; wav = T / 's.wav'; sh('ffmpeg', '-nostdin', '-v', 'error', '-f', 'lavfi', '-i', 'flite=text=The harbour was quiet when she came down the steps:voice=slt', '-ac', '1', '-ar', '16000', '-c:a', 'pcm_s16le', wav)
    def act(q, t):
        at = start_of(q); d = f.read_bytes()[at:]; send(t, '206 Partial Content' if at else '200 OK', {'Content-Length': size - at, **({'Content-Range': f'bytes {at}-{size - 1}/{size}'} if at else {})}, d)
    s = Server(lambda q, t: send(t, '200 OK', {'Content-Length': size}, b'y' * size))
    try: p = transcribe(wav)
    finally: s.close()
    check('wrong bytes are refused', p.returncode == 1 and 'SHA-256' in p.stderr and not list(root.glob('whisper*/*.bin')), p.stderr)
    # A copy that was broken off, and a folder of that name, in places that are looked into first.
    (root / 'ggml-tiny.bin').write_bytes(f.read_bytes()[:size // 2]); (root / 'models/ggml-tiny.bin').mkdir(parents=True)
    s = Server(act)
    try:
        p = transcribe(wav)
        at = root / 'whisper.cpp-tiny/ggml-tiny.bin'
        check('fetched past what is no whole model, and used at once', p.returncode == 0 and at.stat().st_size == size and 'harbo' in o.read_text(), p.stderr)
        check('from the pinned address', [path_of(q) for q in s.seen] == [pinned + 'ggml-tiny.bin'], s.seen)
        p = transcribe(wav)
        check('and only once', p.returncode == 0 and len(s.seen) == 1)
    finally: s.close()

ALL = [honest, moved, safe, resumed, spoiled, lies, together, stopped, full, alone, planned, archive, whisper]
for c in ALL:
    if not cases or c.__name__ in cases:
        t0 = time.time(); print(f'== {c.__name__}', flush=True)
        try: c()
        except Exception as e: check(f'{c.__name__} runs to its end', False, repr(e))
        print(f'     {time.time() - t0:.1f} s')
print(f'{good} ok, {bad} failed'); sys.exit(bad > 0)
