#!/bin/bash
# Checks, tests and builds the web app, then compares it with React's build in a browser.
# Usage: ./verify_all.sh REACT_DIST NODE_MODULES CHROMIUM OUT
set -e; cd "$(dirname "$0")"; blood check; blood test | tail -n 1; ./build.sh "$4" "$1"; bad=0
for f in verify_*.mjs; do
  case $f in verify_lib*) continue ;; esac
  node $f "$1" "$4" "$2" "$3" > "$4.$f.log" 2>&1 || bad=1
  echo "$f: $(tail -n 1 "$4.$f.log")"
done
exit $bad
