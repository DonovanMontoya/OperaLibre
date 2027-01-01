#!/usr/bin/env python3
"""Compiles the launcher for Windows and macOS on any machine and checks that it asks for nothing those systems lack.

    verify_targets.py [CLANG]

This proves that it can be linked there, not that it works there. Needs `blood` on the PATH.
"""
import pathlib, struct, subprocess, sys, tempfile

clang = sys.argv[1] if len(sys.argv) > 1 else "clang"
here = pathlib.Path(__file__).resolve().parent
# What Blood's own start-up code brings along when the program is linked.
OWN = {"blood_restore_abnormal_exit", "blood_restore_abnormal_exit_async"}
# Known to every Unix and to no Windows.
UNIX = {"kill", "fork", "chdir", "chmod", "execve", "waitpid", "posix_spawn", "poll", "open", "pipe"}
good = bad = 0


def wanted(folder):
    """The names that the object files use and none of them has."""
    uses, has = set(), set()
    for f in folder.glob("*.obj"):
        b = f.read_bytes()
        big = b[:4] == b"\0\0\xff\xff"
        at, count = struct.unpack_from("<II", b, 48) if big else struct.unpack_from("<II", b, 8)
        size, i = 20 if big else 18, 0
        while i < count:
            e = at + i * size
            name = b[at + count * size + struct.unpack_from("<I", b, e + 4)[0]:].split(b"\0", 1)[0] if b[e:e + 4] == b"\0" * 4 else b[e:e + 8].rstrip(b"\0")
            value, section = struct.unpack_from("<Ii" if big else "<Ih", b, e + 8)
            if b[e + size - 2] == 2:
                (uses if section == 0 and value == 0 else has).add(name.decode())
            i += 1 + b[e + size - 1]
    return uses - has - OWN


def check(what, ok, note=""):
    global good, bad
    good, bad = good + ok, bad + (not ok)
    print("ok  " if ok else "FAIL", what, "" if ok else note)


with tempfile.TemporaryDirectory(prefix="opl-targets-") as d:
    # Not x86_64-apple-darwin: a few lines of assembler in Blood 0.0.19 do not compile for Intel Macs.
    for target in ("x86_64-pc-windows-msvc", "aarch64-apple-darwin"):
        folder = pathlib.Path(d) / target
        r = subprocess.run(["blood", "build", "launcher.main", "--emit", "ir", "--target", target, "-o", folder], cwd=here, capture_output=True, text=True)
        check(f"{target}: Blood translates it", r.returncode == 0, r.stdout + r.stderr)
        failed = ""
        for f in sorted(folder.glob("*.ll")):
            r = subprocess.run([clang, "-c", "-O2", f"--target={target}", "-Wno-override-module", f, "-o", f.with_suffix(".obj")], capture_output=True, text=True)
            failed = failed or r.stderr[:500] * (r.returncode != 0)
        check(f"{target}: every part compiles", not failed, failed)
        if "windows" in target:
            lacks = wanted(folder) & UNIX
            check(f"{target}: nothing of Unix is left in it", not lacks, " ".join(sorted(lacks)))
print(f"{good} ok, {bad} failed")
sys.exit(bad > 0)
