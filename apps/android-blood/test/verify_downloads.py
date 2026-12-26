"""verify_downloads.py TRIAL [SEED]   the download queue against a server that lies, cuts off and redirects. Run it through offline.sh."""
import hashlib, json, os, random, shutil, signal, subprocess, sys, tempfile, threading, time, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
TRIAL = os.path.abspath(sys.argv[1]); SEED = int(sys.argv[2]) if len(sys.argv) > 2 else 1; rnd = random.Random(SEED)
BIG = rnd.randbytes(3_000_000); passed = 0
seen = []; elsewhere_seen = []; tricks = {}
def etag(b): return '"' + hashlib.md5(b).hexdigest()[:12] + '"'
class H(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def do_GET(self):
        u = urllib.parse.urlparse(self.path); name = u.path; log = elsewhere_seen if self.server.name == 'elsewhere' else seen
        log.append((name, u.query, self.headers.get('Range'), self.headers.get('If-Range'), self.headers.get('Accept-Encoding')))
        t = tricks.get(name.split('/')[-1], {}); body = t.get('body', BIG); tag = t.get('etag', etag(body)); start = 0; status = 200
        n = t['count'] = t.get('count', 0) + 1
        if 'blocked' in t:
            t['blocked'].set()
            if not t['release'].wait(20): return
        if 'to' in t:
            self.send_response(t.get('code', 302)); self.send_header('Location', t['to']); self.send_header('Content-Length', '0'); self.end_headers(); return
        if 'status' in t and n <= t.get('times', 99): self.send_response(t['status']); self.send_header('Content-Length', '0'); self.end_headers(); return
        rng = self.headers.get('Range')
        if rng and not t.get('ignore_range') and self.headers.get('If-Range') == tag: start = int(rng[6:-1]); status = 206
        if t.get('force206'): status = 206
        data = body[start:]; claimed = len(data) + t.get('lie', 0)
        self.send_response(status)
        if tag: self.send_header('ETag', tag)
        if status == 206: self.send_header('Content-Range', t.get('range', 'bytes %d-%d/%d' % (start, len(body) - 1, len(body))))
        mode = t.get('mode', 'length')
        if mode == 'length': self.send_header('Content-Length', str(claimed))
        elif mode == 'chunked': self.send_header('Transfer-Encoding', 'chunked')
        else: self.send_header('Connection', 'close')
        self.end_headers(); cut = t.get('cut'); sent = 0
        if cut is not None and n > t.get('times', 99): cut = None
        try:
            while sent < len(data) and (cut is None or sent < cut):
                piece = data[sent:sent + (65536 if cut is None else min(65536, cut - sent))]
                self.wfile.write(b'%x\r\n%s\r\n' % (len(piece), piece) if mode == 'chunked' else piece); sent += len(piece)
                if t.get('slow'): time.sleep(t['slow'])
            if mode == 'chunked' and cut is None: self.wfile.write(b'0\r\n\r\n')
            self.wfile.flush()
        except OSError: pass
        if cut is not None or t.get('lie') or mode == 'close': self.close_connection = True
def serve(name):
    s = ThreadingHTTPServer(('127.0.0.1', 0), H); s.daemon_threads = True; s.name = name; threading.Thread(target=s.serve_forever, daemon=True).start(); return s, 'http://127.0.0.1:%d' % s.server_address[1]
server, ORIGIN = serve('server'); other, OTHER = serve('elsewhere')
class Phone:
    def __init__(self):
        self.dir = tempfile.mkdtemp(prefix='opl-dl-'); [os.makedirs(self.dir + '/' + d) for d in ('files', 'cache', 'shared_prefs', 'no_backup')]
        self.env = {'PATH': '/nonexistent', 'HOME': self.dir, 'ROOM_FILE': self.dir + '/room', 'STOP_FILE': self.dir + '/stop'}
    def __enter__(self): return self
    def __exit__(self, *a): shutil.rmtree(self.dir)
    def run(self, *a, check=True):
        r = subprocess.run([TRIAL, self.dir, *a], env=self.env, capture_output=True, text=True, timeout=60)
        assert 'trap' not in r.stderr, r.stderr
        assert 'SECRET' not in r.stderr and ('SECRET' not in r.stdout or a[0] == 'status'), 'token shown'
        return r.stdout.strip()
    def start(self, *a): return subprocess.Popen([TRIAL, self.dir, *a], env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    def path(self, n): return '%s/files/offline-media/b/%s' % (self.dir, n)
    def item(self, n, required=True, url=None): return {'url': url if url is not None else '%s/listen/api/%s?token=SECRET' % (ORIGIN, urllib.parse.quote(n)), 'path': 'file://' + urllib.parse.quote(self.path(n)), 'label': n, 'required': required}
    def add(self, *items, id='book', **kw): return self.run('enqueue', json.dumps({'jobId': id, 'title': 'Buch 📚 & <mehr>', 'serverOrigin': ORIGIN + '/listen', 'files': list(items), **kw}))
    def job(self, id='book'): s = self.run('status', id); return json.loads(s) if s.startswith('{') else s
    def whole(self, n, body=BIG): return os.path.exists(self.path(n)) and open(self.path(n), 'rb').read() == body
    def litter(self): return [f for _, _, fs in os.walk(self.dir + '/files') for f in fs if '.part' in f]
def ok(c, what, *more):
    global passed
    if not c: raise SystemExit('FAILED: %s %s' % (what, more))
    passed += 1
def case(f):
    tricks.clear(); seen.clear(); elsewhere_seen.clear()
    with Phone() as p: f(p)
@case
def plain(p):
    ok(p.add(p.item('a b.m4b'), p.item('cover', False)) == 'ok', 'add'); ok(p.run('ids') == 'book', 'ids'); ok(p.run('drain') == 'finished', 'drain')
    j = p.job(); ok(j['state'] == 'completed' and j['fraction'] == 1 and 'files' not in j, 'completed'); ok(p.whole('a b.m4b') and p.whole('cover'), 'contents'); ok(p.litter() == [], 'no litter')
    ok(p.run('ids') == '', 'nothing waits'); ok(seen[0][4] == 'identity', 'identity')
@case
def cannot_replace(p):
    dest = p.path('a'); folder = os.path.dirname(dest); os.makedirs(folder)
    with open(dest, 'wb') as f: f.write(b'old')
    p.add(p.item('a'))
    os.chmod(folder, 0o555)
    try:
        # Root can still unlink the file. A directory forces a removal error there too.
        if os.access(folder, os.W_OK):
            os.mkdir(dest + '.dir'); os.rename(dest, dest + '.dir/old'); os.rename(dest + '.dir', dest)
        ok(p.run('drain') == 'again', 'cannot remove the earlier download')
        j = p.job()
        ok(j['state'] == 'queued' and 'preparedFileIndex' not in j and not seen, 'retry does not own the earlier copy')
    finally:
        os.chmod(folder, 0o755)
    if os.path.isdir(dest):
        os.rename(dest, dest + '.dir'); os.rename(dest + '.dir/old', dest); os.rmdir(dest + '.dir')
    ok(p.whole('a', b'old') and p.run('drain') == 'finished' and p.whole('a') and len(seen) == 1, 'retry replaces stale bytes')
@case
def prepared_before_restart(p):
    tricks['a'] = {'status': 503}; p.add(p.item('a'))
    ok(p.run('drain') == 'again' and p.job()['preparedFileIndex'] == 0, 'an absent destination is prepared')
    # Simulate a kill just after the worker renamed the complete file, before it saved the new count.
    with open(p.path('a'), 'wb') as f: f.write(BIG)
    ok(p.run('drain') == 'finished' and p.job()['state'] == 'completed' and p.whole('a') and len(seen) == 1, 'recover after rename without fetching again')
@case
def cut_and_resume(p):
    tricks['a'] = {'cut': 1_000_000, 'times': 1}; p.add(p.item('a')); ok(p.run('drain') == 'again', 'again'); j = p.job()
    ok(j['state'] == 'queued' and j['attempts'] == 1 and j['error'] == 'Waiting to retry the download.', 'waits'); ok(not os.path.exists(p.path('a')) and len(p.litter()) == 2, 'part kept, not whole')
    ok(p.run('drain') == 'finished' and p.whole('a'), 'whole after resume'); ok(seen[1][2] == 'bytes=1000000-' and seen[1][3] == etag(BIG), 'If-Range'); ok(p.litter() == [], 'clean')
@case
def changed_between(p):
    tricks['a'] = {'cut': 1_000_000, 'times': 1}; p.add(p.item('a')); p.run('drain'); new = rnd.randbytes(2_000_000); tricks['a'] = {'body': new}
    ok(p.run('drain') == 'finished' and p.whole('a', new), 'a changed file is never mixed')
@case
def no_mark(p):
    tricks['a'] = {'cut': 500_000, 'times': 1, 'etag': ''}; p.add(p.item('a')); p.run('drain'); p.run('drain'); ok(p.whole('a') and seen[1][2] is None, 'without a mark from the start')
@case
def weak_mark(p):
    tricks['a'] = {'cut': 500_000, 'times': 1, 'etag': 'W/"x"'}; p.add(p.item('a')); p.run('drain'); p.run('drain'); ok(p.whole('a') and seen[1][2] is None, 'a weak mark is not used')
for lie in (1, 5000, -1, -5000):
    @case
    def lying(p, lie=lie):
        tricks['a'] = {'lie': lie}; p.add(p.item('a'))
        for i in range(5): p.run('drain'); ok(lie < 0 or not os.path.exists(p.path('a')), 'lie %d never whole' % lie)
        j = p.job()
        # A server that claims fewer bytes than it has cannot be told from one that has fewer: nobody could notice.
        if lie < 0: ok(p.whole('a', BIG[:lie]), 'exactly what was claimed')
        if lie > 0: ok(j['state'] == 'failed' and j['error'] == 'The download was incomplete. Retry it.', 'lie %d fails: %s' % (lie, j)); ok(p.litter() == [], 'litter')
for rng, why in (('bytes 0-2999999/3000000', 'start'), ('bytes 1000000-2999999/4000000', 'total'), ('bytes 1000000-1999999/3000000', 'end'), ('bytes 1000000-99999999999999999999/3000000', 'huge'), ('garbage', 'garbage'), ('bytes 1000000-999999/3000000', 'backwards')):
    @case
    def bad_range(p, rng=rng, why=why):
        tricks['a'] = {'cut': 1_000_000, 'times': 1, 'range': rng}; p.add(p.item('a')); p.run('drain')
        ok(p.run('drain') == 'finished' and p.whole('a') and len(seen) == 3 and seen[2][2] is None, 'bad Content-Range asks for all again: ' + why)
@case
def unasked_part(p):
    tricks['a'] = {'force206': True, 'range': 'bytes 0-2999999/3000000'}; p.add(p.item('a')); p.run('drain'); ok(p.job()['attempts'] == 1 and not os.path.exists(p.path('a')), 'an unasked 206 is refused')
@case
def endless(p):
    tricks['a'] = {'mode': 'close', 'cut': 700_000}; p.add(p.item('a')); [p.run('drain') for _ in range(5)]; j = p.job(); ok(j['state'] == 'failed' and 'how long' in j['error'] and not os.path.exists(p.path('a')), 'no length, no trust')
@case
def chunked(p):
    tricks['a'] = {'mode': 'chunked'}; tricks['b'] = {'mode': 'chunked', 'cut': 400_000, 'times': 1}; p.add(p.item('a'), p.item('b')); ok(p.run('drain') == 'again' and p.whole('a') and not os.path.exists(p.path('b')), 'cut chunks'); ok(p.run('drain') == 'finished' and p.whole('b'), 'chunks')
@case
def empty(p):
    tricks['a'] = {'body': b''}; p.add(p.item('a')); p.run('drain'); ok(p.job()['attempts'] == 1 and not os.path.exists(p.path('a')), 'an empty file is not a book')
@case
def not_found(p):
    tricks['a'] = {'status': 404}; p.add(p.item('a')); [p.run('drain') for _ in range(5)]; ok(p.job()['error'] == 'The server returned HTTP 404.', '404'); ok(p.add(p.item('a')) == 'ok' and p.job()['state'] == 'queued', 'asked again')
@case
def optional_missing(p):
    tricks['cover'] = {'status': 404}; p.add(p.item('cover', False), p.item('a')); ok(p.run('drain') == 'finished' and p.job()['state'] == 'completed' and p.whole('a'), 'a missing cover stops nothing')
@case
def moved_within(p):
    for code in (301, 302, 303, 307, 308): tricks['m%d' % code] = {'to': '/listen/api/real?x=1', 'code': code}
    tricks['rel'] = {'to': '../api/./real'}
    p.add(*[p.item('m%d' % c) for c in (301, 302, 303, 307, 308)], p.item('rel')); ok(p.run('drain') == 'finished' and p.whole('m308') and p.whole('rel'), 'redirects within the server')
for i, to in enumerate(['{o}/listen/api/real', '//{h}/listen/api/real', '/other/api/real', '/listen/../other/real', '/listen/%2e%2e/real', '/listen/%2E./real', 'ftp://127.0.0.1/listen/real', 'http://x@{s}/listen/api/real', 'https://{s}/listen/api/real', 'file:///etc/passwd', 'javascript:1', '/listen/%zz', '/listening/real', '\\\\{h}\\listen', 'http://{s}@{h}/listen/api/real', '/listen/a%2f..%2f..%2fb', '']):
    @case
    def moved_away(p, to=to):
        to = to.format(o=OTHER, h=OTHER[7:], s=ORIGIN[7:]); tricks['a'] = {'to': to}; p.add(p.item('a')); p.run('drain')
        ok(elsewhere_seen == [] and len(seen) == 1 and p.job()['attempts'] == 1 and not os.path.exists(p.path('a')), 'redirect refused before it is asked: ' + to)
@case
def circles(p): tricks['a'] = {'to': '/listen/api/a'}; p.add(p.item('a')); p.run('drain'); ok(len(seen) == 6, 'too many redirects: %d' % len(seen))
@case
def refused_wishes(p):
    for url in (OTHER + '/listen/api/a', ORIGIN + '/api/a', ORIGIN + '/listen/../a', ORIGIN + '/listen/%2e%2e/a', ORIGIN.replace('http', 'ftp') + '/listen/a', 'nonsense', '', ORIGIN.replace('//', '//u@') + '/listen/a'): ok('not from the connected server' in p.add(p.item('a', url=url)), url)
    for path in ('/etc/passwd', 'file:///etc/x', p.dir + '/files/../shared_prefs/x', p.dir + '/files', p.dir + '/no_backup/x', 'relative', 'file:///%2e%2e/x', 'file://' + p.dir + '/files/%2e%2e/%2e%2e/x', p.dir + '/filesystem/x'):
        ok(p.add({'url': ORIGIN + '/listen/a', 'path': path, 'required': True}).startswith('refused'), path)
    os.symlink('/tmp', p.dir + '/files/out'); os.symlink(p.dir + '/nowhere', p.dir + '/files/dangling')
    for path in ('/files/out/x', '/files/dangling', '/files/dangling/x'): ok(p.add({'url': ORIGIN + '/listen/a', 'path': p.dir + path, 'required': True}).startswith('refused'), path)
    ok(p.add(id='x').startswith('refused'), 'no files'); ok(p.run('ids') == '' and seen == [], 'nothing was asked or kept')
@case
def full(p):
    open(p.dir + '/room', 'w').write(str(256 * 1024 * 1024 + 1000)); p.add(p.item('a')); [p.run('drain') for _ in range(5)]; j = p.job(); ok(j['state'] == 'failed' and 'free storage' in j['error'] and not os.path.exists(p.path('a')), 'full storage'); ok(p.litter() == [], 'no litter')
    os.remove(p.dir + '/room'); p.add(p.item('a')); ok(p.run('drain') == 'finished' and p.whole('a'), 'and again with room')
@case
def really_full(p):
    p.add(p.item('a')); r = subprocess.run(['/bin/sh', '-c', 'ulimit -f 2000; exec "$@"', 'sh', TRIAL, p.dir, 'drain'], env=p.env, capture_output=True, text=True); ok(not os.path.exists(p.path('a')), 'a write that fails: ' + r.stdout + r.stderr[:200]); ok(p.run('drain') == 'finished' and p.whole('a'), 'goes on after it')
@case
def offline(p):
    dead = 'http://127.0.0.1:9'; p.run('enqueue', json.dumps({'jobId': 'book', 'title': 't', 'serverOrigin': dead, 'files': [{'url': dead + '/a', 'path': p.path('a'), 'required': True}]})); ok(p.run('drain') == 'again' and p.job()['state'] == 'queued', 'no network'); [p.run('drain') for _ in range(4)]; ok(p.job()['error'] == 'The server could not be reached.', 'said plainly')
@case
def several(p):
    for i in range(4): p.add(p.item('t%d' % i), id='b%d' % i); time.sleep(.003)
    ok(p.run('ids') == 'b0 b1 b2 b3', 'order'); p.run('cancel', 'b1'); ok(p.run('drain') == 'finished' and [s[0][-2:] for s in seen] == ['t0', 't2', 't3'], 'one after the other'); ok(p.job('b1') == 'none', 'cancelled is gone')
@case
def cancel_midway(p):
    tricks['a'] = {'slow': .05}; p.add(p.item('a')); w = p.start('drain'); time.sleep(1.2); j = p.job(); ok(j['state'] == 'running' and 0 < j['fraction'] < 1, 'progress %s' % j['fraction']); p.run('cancel', 'book'); w.wait(20); ok(p.litter() == [] and not os.path.exists(p.path('a')) and p.job() == 'none', 'nothing left')
@case
def replaced_midway(p):
    tricks['a'] = {'slow': .05}; p.add(p.item('a')); w = p.start('drain'); time.sleep(1); p.run('cancel', 'book'); tricks['a'] = {}; p.add(p.item('a')); w.wait(20); ok(p.job()['state'] == 'completed' and p.whole('a') and p.litter() == [], 'the new attempt wins')
for stopped in (False, True):
    @case
    def second_worker(p, stopped=stopped):
        blocked = threading.Event(); release = threading.Event()
        tricks['a'] = {'blocked': blocked, 'release': release}
        if stopped: tricks['a'].update(status=503, times=1)
        p.add(p.item('a')); w = p.start('drain')
        try:
            ok(blocked.wait(10), 'first worker is waiting for headers')
            # Only the first process inherited this stop signal. Its replacement has its own lifetime.
            if stopped: open(p.env.pop('STOP_FILE'), 'w').close()
            ok(p.run('drain') == 'again', 'replacement retries after lock contention')
            p.add(p.item('b'), id='late')
        finally:
            release.set(); w.wait(20)
        if stopped:
            j = p.job()
            ok(j['state'] == 'queued' and j['attempts'] == 0, 'late network error belongs to the stopped worker')
            ok(p.run('drain') == 'finished', 'replacement retries after the lock is released')
        ok(p.whole('a') and p.whole('b') and p.run('ids') == '', 'both books are downloaded')
@case
def stop(p):
    tricks['a'] = {'slow': .05}; p.add(p.item('a')); w = p.start('drain'); time.sleep(1); open(p.dir + '/stop', 'w').close(); w.wait(20); j = p.job(); ok(j['state'] == 'queued' and j['attempts'] == 0 and len(p.litter()) == 2, 'stopped, not counted as a try'); os.remove(p.dir + '/stop'); tricks['a'] = {}; ok(p.run('drain') == 'finished' and p.whole('a') and seen[-1][2], 'goes on')
@case
def killed(p):
    tricks['a'] = {'slow': .004}; tricks['b'] = {'slow': .004}; p.add(p.item('a'), p.item('b')); tries = 0
    while p.run('ids'):
        w = p.start('drain'); time.sleep(rnd.uniform(.02, .5)); w.send_signal(signal.SIGKILL); w.wait(); tries += 1
        for n in 'ab': ok(not os.path.exists(p.path(n)) or p.whole(n), 'after kill %d no damaged file has the name of a whole one' % tries)
        if tries > 60: raise SystemExit('FAILED: killed 60 times')
    ok(p.job()['state'] == 'completed' and p.whole('a') and p.whole('b') and p.litter() == [], 'whole after %d kills' % tries); print('killed %d times' % tries)
@case
def shortened(p):
    tricks['b'] = {'status': 500, 'times': 1}; p.add(p.item('a'), p.item('b')); p.run('drain'); open(p.path('a'), 'wb').write(b'x' * 10); ok(p.run('drain') == 'finished' and p.whole('a') and p.whole('b'), 'a shortened file is fetched again')
@case
def libro(p):
    p.env['LIBRO'] = ORIGIN; items = [p.item('p1', url=ORIGIN + '/p1'), p.item('p2', url=ORIGIN + '/p2')]; ok(p.add(*items, provider='libro', serverOrigin='https://libro.fm') == 'ok', 'libro'); os.makedirs(os.path.dirname(p.path('p2')))
    with open(p.path('p2'), 'wb') as f: f.truncate(25 * 1024 ** 3 - 1000)
    p.run('drain'); j = p.job(); ok(j['state'] == 'failed' and '25 GiB' in j['error'], 'one limit for all parts'); ok(not os.path.exists(p.path('p1')) and p.litter() == [], 'cleared')
    del p.env['LIBRO']; ok('not from' in p.add(p.item('x', url='https://libro.fm.evil.test/a'), provider='libro'), 'evil host')
@case
def java_file(p):
    # As today's app leaves it: escaped slashes, whole numbers for fractions, another setting beside it, and a cut-short main file with its backup.
    part = p.path('a') + '.part.7e57'; os.makedirs(os.path.dirname(part)); open(part, 'wb').write(BIG[:1234567]); open(part + '.etag', 'w').write(etag(BIG)); open(p.path('0'), 'wb').write(b'done')
    job = {'attemptId': '7e57', 'provider': 'server', 'title': 'T\u00e4st \U0001F4DA "q" & <b>\n', 'serverOrigin': ORIGIN + '/listen', 'state': 'running', 'files': [dict(p.item('0'), downloadedBytes=4), p.item('a')], 'completedFiles': 1, 'completedRequired': 1, 'requiredTotal': 2, 'attempts': 0, 'queuedAt': 1766000000000, 'fraction': 0.6, 'preparedFileIndex': 1}
    text = json.dumps(job, ensure_ascii=False).replace('/', '\\/'); esc = text.replace('&', '&amp;').replace('<', '&lt;').replace('>', '&gt;').replace('"', '&quot;').replace('\n', '&#10;')
    x = p.dir + '/shared_prefs/operalibre-background-downloads.xml'; open(x, 'w').write('<?xml version=\'1.0\' enc'); open(x + '.bak', 'w').write("<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<map>\n    <string name=\"job.book\">%s</string>\n    <int name=\"n\" value=\"3\" />\n    <string name=\"job.broken\">{</string>\n    <string name=\"empty\"></string>\n</map>\n" % esc)
    ok(p.run('ids') == 'book', 'read'); ok(p.run('drain') == 'finished' and p.whole('a'), 'goes on'); ok(seen[0][2] == 'bytes=1234567-' and len(seen) == 1, 'from where it was'); ok(p.job()['title'] == job['title'], 'title'); t = open(x).read(); ok('<int name="n" value="3" />' in t and 'job.broken' in t and 'name="empty"' in t, 'others kept'); ok(open(p.path('0'), 'rb').read() == b'done', 'finished file kept')
@case
def damaged_list(p):
    x = p.dir + '/shared_prefs/operalibre-background-downloads.xml'
    for bad in (b'<?xml version="1.0"?><map><string name="job.b">{', b'\xff\xfe', b'', b'\0' * 500): open(x, 'wb').write(bad); ok(p.run('ids') == '' and open(x + '.damaged', 'rb').read() == bad, 'put aside'); ok(p.add(p.item('a')) == 'ok' and p.run('ids') == 'book', 'and downloads go on'); p.run('cancel', 'book')
@case
def random_xml(p):
    x = p.dir + '/shared_prefs/operalibre-background-downloads.xml'; p.add(p.item('a')); good = open(x, 'rb').read()
    for i in range(150):
        b = bytearray(good)
        for _ in range(rnd.randint(1, 6)): at = rnd.randrange(len(b)); b[at:at + rnd.randint(0, 9)] = rnd.choice([b'', b'<', b'&', b'"', b'\xff', b'/>', b'{', rnd.randbytes(3)])
        open(x, 'wb').write(b); p.run('ids'); p.run('status', 'book')
    ok(True, 'random damage never traps')
@case
def random_addresses(p):
    bits = ['http://', 'https://', ORIGIN, ORIGIN + '/listen', '/', '//', '?', '#', '%2e', '%', '%zz', '..', '.', ':', ':80', ':99999999999', '@', '[', ']', '[::1]', '\\', ' ', 'ü', '📚', '\0', 'a', 'api/a', '&', '\n', 'http:', '127.0.0.1']
    for i in range(400):
        u = ''.join(rnd.choice(bits) for _ in range(rnd.randint(0, 7))); r = p.add(p.item('a', url=u), id='r%d' % i)
        if r == 'ok': ok(u.startswith(ORIGIN + '/listen/') or u in (ORIGIN + '/listen',) or u.startswith((ORIGIN + '/listen?', ORIGIN + '/listen#')) or urllib.parse.urlsplit(u).path.replace('//', '/').startswith('/listen'), 'allowed %r' % u)
        tricks['a'] = {'to': ''.join(rnd.choice(bits) for _ in range(rnd.randint(1, 5))).replace('\n', '').replace('\0', '').encode('utf8').decode('latin1')}
        if i % 4 == 0: p.add(p.item('a'), id='x'); p.run('drain'); p.run('cancel', 'x'); p.run('cancel', 'r%d' % i)
        else: p.run('cancel', 'r%d' % i)
    ok(elsewhere_seen == [] and all(s[0].replace('//', '/').startswith('/listen') for s in seen), 'only the server was asked, and only below its folder', [s[0] for s in seen if not s[0].startswith('/listen')][:5])
@case
def random_faults(p):
    names = ['r%d' % i for i in range(5)]; bodies = {n: rnd.randbytes(rnd.randint(1, 900_000)) for n in names}; p.add(*[p.item(n) for n in names])
    for round in range(60):
        for n in names: tricks[n] = rnd.choice([{}, {'cut': rnd.randint(0, 900_000)}, {'lie': rnd.randint(1, 500)}, {'status': 503}, {'ignore_range': True}, {'mode': 'chunked'}, {'mode': 'chunked', 'cut': 1000}, {'range': 'bytes 5-9/10'}, {'etag': ''}]); tricks[n]['body'] = bodies[n]; tricks[n].setdefault('etag', etag(bodies[n]))
        p.run('drain')
        for n in names: ok(not os.path.exists(p.path(n)) or p.whole(n, bodies[n]), 'round %d: %s is damaged' % (round, n))
        s = p.job()['state']
        if s == 'completed': break
        if s == 'failed': p.add(*[p.item(n) for n in names])
    ok(s == 'completed', 'completes in the end'); print('random faults: %d rounds' % (round + 1))
print('downloads: %d checks passed, seed %d' % (passed, SEED))
