#!/bin/bash
# The C compiler as Blood calls it for the web app, with slim/ before and after its optimizer. build.sh puts this file and
# `slim` in one folder. It adds that folder's name to this file: Blood compiles again only when the text of the compiler has changed.
set -e; cc=${SLIM_CC:-clang}; here=$(dirname "$0")
case "$1 ${*: -1}" in "-c "*.ll) ;; *) exec "$cc" "$@" ;; esac
in=${*: -1}; flags=()
while [ $# -gt 1 ]; do case "$1" in -c | --) ;; -o) out=$2; shift ;; -flto=thin) flags+=(-flto=full) ;; *) flags+=("$1") ;; esac; shift; done
t=$(mktemp -d); trap 'rm -r "$t"' EXIT
"$here/slim" before "$in" "$t/a.ll"
"$cc" "${flags[@]}" -S -emit-llvm -o "$t/b.ll" "$t/a.ll"
"$here/slim" after "$t/b.ll" "$t/c.ll"
# It has been through the optimizer. The linker does the rest over the whole program at once, which Blood does not ask for.
"$cc" --target=wasm32-unknown-unknown -Wno-override-module -O2 -Xclang -disable-llvm-passes -flto=full -c -x ir "$t/c.ll" -o "$out"
