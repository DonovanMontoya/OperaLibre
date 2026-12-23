#!/bin/bash
# Checks, tests and builds the web app, then compares it with React's build in a browser.
# Usage: ./verify_all.sh REACT_DIST NODE_MODULES CHROMIUM OUT
set -e; cd "$(dirname "$0")"; blood check; blood test | tail -1; ./build.sh "$4" "$1"; bad=0
for f in verify_*.mjs; do [ $f = verify_lib.mjs ] || node $f "$1" "$4" "$2" "$3" > "$4.$f.log" 2>&1 || bad=1; [ $f = verify_lib.mjs ] || echo "$f: $(tail -1 "$4.$f.log")"; done
exit $bad
