"""The emulator, for the tests: installs and starts the app, looks into its page through the web view's debug port, reads its files."""
import base64, json, os, re, socket, struct, subprocess, time, urllib.request
LAB = os.environ.get('ANDROID_LAB') or os.path.expanduser('~/Android-Test-Lab'); ADB = [LAB + '/bin/adb', '-s', 'emulator-5558']; APP = 'com.operalibre.mobile'
def adb(*a, check=True, data=None, timeout=90, text=True):
    r = subprocess.run(ADB + list(a), input=data, capture_output=True, timeout=timeout)
    if check and r.returncode: raise RuntimeError('adb %s: %s' % (a[:3], (r.stderr or r.stdout).decode(errors='replace')[:300]))
    return r.stdout.decode(errors='replace') if text else r.stdout
def sh(c, **k): return adb('shell', c, **k)
def inside(c, **k): return sh("run-as %s sh -c '%s'" % (APP, c.replace("'", "'\\''")), **k)
def install(apk, *flags): return adb('install', '-r', '-g' if 'grant' in flags else '-t', apk, timeout=180)
def shot(path): open(path, 'wb').write(adb('exec-out', 'screencap', '-p', text=False))
def pid(): return sh('pidof ' + APP, check=False).strip()
def start(*extra): return sh('am start -W -n %s/.MainActivity %s' % (APP, ' '.join(extra)))
def log(): return adb('logcat', '-d', '-v', 'brief')
class Page:
    """The app's page, through the debugger of its web view."""
    def __init__(self, wait=30):
        end = time.time() + wait
        while True:
            try: self.connect(end); return
            except (RuntimeError, OSError) as e:
                # A process on its way out may still answer; the next one is the one we want.
                if time.time() > end: raise
                time.sleep(.5)
    def connect(self, end):
        self.n = 0; self.events = []
        while True:
            try:
                p = pid(); assert p; port = adb('forward', 'tcp:0', 'localabstract:webview_devtools_remote_' + p).strip()
                urllib.request.install_opener(urllib.request.build_opener(urllib.request.ProxyHandler({})))
                all = json.load(urllib.request.urlopen('http://127.0.0.1:%s/json' % port, timeout=3)); t = [x for x in all if x['url'].startswith('https://localhost')][0]; break
            except Exception as e:
                if time.time() > end: raise RuntimeError('no page: %r' % e)
                time.sleep(.3)
        path = t['webSocketDebuggerUrl'].split('/', 3)[3]; self.s = socket.create_connection(('127.0.0.1', int(port)), timeout=60)
        self.s.sendall(('GET /%s HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: %s\r\nSec-WebSocket-Version: 13\r\n\r\n' % (path, base64.b64encode(os.urandom(16)).decode())).encode())
        b = b''
        while b'\r\n\r\n' not in b: b += self.s.recv(1)
        while self.js('!!(window.Capacitor&&Capacitor.nativePromise)') is not True:
            if time.time() > end: raise RuntimeError('no bridge')
            time.sleep(.2)
    def _read(self, n):
        b = b''
        while len(b) < n:
            c = self.s.recv(n - len(b))
            if not c: raise RuntimeError('page closed')
            b += c
        return b
    def call(self, method, **params):
        self.n += 1; m = json.dumps({'id': self.n, 'method': method, 'params': params}).encode(); k = os.urandom(4); n = len(m)
        h = b'\x81' + (bytes([128 | n]) if n < 126 else bytes([254]) + struct.pack('>H', n) if n < 65536 else bytes([255]) + struct.pack('>Q', n)); self.s.sendall(h + k + bytes(c ^ k[i % 4] for i, c in enumerate(m)))
        while True:
            all = b''
            while True:
                a, b = self._read(2); n = b & 127; n = struct.unpack('>H', self._read(2))[0] if n == 126 else struct.unpack('>Q', self._read(8))[0] if n == 127 else n; d = self._read(n)
                if a & 15 in (0, 1, 2): all += d
                if a & 128: break
            r = json.loads(all) if all else {}
            if r.get('id') == self.n: return r
            self.events.append(r)
    def js(self, code):
        """The value of an expression, waited for. A refusal comes back as {'error': {message, code}}."""
        r = self.call('Runtime.evaluate', expression='(async()=>{try{return {value:await (%s)}}catch(e){return {error:{message:e&&e.message,code:e&&e.code,name:e&&e.name}}}})()' % code, awaitPromise=True, returnByValue=True)
        if 'result' not in r or 'value' not in r['result'].get('result', {}): raise RuntimeError(str(r)[:500])
        v = r['result']['result']['value']; return {'error': {k: x for k, x in v['error'].items() if x is not None}} if 'error' in v else v.get('value')
    def plugin(self, plugin, method, **options): return self.js('Capacitor.nativePromise(%s,%s,%s)' % (json.dumps(plugin), json.dumps(method), json.dumps(options)))
