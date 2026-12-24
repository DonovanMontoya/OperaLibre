#!/usr/bin/env python3
"""link_windows.py FOLDER OUT.exe   makes a Windows program of what `blood build --emit ir --target x86_64-pc-windows-msvc` wrote to FOLDER.

Blood 0.0.19 has no release for Windows, so it translates elsewhere and this runs on Windows, with LLVM's clang and lld and the
Windows SDK. The libraries, the stack and the manifest (UTF-8 and long paths) are those Blood links with itself."""
import concurrent.futures, os, pathlib, subprocess, sys, tempfile

folder, out = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve(); work = pathlib.Path(tempfile.mkdtemp(prefix="opl-link-"))
LIBS = "msvcrt ucrt vcruntime legacy_stdio_definitions kernel32 synchronization bcrypt ws2_32".split()
manifest = work / "m.manifest"
manifest.write_text('''<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
</assembly>
''', encoding="utf-8")


def one(f):
    o = work / (f.stem + ".obj")
    subprocess.run(["clang", "-c", "-Os", "--target=x86_64-pc-windows-msvc", "-fms-runtime-lib=dll", "-Wno-override-module", str(f), "-o", str(o)], check=True)
    return str(o)


with concurrent.futures.ThreadPoolExecutor(os.cpu_count()) as pool: objects = list(pool.map(one, sorted(folder.glob("*.ll"))))
assert objects, f"{folder} holds nothing to compile"
rest = work / "objects.rsp"; rest.write_text("\n".join('"' + o.replace("\\", "/") + '"' for o in objects))
subprocess.run(["clang", "--target=x86_64-pc-windows-msvc", "-fms-runtime-lib=dll", "-fuse-ld=lld", f"@{rest}",
                f"-Wl,/Brepro,/STACK:8388608,/NODEFAULTLIB:libcmt,/MANIFEST:EMBED,/MANIFESTINPUT:{manifest}", *(f"-l{n}" for n in LIBS), "-o", str(out)], check=True)
print(f"{out}: {out.stat().st_size:,} bytes from {len(objects)} parts")
