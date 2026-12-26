"""same.py JAVA.apk BLOOD.apk   asks both apps the same things through the bridge and compares every answer."""
import sys, json, os, re, base64; sys.path.insert(0, os.path.dirname(__file__)); from phone import *
sh('settings put global hide_error_dialogs 1'); b64 = lambda s: base64.b64encode(s if isinstance(s, bytes) else s.encode()).decode()
D = dict(directory='DATA'); C = dict(directory='CACHE'); F = 'Filesystem'; calls = []
def q(p, m, **o): calls.append((p, m, o))
q('App', 'getState'); q('App', 'getLaunchUrl'); q('AppIcon', 'current'); q('AppIcon', 'select', name='Nope'); q('ScreenOrientation', 'orientation'); q('ScreenOrientation', 'lock')
for s in ('LIGHT', 'MEDIUM', 'HEAVY', 'odd'): q('Haptics', 'impact', style=s)
for m in ('selectionStart', 'selectionChanged', 'selectionEnd'): q('Haptics', m)
q('Share', 'canShare'); q('Share', 'share'); q('Share', 'share', url='odd:x'); q('FilePicker', 'copyFile'); q('FilePicker', 'copyFile', **{'from': 'content://none/x'}); q('LocalNotifications', 'checkPermissions')
for p in ('plain', 'a/b', 'with space/ü 📚.txt', 'x.d', '../out', 'a/../b', '/lead', 'a//b', '', '.', 'a/./b', "it's(1)+&=.m4a", 'per%20cent', 'q?h#.x'):
    q(F, 'getUri', path=p, **D); q(F, 'stat', path=p, **D)
q(F, 'getUri', path='x', **C); q(F, 'getUri', path='x', directory='EXTERNAL'); q(F, 'getUri', path='file:///data/x%20y.txt'); q(F, 'getUri', path='rel'); q(F, 'getUri', path='http://x/y'); q(F, 'getUri'); q(F, 'stat'); q(F, 'mkdir'); q(F, 'writeFile', path='x', **D); q(F, 'rename', **D)
q(F, 'readFile', path='t/none', **D); q(F, 'readdir', path='t', **D); q(F, 'rmdir', path='t', **D); q(F, 'deleteFile', path='t/none', **D); q(F, 'mkdir', path='t/a/b', **D); q(F, 'mkdir', path='t/a/b', recursive=True, **D); q(F, 'mkdir', path='t/a/b', recursive=True, **D); q(F, 'mkdir', path='t/c', **D)
q(F, 'writeFile', path='t/n/deep.txt', data=b64('hi'), **D); q(F, 'writeFile', path='t/n/deep.txt', data=b64('hi'), recursive=True, **D); q(F, 'writeFile', path='t/ü 📚.txt', data=b64('hällo 📚'), **D); q(F, 'readFile', path='t/ü 📚.txt', **D); q(F, 'readFile', path='t/ü 📚.txt', encoding='utf8', **D)
q(F, 'writeFile', path='t/u.txt', data='täxt 📚', encoding='utf8', **D); q(F, 'readFile', path='t/u.txt', **D); q(F, 'writeFile', path='t/p.txt', data='data:text/plain;base64,' + b64('pre'), **D); q(F, 'readFile', path='t/p.txt', **D); q(F, 'writeFile', path='t/bad.txt', data='!!!', **D); q(F, 'writeFile', path='t/empty.txt', data='', **D); q(F, 'readFile', path='t/empty.txt', **D); q(F, 'stat', path='t/empty.txt', **D)
q(F, 'appendFile', path='t/p.txt', data=b64('+more'), **D); q(F, 'readFile', path='t/p.txt', **D)
for o, l in ((0, 3), (2, 3), (3, 100), (99, 3), (-1, 2), (0, 0), (0, -5), (4, None)): q(F, 'readFile', path='t/p.txt', offset=o, **({} if l is None else {'length': l}), **D)
q(F, 'readFile', path='t/a', **D); q(F, 'writeFile', path='t/a', data=b64('x'), **D); q(F, 'readdir', path='t/p.txt', **D); q(F, 'readdir', path='t', **D); q(F, 'readdir', path='t/a/b', **D); q(F, 'stat', path='t/a', **D); q(F, 'stat', path='t/p.txt', **D)
q(F, 'rmdir', path='t/a', **D); q(F, 'deleteFile', path='t/a/b', **D); q(F, 'rmdir', path='t/p.txt', **D); q(F, 'writeFile', path='t/one', data=b64('1'), **D); q(F, 'writeFile', path='t/two', data=b64('2'), **D)
for m in ('copy', 'rename'):
    q(F, m, **{'from': 't/one', 'to': 't/two'}, **D); q(F, 'readFile', path='t/two', **D); q(F, m, **{'from': 't/none', 'to': 't/x'}, **D); q(F, m, **{'from': 't/two', 'to': 't/no/x'}, **D); q(F, m, **{'from': 't/two', 'to': 't/c'}, **D); q(F, m, **{'from': 't/n', 'to': 't/moved-' + m}, **D); q(F, 'readdir', path='t/moved-' + m, **D); q(F, m, **{'from': 't/two', 'to': 'two-' + m, 'toDirectory': 'CACHE'}, **D); q(F, 'readFile', path='two-' + m, **C); q(F, 'writeFile', path='t/one', data=b64('1'), **D); q(F, 'writeFile', path='t/two', data=b64('2'), **D); q(F, m, **{'from': 't/one', 'to': 't/one'}, **D); q(F, 'mkdir', path='t/n', **D); q(F, 'mkdir', path='t/m', **D); q(F, m, **{'from': 't/n', 'to': 't/m'}, **D)
q(F, 'rmdir', path='t', recursive=True, **D); q(F, 'stat', path='t', **D); q(F, 'rmdir', path='../files', recursive=True, **D); q(F, 'deleteFile', path='../shared_prefs/x', **D)
B = 'BackgroundDownloads'; q(B, 'getActiveJobIds'); q(B, 'getStatus'); q(B, 'getStatus', jobId='none'); q(B, 'cancelBook'); q(B, 'cancelBook', jobId='none'); q(B, 'enqueueBook'); q(B, 'enqueueBook', jobId='x', title='t', files=[]); q(B, 'enqueueBook', jobId='x', title='t', files=[{'url': 'http://a/b', 'path': '/x'}]); q(B, 'enqueueBook', jobId='x', title='t', serverOrigin='http://a', files=[{'url': 'http://b/b', 'path': '/x'}])
q('LibroDevice', 'request', action='status'); q('LibroDevice', 'request', action='nonsense'); q('LibroDevice', 'request', action='page', page=1); q('LibroDevice', 'request', action='connect'); q('LibroDevice', 'request', action='rename', email='a', nickname='b'); q('LibroDevice', 'request', action='disconnect'); q('LibroDevice', 'request', action='extract', folder='../x'); q('LibroDevice', 'request', action='extract', folder='libro-' + '0' * 36)
for m in ('acquireArchive', 'extract', 'loadRecoveryState'): q('GiftImport', m)
q('Nothing', 'at')
def ask(p, a, m, o):
    try: r = p.plugin(a, m, **o)
    except RuntimeError as e:
        print('BROKE at %s.%s %s: %s' % (a, m, o, e)); print('\n'.join(l for l in log().splitlines() if 'F/DEBUG' in l or 'F/libc' in l or 'AndroidRuntime' in l or 'JNI' in l or 'art' in l.split('(')[0] or 'blood' in l.lower())[-6000:]); raise SystemExit(1)
    return json.loads(re.sub(r'"(mtime|ctime)": \d{13}\b', r'"\1": 1', json.dumps(r)))
def run(apk):
    kept = '/tmp/opl-same-java.json'; key = json.dumps(calls)
    if 'java' in apk and os.path.exists(kept) and json.load(open(kept))[0] == key: return json.load(open(kept))[1:]
    adb('uninstall', APP, check=False); install(apk); start(); p = Page(40); time.sleep(3); p.js("new Promise(r=>document.readyState==='complete'?r():addEventListener('load',r))"); out = [ask(p, a, m, o) for a, m, o in calls]
    extra = {}
    for name, code in {'fetch js': "fetch('/appearance-boot.js').then(async r=>[r.status,r.headers.get('content-type'),(await r.text()).length])", 'fetch none': "fetch('/none.js').then(r=>r.status)", 'fetch route': "fetch('/some/route').then(async r=>[r.status,r.headers.get('content-type')])", 'png': "fetch('/icons/icon-192.png').then(async r=>[r.status,r.headers.get('content-type'),(await r.blob()).size])",
        'convert': "[Capacitor.convertFileSrc('/a b'),Capacitor.convertFileSrc('file:///a%20b'),Capacitor.convertFileSrc('content://x/y'),Capacitor.convertFileSrc('http://x')]", 'platform': "[Capacitor.getPlatform(),Capacitor.isNativePlatform(),location.origin,Capacitor.isPluginAvailable('LibroDevice'),Capacitor.isPluginAvailable('NativeTabs')]",
        'range': "(async()=>{const P=(m,o)=>Capacitor.nativePromise('Filesystem',m,o);await P('writeFile',{path:'r f.mp3',directory:'DATA',data:btoa('0123456789'.repeat(1000))});const u=Capacitor.convertFileSrc((await P('getUri',{path:'r f.mp3',directory:'DATA'})).uri);const out=[];for(const h of ['bytes=0-','bytes=5-9','bytes=9995-','bytes=100-199']){const r=await fetch(u,{headers:{Range:h}});const t=await r.text();out.push([r.status,r.headers.get('content-range'),r.headers.get('content-type'),t.length,t.slice(0,12)])}const r=await fetch(u);out.push([r.status,(await r.text()).length]);await P('deleteFile',{path:'r f.mp3',directory:'DATA'});return out})()",
        'missing file': "fetch(Capacitor.convertFileSrc('/data/user/0/com.operalibre.mobile/files/none.mp3')).then(r=>r.status)", 'listener': "(async()=>{const s=await Capacitor.addListener('App','appStateChange',()=>{});return typeof s.remove})()"}.items():
        try: extra[name] = p.js(code)
        except Exception as e: extra[name] = str(e)[:200]
    if 'java' in apk: json.dump([key, out, extra], open(kept, 'w'))
    return out, extra
java, jx = run(sys.argv[1]); blood, bx = run(sys.argv[2]); same = 0
for (a, m, o), x, y in zip(calls, java, blood):
    if m == 'readdir' and x and y and 'files' in x and 'files' in y: x['files'].sort(key=lambda f: f['name']); y['files'].sort(key=lambda f: f['name'])
    if x == y: same += 1
    else: print('DIFFERS %s.%s %s\n   java  %s\n   blood %s' % (a, m, json.dumps(o, ensure_ascii=False)[:160], json.dumps(x, ensure_ascii=False)[:400], json.dumps(y, ensure_ascii=False)[:400]))
for k in jx:
    if jx[k] == bx[k]: same += 1
    else: print('DIFFERS %s\n   java  %s\n   blood %s' % (k, jx[k], bx[k]))
print('%d of %d answers the same' % (same, len(calls) + len(jx))); print('\n'.join(l for l in log().splitlines() if 'AndroidRuntime' in l or 'F/libc' in l or 'blood trap' in l)[:2000])
