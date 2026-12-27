#!/usr/bin/env python3
"""card_programs.py [--check]   compiles the programs in recognizer/card for graphics cards and writes them to recognizer/card_programs.c.

Needs glslangValidator and spirv-opt (Debian's glslang-tools and spirv-tools), or GLSLANG and SPIRV_OPT that say where they are.
--check needs neither: it says whether the written file was made of the programs as they are now."""
import hashlib, os, pathlib, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent.parent / "recognizer"
# In the order in which card.blood numbers them: the file, what it begins with, and what is defined for it.
PROGRAMS = {
    "product": ("product", ["start", "put"], []), "product_turned": ("product", ["start", "put"], ["TURNED"]),
    "product_bytes": ("product", ["start", "put"], ["BYTES"]), "product_bytes_turned": ("product", ["start", "put"], ["BYTES", "TURNED"]),
    "one": ("one", ["start", "put"], []), "one_bytes": ("one", ["start", "put"], ["BYTES"]),
    **{n: (n, ["start"], []) for n in ("even", "shares", "attend", "windows", "shrink", "around")},
}


def source(name):
    file, begins, defined = PROGRAMS[name]
    text = "".join((HERE / "card" / f).read_text(encoding="utf-8") for f in [*(f"{b}.glsl" for b in begins), f"{file}.comp"])
    first, rest = text.split("\n", 1)
    return "\n".join([first, *(f"#define {d} 1" for d in defined), rest])


mark = hashlib.sha256("".join(f"{n}\n{source(n)}" for n in PROGRAMS).encode()).hexdigest()
out = HERE / "card_programs.c"
if "--check" in sys.argv:
    if mark not in out.read_text(encoding="utf-8"): sys.exit("recognizer/card_programs.c is older than recognizer/card: run tools/card_programs.py")
    print("card programs: up to date"); sys.exit()

text = [f"// Made by tools/card_programs.py of what is in the folder card. Do not edit.\n// {mark}\n#include <stdint.h>\n"]
with tempfile.TemporaryDirectory() as t:
    for name in PROGRAMS:
        glsl, raw, spv = (pathlib.Path(t) / f"{name}{e}" for e in (".comp", ".raw", ".spv")); glsl.write_text(source(name), encoding="utf-8")
        subprocess.run([os.environ.get("GLSLANG", "glslangValidator"), "-V", "--target-env", "vulkan1.0", "--quiet", str(glsl), "-o", str(raw)], check=True)
        subprocess.run([os.environ.get("SPIRV_OPT", "spirv-opt"), "-O", "--strip-debug", str(raw), "-o", str(spv)], check=True)
        d = spv.read_bytes(); words = [f"0x{int.from_bytes(d[i:i + 4], 'little'):x}" for i in range(0, len(d), 4)]
        text.append(f"static const uint32_t {name}[] = {{\n" + "".join(",".join(words[i:i + 32]) + ",\n" for i in range(0, len(words), 32)) + "};\n")
        print(f"{name}: {len(d):,} bytes")
text.append(f"const uint32_t *const opl_card_programs[] = {{ {', '.join(PROGRAMS)} }};\nconst uint32_t opl_card_program_sizes[] = {{ {', '.join(f'sizeof {n}' for n in PROGRAMS)} }};\nconst uint32_t opl_card_program_count = {len(PROGRAMS)};\n")
out.write_bytes("".join(text).encode())
