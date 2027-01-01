"""ends.py TRIP.apk   an app built with TRIP=on: a check of Blood fails once the page shows. The app has to end, with the reason in the system log."""
import sys, os, time; sys.path.insert(0, os.path.dirname(__file__)); from phone import *
adb('uninstall', APP, check=False); install(sys.argv[1]); adb('logcat', '-c'); start(); first = pid(); time.sleep(25)
said = [l for l in log().split('\n') if 'bort message' in l]; now = pid()
print('ended' if first and now != first else 'STILL THERE', first, now, *said[:1], sep=' | '); sys.exit(now == first)
