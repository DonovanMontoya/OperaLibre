"""libro_phone.py JAVA-TEST.apk BLOOD-TEST.apk PORT   Libro.fm on the device against a stand-in: the account today's app sealed, a new one, a book from asking to unpacking."""
import sys, os, io, zipfile, random, hashlib, threading; sys.path.insert(0, os.path.dirname(__file__)); from phone import *; from certs import *; import ssl
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
count = 0; asked = []; mp3 = random.Random(4).randbytes(900_000); PORT = int(sys.argv[3]); O = 'https://10.0.2.2:%d' % PORT
def z(files): b = io.BytesIO(); a = zipfile.ZipFile(b, 'w', zipfile.ZIP_DEFLATED); [a.writestr(n, d) for n, d in files]; a.close(); return b.getvalue()
parts = {'/p0.zip': z([('Buch/01 Öl.mp3', mp3), ('cover.jpg', b'j')]), '/p1.zip': z([('Buch/02.mp3', mp3[::-1])])}
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do(self):
        n = int(self.headers.get('Content-Length') or 0); body = self.rfile.read(n); asked.append((self.command, self.path, self.headers.get('Authorization'), body, ' and '.join(self.headers.get_all('User-Agent')))); path = self.path.split('?')[0]; code = 200
        if path in parts: out = parts[path]
        elif path == '/oauth/token': j = json.loads(body); code = 200 if j['password'] == 'pässwörd' else 401; out = json.dumps({'access_token': 'TOKEN-' + j['username']}).encode()
        elif 'packaged_m4b' in path: code = 404; out = b'{}'
        elif 'download-manifest' in path: out = json.dumps({'parts': [{'url': O + '/p0.zip?sig=SIGNED'}, {'url': O + '/p1.zip?sig=SIGNED'}]}).encode()
        elif 'page=7' in self.path: code = 302; out = b''
        else: out = json.dumps({'page': 1, 'total_pages': 1, 'audiobooks': []}).encode()
        self.send_response(code); self.send_header('Content-Length', str(len(out))); code == 302 and self.send_header('Location', O + '/stolen'); self.end_headers(); self.wfile.write(out)
    do_GET = do_POST = do
s = ThreadingHTTPServer(('127.0.0.1', PORT), H); s.daemon_threads = True; ca('root'); leaf('l', 'root', 'IP:10.0.2.2'); c = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain(d + '/l.pem', d + '/l.key'); s.socket = c.wrap_socket(s.socket, server_side=True, do_handshake_on_connect=False); threading.Thread(target=s.serve_forever, daemon=True).start()
def ok(c, what, *more):
    global count
    if not c: print('FAILED', what, *more); raise SystemExit(1)
    count += 1; print('ok', what)
adb('logcat', '-c'); adb('uninstall', APP, check=False); install(sys.argv[1]); start(); time.sleep(5); p = Page(40); L = lambda **k: p.plugin('LibroDevice', 'request', **k); ok(L(action='test-save') == {}, "today's app seals an account"); before = L(action='status'); ok(before == {'connected': True, 'accounts': [{'email': 'Old@Example.com', 'nickname': 'Alt 📚'}], 'email': 'Old@Example.com'}, 'and reads it', before)
install(sys.argv[2]); start(); time.sleep(3); p = Page(40); p.plugin('Filesystem', 'writeFile', path='test-root.pem', directory='DATA', data=base64.b64encode(open(d + '/root.pem', 'rb').read()).decode()); r = L(action='status'); ok(r == before, 'the Blood app opens it after the update', r); ok(L(action='page', page=1).get('total_pages') == 1 and asked[-1][2] == 'Bearer old-token' and asked[-1][4] == 'okhttp/5.3.2', 'and uses its token', asked[-1:])
ok('authorize' in L(action='connect', email='new@example.com', password='wrong')['error']['message'], 'wrong password'); ok(L(action='connect', email=' new@example.com ', password='pässwörd') == {'connected': True, 'email': 'new@example.com'}, 'a second account'); ok('TOKEN' not in inside('cat no_backup/libro-connection') and 'example' not in inside('cat no_backup/libro-connection'), 'sealed on disk')
ok(L(action='page', page=1)['error']['message'] == 'Choose a Libro.fm account.', 'which one'); ok(L(action='rename', email='NEW@example.com', nickname='  Zwei  ') == {}, 'nickname'); inside('kill -9 ' + pid()); time.sleep(1); start(); p = Page(40); ok([a['nickname'] for a in L(action='status')['accounts']] == ['Alt 📚', 'Zwei'], 'kept over a kill')
n = len(asked); ok('HTTP 302' in L(action='page', page=7, email='new@example.com')['error']['message'] and len(asked) == n + 1, 'a redirect is not followed'); ok('Invalid' in L(action='m4b', isbn='../x', email='new@example.com')['error']['message'], 'isbn'); ok(L(action='m4b', isbn='9781234567890', email='new@example.com') == {'unavailable': True}, 'no m4b'); man = L(action='manifest', isbn='9781234567890', email='new@example.com')
f = 'libro-12345678-1234-1234-1234-123456789abc'; R = '/data/user/0/%s/files/offline-media/%s/' % (APP, f); ok(p.plugin('BackgroundDownloads', 'enqueueBook', jobId=f, title='Libro', serverOrigin='https://libro.fm', provider='libro', files=[{'url': x['url'], 'path': 'file://%spart-%03d.zip' % (R, i), 'label': 'x', 'required': True} for i, x in enumerate(man['parts'])]) is None, 'queued'); end = time.time() + 30
while time.time() < end and p.plugin('BackgroundDownloads', 'getStatus', jobId=f).get('state') != 'completed': time.sleep(.5)
e = L(action='extract', folder=f); ok([x['name'] for x in e.get('files', [])] == ['01 Öl.mp3', '02.mp3'], 'unpacked', e); ok(all(a[2] is None for a in asked if a[1].startswith('/p')), 'the token does not go to the storage')
to = p.plugin('Filesystem', 'getUri', path='device-library/x.mp3', directory='DATA')['uri']; p.plugin('Filesystem', 'mkdir', path='device-library', directory='DATA'); ok(p.plugin('FilePicker', 'copyFile', **{'from': e['files'][0]['path'], 'to': to, 'overwrite': True}) is None and hashlib.sha256(mp3).hexdigest() in inside('sha256sum files/device-library/x.mp3'), 'copied into the library')
ok(L(action='disconnect', email='old@example.com') == {} and len(L(action='status')['accounts']) == 1, 'one gone'); ok(L(action='disconnect') == {} and L(action='status')['connected'] is False and 'libro-connection' not in inside('ls no_backup'), 'all gone'); t = adb('logcat', '-d'); ok('TOKEN-' not in t and 'old-token' not in t and 'SIGNED' not in t, 'nothing in the system log'); print('%d checks passed' % count)
