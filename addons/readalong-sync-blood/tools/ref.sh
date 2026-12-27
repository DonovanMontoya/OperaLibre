#!/bin/bash
# ref.sh ARGS...   runs the installed recognize.mjs (the reference) with a scratch HOME, so it never writes to the real cache.
R=/srv/operalibre-app/addons/readalong-sync
exec env -i HOME="${REF_HOME:-/tmp/opl-speech/home}" PATH=/nonexistent ${TAP_LIB:+LD_PRELOAD="$TAP_LIB"} ${REF_DUMP:+REF_DUMP="$REF_DUMP"} $R/runtime/node $R/recognize.mjs "$@"
