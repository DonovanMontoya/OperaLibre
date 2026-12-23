"""look.py OUT APK...   starts each app afresh and shows what it looks like."""
import sys, time, os; sys.path.insert(0, os.path.dirname(__file__)); from phone import *
out = sys.argv[1]; os.makedirs(out, exist_ok=True)
print(sh('getprop ro.product.cpu.abilist').strip())
for apk in sys.argv[2:]:
    name = os.path.basename(apk)[:-4]; adb('uninstall', APP, check=False); print('==', name, install(apk).strip()); adb('logcat', '-c'); print(start())
    time.sleep(4); shot('%s/%s.png' % (out, name)); open('%s/%s.log' % (out, name), 'w').write(log())
    try:
        p = Page(8); print(p.js('({title:document.title,url:location.href,plugins:Capacitor.PluginHeaders.length,classes:document.documentElement.className,insets:document.documentElement.style.cssText,text:document.body.innerText.slice(0,300)})')); print(p.plugin('App', 'getInfo'), p.plugin('AppIcon', 'current'))
    except Exception as e: print('page:', e)
    print('\n'.join(l for l in log().splitlines() if 'operalibre' in l.lower() or 'AndroidRuntime' in l or 'UnsatisfiedLink' in l or 'F/libc' in l or 'F/DEBUG' in l)[:3500])
