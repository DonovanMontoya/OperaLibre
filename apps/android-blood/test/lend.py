"""lend.py BLOOD.apk   what the app lends to others when it shares a file, asked through Android's own content addresses: the shared file, and nothing it could be tricked into."""
import sys, os; sys.path.insert(0, os.path.dirname(__file__)); from phone import *
adb('uninstall', APP, check=False); install(sys.argv[1]); start(); time.sleep(4); p = Page(40); n = 0
inside('mkdir -p cache/share; echo shared-words > "cache/share/ä b.txt"; echo secret > files/s.txt; ln -sf ../../files/s.txt cache/share/l.txt; ln -sf ../files cache/f')
get = lambda u: p.js("fetch('/_capacitor_content_/com.operalibre.mobile.fileprovider/%s').then(async r=>[r.status,await r.text(),r.headers.get('content-type')])" % u)
r = get('my_cache_images/share/%C3%A4%20b.txt'); assert r[0] == 200 and r[1] == 'shared-words\n' and r[2] == 'text/plain', r; print('ok the shared file', r)
for u in ('my_cache_images/share/l.txt', 'my_cache_images/f/s.txt', 'my_cache_images/..%2Ffiles/s.txt', 'my_cache_images/%2e%2e%2ffiles%2fs.txt', 'my_cache_images/share/none.txt', 'my_cache_images/', 'files/s.txt', ''): r = get(u); assert 'secret' not in str(r) and r[0] == 404, (u, r); n += 1
for u in ('/data/user/0/%s/shared_prefs/WebViewChromiumPrefs.xml' % APP, '/data/user/0/%s/files/../shared_prefs/WebViewChromiumPrefs.xml' % APP, '/system/etc/hosts', '/data/user/0/%s/files/%%2e%%2e/shared_prefs/WebViewChromiumPrefs.xml' % APP): r = p.js("fetch('/_capacitor_file_%s').then(r=>r.status)" % u); assert r == 404, (u, r); n += 1
print('ok %d tricks refused' % n)
