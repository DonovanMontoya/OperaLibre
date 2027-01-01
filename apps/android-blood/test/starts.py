"""starts.py APK...   cold starts of each app, until Android shows the window. Memory at the end."""
import sys, os, statistics as st; sys.path.insert(0, os.path.dirname(__file__)); from phone import *
rounds = 4; res = {a: ([], [], []) for a in sys.argv[1:]}
for a in sys.argv[1:]:
    adb('uninstall', APP, check=False); install(a); start(); time.sleep(8)
    for i in range(rounds):
        sh('am force-stop ' + APP); time.sleep(1); r = start(); m = re.search(r'TotalTime: (\d+)', r); print('   ', ' '.join(r.split())[-160:]) if not m else res[a][0].append(int(m.group(1))); time.sleep(1)
    m = sh('dumpsys meminfo ' + APP); res[a][2].append(int(re.search(r'TOTAL PSS:\s+(\d+)', m).group(1)) // 1024)
    s, p, m = res[a]; print('%-28s window %4d ms (%s)   %d MB' % (os.path.basename(a), st.median(s), ' '.join(map(str, s)), m[0]))
