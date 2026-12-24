#!/bin/bash
# held_test.sh   a small Blood library with one mistake in it, behind the app's own held.c. Run it through run.sh.
set -e; cd "$(dirname "$0")/../.."; mkdir -p out/refused
blood build phone/test/refused --emit staticlib --emit-header out/refused/blood.h -o out/refused/librefused.a
cc -Wall -Wextra -Iout/refused -Iphone/swift phone/swift/held.c phone/test/held_test.c out/refused/librefused.a -o out/refused/held -lpthread -ldl -lm
out/refused/held
