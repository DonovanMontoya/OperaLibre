#!/bin/bash
# Checks, tests and builds the web app, then compares it with React's build in a browser.
# Usage: [SERVERS=RUST_SERVER,BLOOD_SERVER] ./verify_all.sh REACT_DIST NODE_MODULES CHROMIUM OUT
# SUITES=pattern only compares, with the scripts whose names fit it and the app that OUT has already, so that a run can be
# split into parts. SUITES=none checks, tests and builds, and compares nothing.
set -eo pipefail
cd "$(dirname "$0")"
if [ "${SUITES:-none}" = none ]; then
  blood check
  blood test | tail -n 1
  ./build.sh "$4" "$1"
fi
if [ -f "$1/VERSION.txt" ]; then cmp "$1/VERSION.txt" "$4/VERSION.txt"; else test ! -e "$4/VERSION.txt"; fi
work=$(mktemp -d); trap 'rm -r "$work"' EXIT
bad=0
for f in verify_*.mjs; do
  if [ -n "$SUITES" ] && ! [[ $f =~ $SUITES ]]; then continue; fi
  case $f in
    verify_lib*) continue ;;
    verify_rules.mjs)
      blood build ruleprobe.main -o "$work/ruleprobe"
      export SRC="$PWD/../web/src" STUB_API=1
      args=(--no-warnings --experimental-strip-types --import ./ts_hooks.mjs "$f" "$work/ruleprobe" - 100 1 2 3 4 5 6 7) ;;
    verify_progress_store.mjs) args=("$f" "$2" "$3") ;;
    verify_*_hosts.mjs) args=(--test "$f") ;;
    verify_served.mjs)
      if [ -z "$SERVERS" ]; then echo "$f: left out, SERVERS names no server"; continue; fi
      args=("$f" "$1" "$4" "$2" "$3") ;;
    *) args=("$f" "$1" "$4" "$2" "$3") ;;
  esac
  node "${args[@]}" > "$4.$f.log" 2>&1 || bad=1
  echo "$f: $(tail -n 1 "$4.$f.log")"
done
exit $bad
