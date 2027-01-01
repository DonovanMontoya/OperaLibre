#!/bin/bash
# emulator.sh COMMAND...   starts the lab's emulator, runs the command with adb set up for it, and always stops it.
# The emulator needs 2 to 5 GB: keep the command short.
lab=${ANDROID_LAB:-$HOME/Android-Test-Lab}; export lab; source "$lab/env.sh"
# The disk stays for the next start, and stopping cuts Android off. A download job that it had not yet crossed out would start
# there in the next app, which has another number by then and crashes over it. So the app goes first, and has time to be forgotten.
stop() { timeout 20 "$lab/bin/adb" -s emulator-5558 uninstall com.operalibre.mobile >/dev/null 2>&1 && { sleep 12; timeout 20 "$lab/bin/adb" -s emulator-5558 shell sync; }; "$lab/bin/lab" stop >/dev/null; }
trap stop EXIT
# The ports of the last session stay taken for up to a minute.
for try in $(seq 15); do "$lab/bin/lab" start >/dev/null && break; sleep 5; done
adb() { "$lab/bin/adb" -s emulator-5558 "$@"; }; export -f adb
for _ in $(seq 90); do [ "$(timeout 5 "$lab/bin/adb" -s emulator-5558 shell getprop sys.boot_completed 2>/dev/null)" = 1 ] && break; sleep 1; done
echo "started after $SECONDS s"
"$@"
