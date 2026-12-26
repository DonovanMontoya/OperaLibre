"""secure.py BLOOD-ROOT.apk   HTTPS and names from Android: a good certificate, and every kind of bad one. The build must trust files/test-root.pem."""
import sys, os, ssl, subprocess, tempfile, threading, hashlib, random; sys.path.insert(0, os.path.dirname(__file__)); from phone import *; from certs import *
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
BIG = random.Random(9).randbytes(5_000_000); hits = []; count = 0
class H(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def do_GET(self): hits.append(self.path); self.send_response(200); self.send_header('Content-Length', str(len(BIG))); self.end_headers(); self.wfile.write(BIG)
class S(ThreadingHTTPServer):
    daemon_threads = True
    def handle_error(self, *a): pass
def serve(n, most=None):
    s = S(('127.0.0.1', 0), H); c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(d + '/%s.pem' % n, d + '/%s.key' % n)
    if most: c.maximum_version = most
    s.socket = c.wrap_socket(s.socket, server_side=True, do_handshake_on_connect=False); threading.Thread(target=s.serve_forever, daemon=True).start(); return s.server_address[1]
def ok(c, what, *more):
    global count
    if not c: print('FAILED', what, *more); raise SystemExit(1)
    count += 1; print('ok', what)
ca('root'); ca('stranger'); good = 'IP:10.0.2.2,DNS:localhost'; leaf('ec', 'root', good); leaf('rsa', 'root', good, 'rsa'); leaf('unknown', 'stranger', good); leaf('wrong', 'root', 'DNS:elsewhere.example'); has_old = True
try: leaf('old', 'root', good, days='old')
except subprocess.CalledProcessError: has_old = False
adb('uninstall', APP, check=False); install(sys.argv[1]); start(); time.sleep(4); p = Page(40); p.plugin('Filesystem', 'writeFile', path='test-root.pem', directory='DATA', data=base64.b64encode(open(d + '/root.pem', 'rb').read()).decode())
def fetch(port, name='10.0.2.2', id='t'):
    o = 'https://%s:%d' % (name, port); hits.clear(); R = '/data/user/0/%s/files/offline-media/' % APP; r = p.plugin('Filesystem', 'mkdir', path='offline-media', directory='DATA'); t = time.time(); r = p.plugin('Filesystem', 'downloadFile', url=o + '/a?token=S', path='offline-media/' + id, directory='DATA'); return r, time.time() - t
a, t = fetch(serve('ec')); ok('path' in a and hashlib.sha256(BIG).hexdigest() in inside('sha256sum files/offline-media/t'), 'https, elliptic key, 5 MB in %.1f s' % t, a); a, t = fetch(serve('rsa')); ok('path' in a, 'https, RSA key, %.1f s' % t, a)
port = serve('ec'); adb('reverse', 'tcp:%d' % port, 'tcp:%d' % port); a, t = fetch(port, 'localhost'); ok('path' in a, 'by name, %.1f s' % t, a); a, t = fetch(serve('ec', ssl.TLSVersion.TLSv1_2)); print('TLS 1.2 only:', a)
for n in ('unknown', 'wrong') + (('old',) if has_old else ()): a, t = fetch(serve(n)); ok('error' in a and hits == [], 'refused before the token is sent: ' + n, a, hits)
a, t = fetch(port, 'no-such-name.invalid'); ok('error' in a, 'unknown name', a); ok('S' not in json.dumps(a).replace('Server', '').replace('OS', '') or 'token' not in json.dumps(a), 'message without address'); print('%d checks passed' % count)
