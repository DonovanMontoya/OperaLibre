"""carry.py JAVA.apk BLOOD.apk [PART...]   downloads on the emulator: behind other apps, killed, without a network, and over an update from today's app."""
import sys, os, hashlib, threading, random, time; sys.path.insert(0, os.path.dirname(__file__)); from phone import *
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
JAVA, BLOOD = sys.argv[1:3]; parts = sys.argv[3:]; SECRET = 'SECRET%d' % random.randrange(10**9); BIG = random.Random(5).randbytes(6_000_000); seen = []; pace = [0]
class H(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def do_GET(self):
        rng = self.headers.get('Range'); seen.append((self.path.split('?')[0], rng, self.headers.get('If-Range'))); tag = '"big"'; a = int(rng[6:-1]) if rng and self.headers.get('If-Range') == tag else 0
        self.send_response(206 if a else 200); self.send_header('ETag', tag); self.send_header('Content-Length', str(len(BIG) - a))
        if a: self.send_header('Content-Range', 'bytes %d-%d/%d' % (a, len(BIG) - 1, len(BIG)))
        self.end_headers()
        try:
            while a < len(BIG): self.wfile.write(BIG[a:a + 60000]); a += 60000; time.sleep(pace[0])
        except OSError: pass
s = ThreadingHTTPServer(('127.0.0.1', 0), H); s.daemon_threads = True; threading.Thread(target=s.serve_forever, daemon=True).start(); O = 'http://10.0.2.2:%d' % s.server_address[1]
R = '/data/user/0/%s/files/offline-media/' % APP; HASH = hashlib.sha256(BIG).hexdigest(); count = 0
def ok(c, what, *more):
    global count
    if not c: print('FAILED', what, *more); print('\n'.join(l for l in log().splitlines() if APP in l or 'AndroidRuntime' in l)[-4000:]); raise SystemExit(1)
    count += 1; print('ok', what, *more)
def add(p, id, *names): return p.plugin('BackgroundDownloads', 'enqueueBook', jobId=id, title='Buch 📚 ' + id, serverOrigin=O, files=[{'url': '%s/%s?token=%s' % (O, n, SECRET), 'path': 'file://%s%s/%s' % (R, id, n), 'label': n, 'required': True} for n in names])
def state(id): t = inside('cat shared_prefs/operalibre-background-downloads.xml', check=False).replace('&quot;', '"'); m = re.search('name="job.%s">(.*?)</string>' % id, t, re.S); return re.search('"state":"(\\w+)"', m.group(1)).group(1) if m else None
def whole(id, n): return HASH in inside('sha256sum files/offline-media/%s/%s' % (id, n), check=False)
def until(f, seconds=60):
    end = time.time() + seconds
    while time.time() < end:
        v = f()
        if v: return v
        time.sleep(.5)
def fresh(apk): adb('uninstall', APP, check=False); install(apk, 'grant'); start(); p = Page(40); time.sleep(4); return Page(20)
def no_secret(): t = adb('logcat', '-d'); ok(SECRET not in t, 'no token in the system log (%d lines)' % t.count('\n'))
def want(n): return not parts or n in parts
adb('logcat', '-c')
if want('front'):
    p = fresh(BLOOD); pace[0] = .02; ok(add(p, 'one', 'a.m4b', 'b.m4b') is None, 'queued'); r = until(lambda: (lambda x: x if 0 < x.get('fraction', 0) < 1 else None)(p.plugin('BackgroundDownloads', 'getStatus', jobId='one')), 30); ok(r and r['state'] == 'running', 'runs', r); n = sh('dumpsys notification --noredact | grep -A25 "pkg=%s" | grep -E "android.title|android.text|progress"' % APP, check=False); ok('Downloading Buch 📚 one' in n, 'notification', n.strip()[:200].replace('\n', ' '))
    ok(until(lambda: state('one') == 'completed') and whole('one', 'a.m4b') and whole('one', 'b.m4b'), 'whole'); ok(p.plugin('BackgroundDownloads', 'getActiveJobIds') == {'jobIds': []}, 'nothing waits'); ok(until(lambda: 'offline-downloads' not in sh('dumpsys notification | grep -A3 "NotificationRecord.*%s"' % APP, check=False), 10), 'notification gone')
    u = p.js("fetch(Capacitor.convertFileSrc('file://%sone/a.m4b'),{headers:{Range:'bytes=5000000-'}}).then(async r=>[r.status,(await r.arrayBuffer()).byteLength])" % R); ok(u == [206, 1000000], 'the page can play from the middle', u)
if want('behind'):
    p = fresh(BLOOD); pace[0] = .05; add(p, 'two', 'a.m4b', 'b.m4b'); ok(until(lambda: state('two') == 'running'), 'runs'); sh('input keyevent HOME'); ok(until(lambda: state('two') == 'completed', 90) and whole('two', 'b.m4b'), 'goes on behind other apps')
if want('killed'):
    p = fresh(BLOOD); pace[0] = .05; seen.clear(); add(p, 'three', 'a.m4b'); until(lambda: seen); time.sleep(2.5); sh('input keyevent HOME'); inside('kill -9 ' + pid()); t = time.time(); ok(not whole('three', 'a.m4b') and inside('ls files/offline-media/three').count('.part') == 2, 'killed half way: only a part', inside('ls -l files/offline-media/three').strip().replace('\n', ' | '))
    pace[0] = 0; back = until(lambda: state('three') == 'completed', 75)
    if not back: print('Android waits longer; asked to go on now:', sh('cmd jobscheduler run -f %s 1' % APP, check=False).strip()); back = until(lambda: state('three') == 'completed', 30)
    ok(back and whole('three', 'a.m4b'), 'whole again by itself after %d s' % (time.time() - t)); ok(seen[-1][1] and seen[-1][2] == '"big"', 'from where it was', seen[-1])
if want('cancel'):
    p = fresh(BLOOD); pace[0] = .05; add(p, 'four', 'a.m4b'); until(lambda: state('four') == 'running'); time.sleep(1); ok(p.plugin('BackgroundDownloads', 'cancelBook', jobId='four') is None and state('four') is None, 'cancelled'); ok(until(lambda: inside('ls -A files/offline-media/four', check=False).strip() == '', 10), 'nothing left on disk')
if want('offline'):
    p = fresh(BLOOD); pace[0] = .05; seen.clear(); add(p, 'five', 'a.m4b'); until(lambda: seen); time.sleep(1); sh('cmd connectivity airplane-mode enable'); ok(until(lambda: state('five') == 'queued', 90), 'network gone: waits'); add(p, 'six', 'c.m4b'); time.sleep(3); ok(state('six') == 'queued', 'a book asked for without a network waits'); pace[0] = 0; sh('cmd connectivity airplane-mode disable'); t = time.time(); ok(until(lambda: state('five') == 'completed' and state('six') == 'completed', 100), 'both whole %d s after the network is back' % (time.time() - t)); ok(whole('five', 'a.m4b') and whole('six', 'c.m4b'), 'contents')
if want('update'):
    p = fresh(JAVA); info = p.plugin('App', 'getInfo'); p.js("(localStorage.setItem('opl-test','kept 📚'),1)"); p.js("new Promise((a,b)=>{const r=indexedDB.open('opl',1);r.onupgradeneeded=()=>r.result.createObjectStore('s');r.onsuccess=()=>{const t=r.result.transaction('s','readwrite');t.objectStore('s').put('deep','k');t.oncomplete=()=>a(1)};r.onerror=b})"); p.plugin('Filesystem', 'writeFile', path='library/x.json', data='eyJhIjoxfQ==', directory='DATA', recursive=True); p.plugin('AppIcon', 'select', name='Fern'); time.sleep(1)
    pace[0] = .8; seen.clear(); add(p, 'old', 'a.m4b'); add(p, 'next', 'n.m4b'); ok(until(lambda: state('old') == 'running'), 'today\'s app downloads', info); time.sleep(3); sh('input keyevent HOME'); before = len(seen); print(install(BLOOD).strip()); pace[0] = .01; t = time.time()
    r = until(lambda: state('old') == 'completed' and state('next') == 'completed', 80)
    if not r: print('needed a push:', sh('cmd jobscheduler run -f %s 1' % APP, check=False).strip())
    ok(until(lambda: state('old') == 'completed' and state('next') == 'completed', 60) and whole('old', 'a.m4b') and whole('next', 'n.m4b'), 'both books whole %d s after the update, app never opened: %s' % (time.time() - t, not not r)); ok(seen[before][1] and seen[before][2] == '"big"', 'went on where today\'s app was', seen[before])
    print(sh('am start -W -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -n %s/.LauncherFern' % APP)); p = Page(40); ok(p.plugin('App', 'getInfo')['version'] == '1.3.4', 'the new app'); ok(p.js("localStorage.getItem('opl-test')") == 'kept 📚', 'localStorage kept'); ok(p.js("new Promise((a,b)=>{const r=indexedDB.open('opl',1);r.onsuccess=()=>{const q=r.result.transaction('s').objectStore('s').get('k');q.onsuccess=()=>a(q.result)};r.onerror=b})") == 'deep', 'IndexedDB kept'); ok(p.plugin('Filesystem', 'readFile', path='library/x.json', directory='DATA') == {'data': 'eyJhIjoxfQ=='}, 'files kept'); ok(p.plugin('AppIcon', 'current') == {'name': 'Fern'}, 'icon kept')
no_secret(); print('%d checks passed' % count)
