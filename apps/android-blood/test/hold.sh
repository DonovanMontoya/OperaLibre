#!/bin/bash
# hold.sh   run by emulator.sh: carries out /tmp/opl-emu/cmd whenever it appears, so that several looks share one start.
# Gives up after three idle minutes, because others wait for the lock.
mkdir -p /tmp/opl-emu; rm -f /tmp/opl-emu/{cmd,stop,done}; touch /tmp/opl-emu/ready; idle=0
adb shell settings put global hide_error_dialogs 1
# Drawn without a graphics card, a full-size screen takes the emulator past its share of memory within minutes.
adb shell "wm size 720x1600; wm density 280"
while [ ! -f /tmp/opl-emu/stop ] && [ $idle -lt 180 ]; do
    if [ -f /tmp/opl-emu/cmd ]; then mv /tmp/opl-emu/cmd /tmp/opl-emu/now; bash /tmp/opl-emu/now > /tmp/opl-emu/log 2>&1; echo "exit $?" >> /tmp/opl-emu/log; touch /tmp/opl-emu/done; idle=0; else sleep 1; idle=$((idle + 1)); fi
done
rm -f /tmp/opl-emu/ready
