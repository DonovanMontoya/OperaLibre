#!/bin/bash
# go.sh SCRATCH [CASES] GROUP...: builds the probe and compares the groups, two at a time. Run through light.sh.
here=$(cd "$(dirname "$0")" && pwd); cd "$here" || exit 1; s=$1 n=$2; shift 2
blood build ruleprobe.main -o "$s/ruleprobe" > "$s/build.log" 2>&1 || { cat "$s/build.log"; exit 1; }
export SRC=${SRC:-$(cd "$(dirname "$0")/../web/src" && pwd)} STUB_API=1
printf '%s\n' "$@" | xargs -P 2 -I{} sh -c "timeout 300 node --no-warnings --experimental-strip-types --import ./ts_hooks.mjs verify_rules.mjs $s/ruleprobe $s/calls.jsonl $n {} > $s/group{}.log 2>&1; cat $s/group{}.log"
