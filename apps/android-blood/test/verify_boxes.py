"""verify_boxes.py TRIAL [SEED]   gifts and bought books against archives that lie, and leases and records against links and crashes."""
import base64, hashlib, io, json, os, random, shutil, struct, subprocess, sys, tempfile, zipfile, zlib
TRIAL = os.path.abspath(sys.argv[1]); SEED = int(sys.argv[2]) if len(sys.argv) > 2 else 1; rnd = random.Random(SEED); passed = 0; ID = 'gift____________'; MAX = 25 * 1024 ** 3
sha = lambda b: hashlib.sha256(b).hexdigest(); b64 = lambda b: base64.b64encode(b).decode()
def ok(c, what, *more):
    global passed
    if not c: raise SystemExit('FAILED: %s %s' % (what, more))
    passed += 1
class Box:
    def __init__(self, room=None):
        self.dir = os.path.realpath(tempfile.mkdtemp(prefix='opl-box-')); self.room = self.dir + '.room'; self.set_room(room)
        self.p = subprocess.Popen([TRIAL, self.dir, 'boxes'], env={'PATH': '/none', 'HOME': self.dir, 'ROOM_FILE': self.room}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    def set_room(self, n): open(self.room, 'w').write('' if n is None else str(n))
    def __enter__(self): return self
    def __exit__(self, *a): self.p.stdin.close(); e = self.p.stderr.read().decode(); self.p.wait(); shutil.rmtree(self.dir); os.remove(self.room); ok(self.p.returncode == 0 and 'trap' not in e, 'no trap', e[:300])
    def q(self, op, **o):
        self.p.stdin.write((json.dumps(dict(op=op, **o)) + '\n').encode()); self.p.stdin.flush(); r = self.p.stdout.readline().decode().rstrip('\n')
        if not r: raise SystemExit('FAILED: died at %s: %s' % (op, self.p.stderr.read().decode()[:500]))
        return r
    def no(self, what, op, **o): r = self.q(op, **o); ok(r.startswith('refused'), what, r)
    def put(self, name, data): f = self.dir + '/' + name; os.makedirs(os.path.dirname(f), exist_ok=True); open(f, 'wb').write(data); return f
    def left(self): return [n for n in os.listdir(self.dir) if n.startswith('.gift-staging-')]
def archive(files, method=zipfile.ZIP_DEFLATED):
    b = io.BytesIO(); z = zipfile.ZipFile(b, 'w', method); [z.writestr(n, d) for n, d in files]; z.close(); return b.getvalue()
asset = lambda n, d, **k: dict({'name': n, 'size': len(d), 'sha': sha(d)}, **k)
def unpack(x, data, assets, id=ID): return x.q('unpack', id=id, path=x.put('a.zip', data), assets=assets, lease='m%d' % rnd.randrange(10**9))
# The Java tests of the extractor.
with Box() as x:
    book = b'offline ebook'; z = archive([('book.epub', book)]); a = [asset('book.epub', book)]
    r = unpack(x, z, a); ok(r == x.dir + '/gift-' + ID and open(r + '/book.epub', 'rb').read() == book, 'contents'); ok(unpack(x, z, a) == r, 'again'); os.remove(x.dir + '/a.zip'); ok(x.q('unpack', id=ID, path=x.dir + '/a.zip', assets=a, lease='m') == r, 'committed without its source')
    ok(unpack(x, archive([('../escape', book)]), a, 'gift___________2').startswith('refused'), 'escape'); ok(unpack(x, z, [asset('book.epub', book, sha='0' * 64)], 'gift___________3').startswith('refused') and not os.path.exists(x.dir + '/gift-gift___________3'), 'bad hash')
    big = b'\7' * (8 << 20); ok(unpack(x, archive([('audio.m4b', big)]), [dict(name='audio.m4b', size=1024, sha=sha(big))], 'gift___________4').startswith('refused'), 'expansion'); r2 = unpack(x, archive([('audio.m4b', big)]), [asset('audio.m4b', big)], 'gift___________5'); ok(open(r2 + '/audio.m4b', 'rb').read() == big, 'large')
    open(r + '/book.epub', 'wb').write(b'altered file!'); ok(unpack(x, z, a).startswith('refused'), 'changed after commit'); open(r + '/book.epub', 'wb').write(book); open(r + '/more', 'wb').write(b'x'); ok(unpack(x, z, a).startswith('refused'), 'something added'); os.remove(r + '/more'); os.rename(r, r + '-x'); os.symlink(r + '-x', r); ok(unpack(x, z, a).startswith('refused'), 'a link for a gift'); ok(x.left() == [], 'nothing left behind')
    for n in ('', '.', '..', 'a/b', 'a\\b', 'x\x7f', 'x\x85', 'x\n', '\u00e9' * 128, 'a\0'): ok(unpack(x, archive([('ok', b'1')]), [dict(name=n, size=1, sha=sha(b'1'))], 'gift__________n1').startswith('refused'), 'name %r' % n)
    for n in ('\u00e9' * 127, 'می\u200cخواهم.mp3', '\U0001f469\u200d\U0001f4bb.m4b', '...', ' ', '-rf'): i = 'gift__________g%d' % rnd.randrange(10**6); ok(unpack(x, archive([(n, b'1')]), [asset(n, b'1')], i).endswith(i), 'good name %r' % n)
    for i in ('short', 'x' * 129, '../' + ID, 'gift/___________', 'gift____________\n'): ok(unpack(x, z, a, i).startswith('refused'), 'id %r' % i)
    s = random.Random(3).randbytes(1000); full = archive([('s', s)]); x.set_room(256 << 20); x.put('a.zip', full); ok('free space' not in unpack(x, full, [asset('s', s)], 'gift_________full1'), 'just enough room'); x.set_room((256 << 20) - 1); ok('free space' in unpack(x, full, [asset('s', s)], 'gift_________full2') and x.left() == [], 'no room')
# The Java structural ZIP64 cases.
def fixture(count, lw, cw, ew):
    d = b'small actual ZIP64 payload'; crc = zlib.crc32(d); out = b''; off = []; f = {'assets': []}
    for i in range(count):
        n = b'book-%03d.epub' % i; off.append(len(out)); f['assets'].append(asset(n.decode(), d)); s = 0xffffffff if lw else len(d)
        out += struct.pack('<IHHHIIIIHH', 0x04034b50, 45 if lw else 20, 0x800, 0, 0, crc, s, s, len(n), 20 if lw else 0) + n + (struct.pack('<HHQQ', 1, 16, len(d), len(d)) if lw else b'') + d
    f['central'] = len(out)
    for i in range(count):
        n = b'book-%03d.epub' % i; s = 0xffffffff if cw else len(d); out += struct.pack('<IHHHHIIIIHHHHHII', 0x02014b50, 45, 45 if lw or cw else 20, 0x800, 0, 0, crc, s, s, len(n), 28 if cw else 0, 0, 0, 0, 0, 0xffffffff if cw else off[i]) + n
        if i == 0: f['extra'] = len(out)
        if cw: out += struct.pack('<HHQQQ', 1, 24, len(d), len(d), off[i])
    size = len(out) - f['central']
    if ew: f['end64'] = len(out); out += struct.pack('<IQHHIIQQQQ', 0x06064b50, 44, 45, 45, 0, 0, count, count, size, f['central']); f['locator'] = len(out); out += struct.pack('<IIQI', 0x07064b50, 0, f['end64'], 1)
    f['end'] = len(out); out += struct.pack('<IIHHIIH', 0x06054b50, 0, 65535 if ew else count, 65535 if ew else count, 0xffffffff if ew else size, 0xffffffff if ew else f['central'], 0); f['bytes'] = bytearray(out); return f
def patch(f, at, v, w): f['bytes'][at:at + w] = (v & (1 << 8 * w) - 1).to_bytes(w, 'little')
cases = 0
with Box() as x:
    def ex(name, f, valid):
        global cases
        cases += 1; r = unpack(x, bytes(f['bytes']), f['assets'], 'zip64_fixture_%04d' % cases); ok(r.startswith('refused') != valid and x.left() == [] and (valid or not os.path.exists(x.dir + '/gift-zip64_fixture_%04d' % cases)), name, r)
    for n, a in (('ordinary', (1, 0, 0, 0)), ('server-local', (1, 1, 0, 0)), ('central', (1, 1, 1, 0)), ('end-only', (1, 0, 0, 1)), ('full', (1, 1, 1, 1)), ('256', (256, 1, 1, 1))): ex(n, fixture(*a), True)
    f = fixture(1, 1, 1, 1); n = len(f['bytes']); f['bytes'] += bytes(32); patch(f, f['end'] + 20, 32, 2); patch(f, n, 0x06054b50, 4); ex('signature in comment', f, True); L = 30 + 13
    def rej(name, *ps):
        f = fixture(1, 1, 1, 1)
        for p in ps: k, o, v, w = p; patch(f, (f[k] if isinstance(k, str) else k) + o, v, w)
        ex(name, f, False)
    for p in (('locator', 0, 0, 4), ('end64', 0, 0, 4), ('end64', 4, 43, 8), ('end64', 4, -1, 8), ('locator', 8, -1, 8), ('locator', 8, 1 << 32, 8), ('locator', 16, 2, 4), ('end64', 20, 1, 4), ('end64', 24, 2, 8), ('end', 10, 2, 2), ('end64', 40, -1, 8), ('end64', 48, -1, 8), ('end64', 48, 1 << 32, 8), ('end64', 40, 1000, 8), ('extra', 0, 2, 2), ('extra', 2, 23, 2), ('extra', 4, -1, 8), ('extra', 12, -1, 8), ('extra', 4, MAX + 1, 8), ('extra', 12, MAX + 1, 8), ('extra', 20, -1, 8), ('extra', 20, 1 << 32, 8), (L, 0, 2, 2), (L, 2, 15, 2), (L, 4, -1, 8), (L, 12, -1, 8), (8, 0, 9, 2), ('central', 10, 12, 2)): rej('patched %s' % (p,), p)
    rej('count overflow', ('end64', 24, -1, 8), ('end64', 32, -1, 8)); rej('257', ('end64', 24, 257, 8), ('end64', 32, 257, 8)); f = fixture(1, 1, 1, 1); del f['bytes'][-1]; ex('cut end', f, False)
    f = fixture(1, 1, 1, 1); f['bytes'][f['locator']:f['locator']] = bytes(65536); f['locator'] += 65536; patch(f, f['end64'] + 4, 44 + 65536, 8); ex('oversized record', f, False)
    f = fixture(257, 1, 1, 1); f['assets'].pop(); ex('257 entries', f, False)
    for s in (1, MAX + 1, 2**63 - 1): f = fixture(1, 1, 1, 1); f['assets'][0]['size'] = s; ex('manifest %d' % s, f, False)
    f = fixture(2, 1, 1, 1); f['assets'][0]['size'] = MAX; ex('aggregate', f, False)
print('%d structural ZIP64 cases' % cases)
# Random damage: whatever comes out must be exactly what was announced.
with Box() as x:
    good = 0; files = [('one.mp3', rnd.randbytes(3000)), ('two.txt', b'words ' * 5000), ('null', b'')]
    for i in range(700):
        z = bytearray(archive(files, rnd.choice([0, 8])))
        for _ in range(rnd.choice([1, 1, 2, 5])):
            k = rnd.random(); at = rnd.randrange(len(z)) if k < .4 else rnd.randrange(max(0, len(z) - 250), len(z))
            if k < .8: z[at] = rnd.randrange(256)
            elif k < .9: del z[at:at + rnd.randint(1, 40)]
            else: z[at:at] = rnd.randbytes(rnd.randint(1, 9))
        id = 'random_%09d' % i; r = unpack(x, bytes(z), [asset(*f) for f in files], id)
        if not r.startswith('refused'): good += 1; ok(all(open(r + '/' + n, 'rb').read() == d for n, d in files) and len(os.listdir(r)) == 3, 'damage passed as whole')
        else: ok(not os.path.exists(x.dir + '/gift-' + id), 'refused but there')
    ok(x.left() == [], 'left'); print('random damage: 700 archives, %d still whole' % good)
# Bought books.
with Box() as x:
    def bookof(parts, most=MAX):
        d = x.dir + '/b%d' % rnd.randrange(10**9); os.mkdir(d); [open(d + '/' + n, 'wb').write(b) for n, b in parts]; return d, x.q('book', path=d, most=most)
    m = rnd.randbytes(5000); d, r = bookof([('part-000.zip', archive([('x/01 – Ä.mp3', m), ('cover.jpg', b'j'), ('dir/', b'')])), ('part-001.zip', archive([('02.MP3', m)], 0)), ('ignored.part', b'x')]); ok(r == '01 – Ä.mp3|02.MP3' and open(d + '/extracted/01 – Ä.mp3', 'rb').read() == m, 'tracks', r); ok(x.q('book', path=d, most=MAX) == r, 'again after a crash')
    ok(bookof([('part-000.m4b', m)])[1] == 'part-000.m4b', 'm4b')
    for why, parts in (('empty', []), ('empty track', [('a.zip', archive([('1.mp3', b'')]))]), ('twice', [('a.zip', archive([('a/1.mp3', m), ('b/1.MP3', m)]))]), ('up', [('a.zip', archive([('../1.mp3', m)]))]), ('up inside', [('a.zip', archive([('a/../../1.mp3', m)]))]), ('root', [('a.zip', archive([('/1.mp3', m)]))]), ('cut', [('a.zip', archive([('1.mp3', m)])[:-30])]), ('none', [('a.zip', archive([('1.txt', m)]))]), ('garbage', [('a.zip', m)])): d, r = bookof(parts); ok(r.startswith('refused') and not os.path.exists(d + '/extracted'), 'book ' + why, r)
    ok('25 GiB' in bookof([('a.zip', archive([('1.mp3', bytes(100000))]))], 99999)[1], 'a bomb'); z = bytearray(archive([('1.mp3', bytes(100000))])); c = z.rfind(b'PK\1\2'); z[c + 24:c + 28] = z[22:26] = struct.pack('<I', 500); d, r = bookof([('a.zip', bytes(z))]); ok(r.startswith('refused') and not os.path.exists(d + '/extracted'), 'a bomb that lies'); x.set_room(1); ok('free space' in bookof([('a.zip', archive([('1.mp3', m)]))])[1], 'full')
# Leases.
with Box() as x:
    I = x.dir + '/gift-incoming'; T = lambda r: r.split(' '); g = T(x.q('acquire', id=ID, owner=1, create=True, most=10)); ok(len(g[0]) == 43 and g[1] == '0' and g[2] == sha(b''), 'lease'); L = dict(id=ID, owner=1, lease=g[0])
    x.no('held', 'acquire', id=ID, owner=2, create=False, most=10); x.no('forget', 'quiet', id=ID); x.no('other owner', 'append', **dict(L, owner=2), offset=0, data='AQ=='); x.no('gap', 'append', **L, offset=1, data='AQ==')
    for d in ('', 'AQ', 'AQ=', 'AQ==\n', 'AR==', '====', '\u00e9', b64(bytes(65537)), b64(bytes(11))): x.no('chunk %r' % d[:9], 'append', **L, offset=0, data=d)
    ok(x.q('append', **L, offset=0, data='AQ==') == '1', 'append'); x.no('wrong size', 'verify', **L, offset=2, sha=sha(b'\1')); ok(x.q('verify', **L, offset=1, sha=sha(b'\1')) == 'ok', 'verify'); x.no('after verify', 'append', **L, offset=1, data='Ag=='); ok(x.q('release', **L) == 'ok', 'release')
    g2 = T(x.q('acquire', id=ID, owner=2, create=False, most=10)); ok(g2[0] != g[0] and g2[1:] == ['1', sha(b'\1')], 'taken over'); x.no('old word', 'release', **L); ok(x.q('gone', owner=2) == 'ok', 'page gone'); ok(x.q('quiet', id=ID) == 'ok', 'free'); x.no('create over bytes', 'acquire', id=ID, owner=1, create=True, most=10); x.no('too long already', 'acquire', id=ID, owner=1, create=False, most=0)
    g = T(x.q('acquire', id=ID, owner=1, create=False, most=10)); L['lease'] = g[0]; x.no('wrong hash', 'verify', **L, offset=1, sha=sha(b'')); x.no('failed for good', 'append', **L, offset=1, data='AQ=='); x.q('gone', owner=1)
    ok(x.q('forget', id=ID) == 'ok' and not os.path.exists(I + '/%s.zip' % ID), 'forgotten'); x.put('gift-incoming/.recovery-%s.tmp' % ID, b'1'); x.no('something is there', 'acquire', id=ID, owner=1, create=True, most=10); os.remove(I + '/.recovery-%s.tmp' % ID)
    t = x.put('target', b'\7'); os.symlink(t, I + '/%s.zip' % ID); x.no('link', 'acquire', id=ID, owner=1, create=False, most=10); x.no('link', 'acquire', id=ID, owner=1, create=True, most=10); x.no('link', 'forget', id=ID); os.remove(I + '/%s.zip' % ID); os.link(t, I + '/%s.zip' % ID); x.no('second name', 'acquire', id=ID, owner=1, create=False, most=10); x.no('second name', 'forget', id=ID); os.remove(I + '/%s.zip' % ID); ok(open(t, 'rb').read() == b'\7', 'target untouched')
    g = T(x.q('acquire', id=ID, owner=1, create=True, most=10)); L['lease'] = g[0]; os.remove(I + '/%s.zip' % ID); os.symlink(t, I + '/%s.zip' % ID); x.no('swapped for a link', 'append', **L, offset=0, data='AQ=='); x.q('release', **L); ok(open(t, 'rb').read() == b'\7', 'target untouched'); os.remove(I + '/%s.zip' % ID)
    for i in range(16): ok(' ' in x.q('acquire', id='gift_number_%06d' % i, owner=3, create=True, most=5), 'lease %d' % i)
    x.no('seventeen', 'acquire', id='gift_number_999999', owner=3, create=True, most=5); x.q('gone', owner=3); ok(x.q('sync', path=I) == 'ok', 'sync'); x.no('sync file', 'sync', path=t); os.symlink(I, x.dir + '/l'); x.no('sync link', 'sync', path=x.dir + '/l')
    p = '{"version":1,"title":"Gift"}'.encode(); D = x.put('d/metadata.json', p); A = [asset('metadata.json', p)]; ok(x.q('about', path=x.dir + '/d', assets=A) == p.decode(), 'about'); open(D, 'wb').write(bytes(len(p))); x.no('about changed', 'about', path=x.dir + '/d', assets=A); open(D, 'wb').write(b'\xc3('); x.no('not text', 'about', path=x.dir + '/d', assets=[asset('metadata.json', b'\xc3(')]); os.remove(D); os.symlink(x.put('private', p), D); x.no('about link', 'about', path=x.dir + '/d', assets=A)
# Recovery records.
def claim(nonce, prev=None, **k): c = dict({'room': 'room____________', 'role': 'recipient', 'nonce': nonce, 'expiresAt': 2000000000}, **k); c.update({'previousNonce': prev} if prev else {}); return {'payload': json.dumps(c), 'signature': 'a' * 64}
def st(**k): return dict({'version': 1, 'broker': 'https://gifts.example', 'token': 't' * 40, 'signingKey': 'A' * 43, 'archive': {'giftId': ID, 'room': 'room____________', 'size': 10, 'sha256': 'b' * 64, 'expiresAt': 2000000000}, 'current': claim('current_________')}, **k)
nxt = lambda n: st(pending={'generation': 0, 'successor': claim(n, 'current_________')}); J = json.dumps
with Box() as x:
    I = x.dir + '/gift-incoming'; x.put('gift-incoming/%s.zip' % ID, b'prefix'); a, b = J(st()), J(nxt('successor_______')); ok(x.q('load', id=ID) == 'none', 'none'); ok(x.q('swap', id=ID, data=a) == 'true', 'first'); ok(x.q('swap', id=ID, data=b) == 'false', 'not over it'); x.put('gift-incoming/.recovery-%s.tmp' % ID, b'interrupted'); ok(x.q('load', id=ID) == a, 'reload'); ok(x.q('swap', id=ID, before=a, data=b) == 'true' and x.q('load', id=ID) == b and x.q('swap', id=ID, before=a, data=b) == 'false', 'next'); ok(x.q('swap', id=ID, before=J(dict(reversed(list(json.loads(b).items())))), data=b) == 'true', 'order does not matter')
    ok(x.q('swap', id=ID, before=b, data=a) == 'true', 'back'); S = lambda **k: json.loads(J(st(**k)))
    def ar(**k): s = S(); s['archive'].update(k); return s
    for why, v in {'broker': S(broker='https://another.example'), 'http': S(broker='http://gifts.example'), 'path': S(broker='https://gifts.example/x'), 'user': S(broker='https://u@gifts.example'), 'port': S(broker='https://gifts.example:99999'), 'token': S(token='short'), 'key': S(signingKey='A' * 42 + 'B'), 'secret added': S(recoverySecret='A' * 43), 'version': S(version=2), 'extra': S(more=1), 'gift': ar(giftId='another_gift____'), 'size': ar(size=0), 'size half': ar(size=1.5), 'size text': ar(size='10'), 'huge': ar(size=MAX + 1), 'role': S(current=claim('current_________', role='sender')), 'room': S(current=claim('current_________', room='other___________')), 'expiry': S(current=claim('current_________', expiresAt=1)), 'signature': S(current=dict(claim('current_________'), signature='A' * 64)), 'pending same': nxt('current_________'), 'pending stranger': st(pending={'generation': 0, 'successor': claim('successor_______', 'other___________')}), 'pending bare': st(pending={'generation': 0, 'successor': claim('successor_______')}), 'long': S(token='t' * 20000)}.items(): x.no(why, 'swap', id=ID, before=a, data=J(v))
    for t in ('', '{', '[]', 'null', '"x"', a + 'x', '[' * 500, a.replace('"version": 1', '"version": 1, "version": 1')): x.no('not a record %r' % t[:12], 'swap', id=ID, before=a, data=t)
    ok(x.q('load', id=ID) == a, 'untouched by all of that'); f = I + '/.recovery-%s' % ID; os.path.exists(f + '.tmp') and os.remove(f + '.tmp'); os.link(I + '/%s.zip' % ID, f + '.tmp'); x.no('second name', 'swap', id=ID, before=a, data=b); os.remove(f + '.tmp'); ok(open(I + '/%s.zip' % ID, 'rb').read() == b'prefix' and x.q('load', id=ID) == a, 'archive not emptied'); os.symlink(I + '/%s.zip' % ID, f + '.tmp'); x.no('link', 'swap', id=ID, before=a, data=b); os.remove(f + '.tmp')
    open(f + '.json', 'w').write('{'); x.no('corrupt', 'load', id=ID); x.no('corrupt is not replaced', 'swap', id=ID, data=a); ok(open(f + '.json').read() == '{', 'kept'); os.remove(f + '.json'); os.symlink(I + '/%s.zip' % ID, f + '.json'); x.no('linked record', 'load', id=ID); os.remove(f + '.json'); x.no('path', 'load', id='../' + ID)
    good = J(st()); x.q('swap', id=ID, data=good); survived = 0
    for i in range(400):
        b = bytearray(good.encode()); [b.__setitem__(rnd.randrange(len(b)), rnd.randrange(32, 127)) for _ in range(rnd.randint(1, 3))]; open(f + '.json', 'wb').write(b); r = x.q('load', id=ID); survived += not r.startswith('refused')
    ok(True, 'random records'); print('random records: 400, %d still of the right form' % survived)
print('boxes: %d checks passed, seed %d' % (passed, SEED))
