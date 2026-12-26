"""real.py APK OUT SERVER [local|server]   the whole app against a real server with a scratch library: signs in, downloads a book in the page, plays it with the network gone. Pictures go to OUT."""
import sys, os, struct, subprocess, tempfile, shutil, socket, urllib.request; sys.path.insert(0, os.path.dirname(__file__)); from phone import *
apk, out = sys.argv[1:3]; os.makedirs(out, exist_ok=True); SERVER = os.path.abspath(sys.argv[3]); count = 0
def ok(c, what, *more):
    global count
    if not c: print('FAILED', what, *more); shot(out + '/failed.png'); raise SystemExit(1)
    count += 1; print('ok', what, *more)
sh('cmd connectivity airplane-mode disable', check=False)  # A run that was cut off may have left it on.
d = tempfile.mkdtemp(prefix='opl-real-'); n = 60 * 8000 * 2; wav = b'RIFF' + struct.pack('<I', 36 + n) + b'WAVEfmt ' + struct.pack('<IHHIIHH', 16, 1, 1, 8000, 16000, 2, 16) + b'data' + struct.pack('<I', n) + bytes(n)
for t in ('Erstes Buch', 'Second Book'):
    os.makedirs('%s/library/%s' % (d, t)); [open('%s/library/%s/%s Track.wav' % (d, t, k), 'wb').write(wav) for k in ('01', '02')]
s = socket.socket(); s.bind(('127.0.0.1', 0)); port = s.getsockname()[1]; s.close(); open(d + '/server.config', 'w').write('deployment_mode = lan\nhost = 127.0.0.1\nport = %d\nlibrary_root = library\ndata_dir = data\nlibation_auto_refresh_hours = 0\n' % port); os.mkdir(d + '/bin')
srv = subprocess.Popen([SERVER], cwd=d, env={'PATH': d + '/bin', 'HOME': d, 'OPERALIBRE_SERVER_CONFIG': d + '/server.config'}, stdout=open(d + '/log', 'w'), stderr=subprocess.STDOUT)
try:
    def api(path, body=None, token=None): r = urllib.request.Request('http://127.0.0.1:%d%s' % (port, path), data=None if body is None else json.dumps(body).encode(), headers={'Content-Type': 'application/json', **({'Authorization': 'Bearer ' + token} if token else {})}); return json.load(urllib.request.urlopen(r, timeout=10))
    for _ in range(60):
        try: api('/api/health'); break
        except Exception: time.sleep(.3)
    token = api('/api/auth/setup', {'username': 'tester', 'password': 'a long scratch password'})['token']; books = []
    for _ in range(40):
        books = api('/api/books', token=token)
        if len(books) == 2: break
        time.sleep(.3)
    adb('uninstall', APP, check=False); install(apk, 'grant'); start(); p = Page(40); time.sleep(4); p = Page(20); shot(out + '/1-first.png'); base = 'http://10.0.2.2:%d' % port
    text = lambda: p.js('document.body?document.body.innerText:""'); ok('OperaLibre' in p.js('document.title'), 'first page', text()[:120].replace('\n', ' | '))
    # The page's own sign-in, by its own keys.
    r = p.js("fetch('%s/api/auth/login',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({username:'tester',password:'a long scratch password'})}).then(async r=>[r.status,await r.json()])" % base); ok(isinstance(r, list) and r[0] == 200, 'the page reaches the server over plain http', str(r)[:80] if not isinstance(r, list) else ''); tok = r[1]['token']
    p.js("(localStorage.setItem('operalibre.serverUrl','%s'),localStorage.setItem('operalibre.serverType','operalibre'),localStorage.setItem('operalibre.authToken','%s'),localStorage.removeItem('operalibre.localMode'),setTimeout(()=>location.reload(),50),1)" % (base, tok)); time.sleep(5); p = Page(30)
    if 'Sign in' in text():
        p.js("(()=>{const set=(e,v)=>{Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set.call(e,v);e.dispatchEvent(new Event('input',{bubbles:true}))};const i=[...document.querySelectorAll('input')];set(i.find(e=>e.type!=='password'),'tester');set(i.find(e=>e.type==='password'),'a long scratch password');setTimeout(()=>document.querySelector('form button[type=submit],form button').click(),200);return 1})()")
    end = time.time() + 20
    while 'Second Book' not in text() and time.time() < end: time.sleep(.5)
    shot(out + '/2-library.png'); ok('Second Book' in text(), 'the library', text()[:160].replace('\n', ' | '))
    click = lambda pattern: p.js("(()=>{const r=new RegExp(%s,'i');const e=[...document.querySelectorAll('button,a,[role=button]')].filter(e=>e.offsetParent!==null&&r.test((e.getAttribute('aria-label')||'')+' '+e.innerText))[0];if(!e)return [...document.querySelectorAll('button')].filter(e=>e.offsetParent!==null).map(e=>(e.getAttribute('aria-label')||e.innerText).slice(0,40));e.click();return true})()" % json.dumps(pattern))
    print('open', click('Second Book')); time.sleep(3); shot(out + '/3-book.png'); r = click('^download|save.*(offline|device)|make available|download (this|for|to|book)'); print('download', r if r is True else json.dumps(r, ensure_ascii=False)[:900])
    end = time.time() + 40; done = False
    while time.time() < end and not done: time.sleep(1); done = '"completed"' in inside('cat shared_prefs/operalibre-background-downloads.xml', check=False).replace('&quot;', '"')
    shot(out + '/4-downloaded.png'); files = inside('find files/offline-media -type f -size +0', check=False).split(); ok(done and sum(f.endswith('.wav') for f in files) == 2, 'the page downloaded the book', files[:6])
    srv.kill(); srv.wait(); sh('cmd connectivity airplane-mode enable'); adb('shell', 'am', 'force-stop', APP); start(); time.sleep(6); p = Page(30); end = time.time() + 20
    while 'Second Book' not in text() and time.time() < end: time.sleep(.5)
    shot(out + '/5-offline.png'); ok('Second Book' in text(), 'the book is there without a network', text()[:120].replace('\n', ' | '))
    wavs = [f for f in files if f.endswith('.wav')]; r = p.js("new Promise((a,b)=>{const x=new Audio(Capacitor.convertFileSrc('file:///data/user/0/%s/%s'));x.onloadedmetadata=()=>{x.currentTime=41};x.onseeked=()=>a([Math.round(x.duration),x.currentTime]);x.onerror=()=>b(new Error('audio '+x.error.code+' '+x.error.message))})" % (APP, wavs[0].replace(' ', '%20'))); ok(r == [60, 41], 'plays and seeks offline', r)
    t = adb('logcat', '-d'); ok(tok not in t and token not in t, 'no token in the system log')
finally: sh('cmd connectivity airplane-mode disable', check=False); srv.kill(); shutil.rmtree(d)
print('%d checks passed' % count)
