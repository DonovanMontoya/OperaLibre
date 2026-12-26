# OperaLibre for Android in Blood

The native part of the Android app: everything around the web app. All that decides, checks, reads, stores or transfers
is Blood, in one library. Java is left only where Android wants a class.

| Folder | What it is |
| --- | --- |
| `downloads/` | The queue, attempts, limits, sources and redirects, resuming, the worker. Knows nothing of Android. |
| `boxes/` | Archives from others: the ZIP check, gifts, leases, recovery records, bought books. Knows nothing of Android. |
| `links/` | Two system calls Blood's library does not have. |
| `app/` | The library Android loads: `java` (calling Android), `bridge` (the page's side of the plugins), `pages` (https://localhost), `window`, `files`, `plugins`, `jobs`, `libro`, `gifts`. |
| `app/java/` | The classes Android needs. Each passes on what it hears. |
| `toolchain/` | What stands in for the NDK. |
| `trial/`, `test/` | The rules as a program for this computer, and the tests. |
| `jni/` | Blood's own `pkg/jni`, copied because Blood lets only a local package read raw memory. |

## Build

    ./build.sh OUT.apk WEB_DIST                 for phones
    ./build.sh OUT.apk WEB_DIST x86_64 debug    for the emulator's own processor, open to a debugger

It needs clang 19 with `ld.lld`, and the SDK, JDK and signing key of a test lab in `$ANDROID_LAB` or
`~/Android-Test-Lab`. The key is for tests: a real update has to be signed as today's app is. No network, NDK, Gradle,
Capacitor or AndroidX.

## Test

    blood build trial.main -o out/trial
    python3 test/verify_downloads.py out/trial SEED
    python3 test/verify_boxes.py out/trial SEED
    test/emulator.sh python3 -u test/same.py TODAY.apk BLOOD.apk

`emulator.sh` starts the lab's emulator and always stops it. Keep a session short: drawing without a
graphics card, it takes 5 GB within a few minutes. Wait 50 seconds after its start: Android then restarts
open apps once. The other tests for it are `carry.py`, `hands.py`, `gift_phone.py`, `libro_phone.py`, `secure.py`,
`lend.py`, `real.py` and `starts.py`; the first line of each says what it needs.

Test builds: `GIFTS=on` for `gift_phone.py`, `ROOT=test-root.pem` for `secure.py`, and both
`LIBRO=https://10.0.2.2:18455 ROOT=test-root.pem` for `libro_phone.py`.

## The stand-in for the NDK

Blood builds a library for `aarch64-linux-android` up to the last step, where it wants the NDK's linker, start files and
libraries. `toolchain/cc-arm64-v8a` answers in the NDK's place: it links with our own `ld.lld` against empty libraries
that only name Android's functions (`names-*.txt`, read from Android 16's own), and adds `support.c`.

`x86_64-linux-android` stops because Blood has no such target: its table of targets holds Android for ARM alone.
`cc-x86_64` therefore takes what Blood makes for ordinary Linux and turns it into an Android library. That is for the
emulator only; the ARM library runs there too, through Android's translator, and is the one the tests use.
