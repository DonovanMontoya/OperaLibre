#!/bin/bash
# on.sh COMMAND   runs a command on the held emulator, starting it when it is off. Waits at most 110 s; then call it with no command to go on waiting.
cd "$(dirname "$0")/.."; E=/tmp/opl-emu; mkdir -p $E
# As a service of its own, so that it outlives the shell that asked for it.
if ! systemctl --user -q is-active opl-android-emulator; then rm -f $E/ready; systemctl --user reset-failed opl-android-emulator 2>/dev/null; systemd-run --user -q --collect --unit=opl-android-emulator --working-directory="$PWD" --property=RuntimeMaxSec=1800 bash -c "test/emulator.sh test/hold.sh > $E/session.log 2>&1"; fi
[ -n "$1" ] && { rm -f $E/done; echo "$1" > $E/want; }
for i in $(seq 75); do
    [ -f $E/ready ] && [ -f $E/want ] && mv $E/want $E/cmd
    [ -f $E/done ] && { cut -c1-${WIDE:-600} $E/log; exit; }
    sleep 1
done
echo "still at it"; tail -2 $E/session.log
