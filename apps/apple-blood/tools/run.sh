#!/bin/bash
# run.sh COMMAND...   one build or test at low priority and, where systemd is, with at most 4 GB of memory.
command -v blood > /dev/null || { echo "Blood has to be on the PATH." >&2; exit 1; }
if command -v systemd-run > /dev/null && systemctl --user is-active -q default.target; then exec systemd-run --user --scope -q -p MemoryMax=4G nice -n 10 "$@"; fi
exec nice -n 10 "$@"
