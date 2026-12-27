#!/usr/bin/env python3
"""link_blood.py FOLDER OUT [--two-steps] [LIBRARY...]   makes a program for the machine it runs on of what
`blood build --emit ir --target ...` wrote to FOLDER.

Blood 0.0.19 has no compiler for Windows or Intel Macs, so it translates on Linux, and clang does the rest where the
program will run, with the settings in FOLDER's list. Each LIBRARY is linked in as well.

A build for any PC may not use the instruction that multiplies and adds in one step, and asks C's library for every single
number instead. On a processor without it that made the speech recogniser slower than the speech. --two-steps lets such a
build round once more, for one instruction each."""
import concurrent.futures, os, pathlib, platform, re, shlex, subprocess, sys, tempfile

folder, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve(); work = pathlib.Path(tempfile.mkdtemp(prefix="opl-link-"))
WINDOWS, MAC = os.name == "nt", platform.system() == "Darwin"; CC = os.environ.get("CC", "clang")
said = [l.partition(": ") for l in (folder / "MANIFEST.txt").read_text().splitlines()]; of = lambda key: [v for k, _, v in said if k == key]
flags = shlex.split(of("cflags")[0]); own = shlex.split((of("native-cflags") or [""])[0])
target = [f for f in flags if f.startswith("--target=")]
INTEL_MAC = any("=x86_64-apple" in t for t in target)
TWO_STEPS = "--two-steps" in sys.argv and any("=x86_64" in t for t in target) and not any(f.startswith("-march=") for f in flags)
# For Intel Macs LLVM can't write a table that points into another part ("unsupported relocation with subtraction
# expression"), so there the linker makes one part of them all before it compiles them.
WHOLE = ["-flto=full"] if INTEL_MAC else []
MANIFEST = '''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
</assembly>
'''


def one(f, how):
    o = work / (f.stem + ".o")
    if INTEL_MAC and f.suffix == ".ll":
        # Under these names an Intel Mac keeps what they were before 2007, with another layout. Apple's headers ask for these.
        text = re.sub(r"@(stat|lstat|fstat|fstatat)\(", r'@"\1$INODE64"(', f.read_text(encoding="utf-8")); f = work / f.name; f.write_text(text, encoding="utf-8")
    if TWO_STEPS and f.suffix == ".ll" and "@llvm.fma.v8f32" in (text := f.read_text(encoding="utf-8")):
        f = work / f.name; f.write_text(text.replace("@llvm.fma.v8f32", "@llvm.fmuladd.v8f32"), encoding="utf-8")
    subprocess.run([CC, "-c", *how, str(f), "-o", str(o)], check=True)
    return o.as_posix()


parts = [(f, flags + WHOLE) for f in sorted(folder.glob("*.ll"))] + [(folder / s.split(" ")[0], own) for s in of("native-src")]
with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool: objects = list(pool.map(lambda p: one(*p), parts))
assert objects, f"{folder} holds nothing to compile"
rest = work / "objects.rsp"; rest.write_text("\n".join(f'"{o}"' for o in objects))
if WINDOWS:
    # The part of C's library that Windows has not got itself (vcruntime) goes into the program, or it would not start where nobody has
    # installed that. Up to ws2_32 what Blood links with itself; the others are for a LIBRARY written in Rust.
    libs = [f"-l{n}" for n in "libcmt ucrt libvcruntime legacy_stdio_definitions kernel32 synchronization bcrypt ws2_32 advapi32 ntdll userenv dbghelp".split()]
    # Older processors have no command for 16-bit floats, and clang's own library does it for them.
    helpers = pathlib.Path(subprocess.run([CC, *target, "--rtlib=compiler-rt", "-print-libgcc-file-name"], capture_output=True, text=True).stdout.strip() or "none")
    if helpers.is_file(): libs.append(helpers.as_posix())
    manifest = work / "m.manifest"; manifest.write_text(MANIFEST, encoding="utf-8")
    how = ["-fms-runtime-lib=static", "-fuse-ld=lld", f"-Wl,/Brepro,/OPT:REF,/OPT:ICF,/STACK:8388608,/NODEFAULTLIB:libucrt,/NODEFAULTLIB:msvcrt,/NODEFAULTLIB:vcruntime,/MANIFEST:EMBED,/MANIFESTINPUT:{manifest}", *libs]
elif MAC: how = ["-Wl,-dead_strip", "-Wl,-x", *(WHOLE and [*WHOLE, *(f for f in flags if f.startswith(("-O", "-march=")))])]
else: how = ["-Wl,--gc-sections", "-Wl,--strip-debug", "-lgcc_eh", "-lm", "-lpthread", "-ldl"]
subprocess.run([CC, *target, f"@{rest}", *(a for a in sys.argv[3:] if a != "--two-steps"), *how, "-o", str(out)], check=True)
# The machines that build this have it installed, so they would not notice.
if WINDOWS and b"vcruntime140" in out.read_bytes().lower(): sys.exit(f"{out} needs Visual C++'s runtime, which Windows does not bring.")
print(f"{out}: {out.stat().st_size:,} bytes from {len(objects)} parts")
