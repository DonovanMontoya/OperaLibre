#!/bin/bash
# stand-in.sh ABI   makes the empty libraries that name Android's functions, and the few helpers the NDK would bring.
set -e; cd "$(dirname "$0")"; abi=$1; mkdir -p out/$abi; clang=$HOME/.local/opt/blood-clang-19/bin/clang
case $abi in arm64-v8a) t=aarch64-unknown-linux-android28; x=-mno-outline-atomics;; x86_64) t=x86_64-unknown-linux-android28; x=;; *) exit 1;; esac
for lib in c m dl; do
    (echo '.text'; while read -r n; do [ -n "$n" ] && printf '.globl %s\n.type %s,%%function\n%s:\n' $n $n $n; done < names-$lib.txt; echo '.byte 0') > out/$abi/$lib.s
    $clang --target=$t --ld-path=$HOME/.local/opt/blood-clang-19/bin/ld.lld -nostdlib -shared -Wl,-soname,lib$lib.so -o out/$abi/lib$lib.so out/$abi/$lib.s
done
$clang --target=$t $x -Os -fPIC -c support.c -o out/$abi/support.o
$clang --target=$t $x -Os -fPIC -c begin.c -o out/$abi/begin.o
