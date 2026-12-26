#!/bin/bash
# record_tests.sh SRC OUT: runs the web app's own tests and writes every call they make to its modules to OUT, one JSON a line.
# Four at a time; light.sh around it still keeps them to two processors.
export here=$(cd "$(dirname "$0")" && pwd) SRC=$1 parts=$(mktemp -d /tmp/opl-calls-XXXX)
one() { RECORD=$parts/$(basename "$1").jsonl timeout 100 node --no-warnings --experimental-strip-types --import "$here/ts_hooks.mjs" "$1" > /dev/null 2>&1 || echo "did not finish cleanly: $1"; }
export -f one
(cd "$SRC/.." && ls test/*.test.ts | grep -vE '/(gift|native|car|releaseScripts|precompress|typeCasts|hookDeps)' | xargs -P 4 -I{} bash -c 'one {}')
cat "$parts"/*.jsonl | sort -u > "$2"; rm -r "$parts"
