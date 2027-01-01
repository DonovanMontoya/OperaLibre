#!/usr/bin/env python3
"""macho.py FOLDER [NAMES]   reads the Mach-O objects in FOLDER: their size, and what they need that none of them has. NAMES (an app's
roll_names.blood) tells which of those the app asks for itself; the rest is asked for by Blood's own runtime and library."""
import pathlib, struct, sys
need, have, text, data, files = set(), set(), 0, 0, 0
for f in sorted(pathlib.Path(sys.argv[1]).glob("*.o")):
    b = f.read_bytes(); magic, cpu, _, _, count = struct.unpack_from("<5I", b, 0); assert magic == 0xFEEDFACF and cpu == 0x0100000C, f; at = 32; files += 1
    for _ in range(count):
        cmd, size = struct.unpack_from("<2I", b, at)
        if cmd == 0x19:
            for i in range(struct.unpack_from("<I", b, at + 64)[0]):
                s = at + 72 + i * 80; n = struct.unpack_from("<Q", b, s + 40)[0]; seg = b[s + 16:s + 32].rstrip(b"\0")
                if seg == b"__TEXT": text += n
                elif seg == b"__DATA": data += n
        if cmd == 2:
            symoff, nsyms, stroff, _ = struct.unpack_from("<4I", b, at + 8)
            for i in range(nsyms):
                strx, kind, sect, _, value = struct.unpack_from("<IBBHQ", b, symoff + i * 16)
                if kind & 0xE0 or not kind & 1: continue
                name = b[stroff + strx:b.index(b"\0", stroff + strx)].decode(); (have if kind & 0x0E or value else need).add(name)
        at += size
need -= have
mine = pathlib.Path(sys.argv[2]).read_text() if len(sys.argv) > 2 else ""
def asked(n): return n.startswith("_OBJC_CLASS_$_") or any(x + n[1:] + y in mine for x in ("f ", "f") for y in ("\\n", '"'))
print(f"{files} objects, {text:,} bytes of code and constants, {data:,} bytes of data; {len(need)} names needed from outside")
print("gives: " + (" ".join(sorted(n[1:] for n in have if n.startswith("_opera_") or n == "_main")) or "nothing by name"))
if mine: print("asked for by Blood itself: " + " ".join(sorted(n[1:] for n in need if not asked(n))))
