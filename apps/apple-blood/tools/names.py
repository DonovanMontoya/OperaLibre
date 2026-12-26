#!/usr/bin/env python3
"""names.py APP_FOLDER SWIFT_FOLDER...   lists every name an app asks of Apple.

Reads the declarations in APP_FOLDER and shared/kit, writes APP_FOLDER/roll_names.blood (the list the app itself checks on a
real device) and APP_FOLDER/names.txt (the same for people, with what the Swift sources say of each). With --check it
only says whether both are up to date. After `//` a declaration names its class: `+` before it means the class itself
answers, a number after it the system that brought it, `<Name>` a protocol
whose promise it is.
"""
import pathlib, re, sys
args = [a for a in sys.argv[1:] if a != "--check"]; check = "--check" in sys.argv
app = pathlib.Path(args[0]).resolve(); here = pathlib.Path(__file__).resolve().parents[1]
swift = "\n".join(p.read_text() for d in args[1:] for p in sorted(pathlib.Path(d).rglob("*.swift"))); low = swift.lower()
files = [p for d in (app, here / "shared/kit") for p in sorted(d.glob("*.blood")) if not p.name.endswith(("_tests.blood", "roll_names.blood"))]
LETTER = {"i64": "q", "u64": "q", "i32": "i", "u32": "i", "bool": "B", "u8": "B", "f64": "d", "f32": "f", "Rect": "R", "Point": "P", "Size": "Z", "Span": "S", "Moment": "T", "Insets": "I", "Turn": "A", "": "v"}
def letter(t, name=""):
    t = t.strip().replace("kit.", "")
    if t.startswith(("mut ", "std.ffi.Ptr<")) or name.startswith("mut ") or name in ("sel", "context") or t in ("Obj", "Option<Obj>", "Option<str>"): return "o"
    return LETTER[t]
classes, sends, symbols, methods, protocols, parents, problems = {}, {}, {}, {}, set(), set(), []
def note(d, k, extra): d.setdefault(k, set()).add(extra)
for p in files:
    text = p.read_text()
    for n, line in enumerate(text.split("\n"), 1):
        where = f"{p.relative_to(here)}:{n}"
        for c in re.findall(r'@objc_class\("([^"]+)"\)', line): note(classes, c, "")
        if m := re.search(r'@objc(_super)?\("([^"]+)"\) fn \w+\((.*?)\)(?: -> ([^;]+))?;\s*(?://\s*(.*))?$', line):
            sup, sel, params, ret, about = m.groups()
            if not about: problems.append(f"{where}: {sel} names no class"); continue
            words = about.split(); cls = words[0]; pact = cls.startswith("<"); cls = cls.strip("<>"); own = cls.startswith("+"); since = next((w for w in words[1:] if w[0].isdigit()), ""); unsure = "~" in words[1:]
            ps = [q.strip() for q in params.split(", ")][2 if sup else 1:]; shape = letter(ret or "")
            for q in ps: name, t = q.split(": ", 1); shape += letter(t, name.replace("move ", ""))
            if sel.count(":") != len(ps): problems.append(f"{where}: {sel} takes {sel.count(':')}, not {len(ps)}")
            note(sends, (cls.lstrip("+"), "p" if pact else "+" if own else "m", sel, shape), (since, unsure)); pact or note(classes, cls.lstrip("+"), since)
        elif m := re.search(r'@c_symbol\("([^"]+)"\)', line) or re.search(r'\bfn .* = "([\w$]+)";', line): symbols.setdefault(m[1], (re.search(r'//.*?\b(\d+(?:\.\d+)?)\b', line) or [None, ""])[1] if "//" in line else "")
        for c in re.findall(r'(?:kit\.)?class\("([A-Z]\w+)"\)', line): note(classes, c, "")
        for name in re.findall(r'\btold\("([^"]+)"\)', line): methods[name] = "v@:" + "@" * name.count(":")
        for name, types in re.findall(r'\bm\("([^"]+)", "([^"]+)"\)', line):
            t = re.sub(r"\{CG?R?ect[^}]*\}[^}]*\}\}?", "R", types.replace("@?", "@")); methods[name] = types
    parents |= set(re.findall(r'make_class\("[^"]+", "([^"]+)"', text))
    for block in re.findall(r'make_class\("[^"]+", "[^"]+", \[([^\]]*)\]', text): protocols |= set(re.findall(r'"([^"]+)"', block))
own = {s for s in symbols if s.startswith("opera_")}
for s in own: del symbols[s]
def said(words):  # Whether the Swift sources speak of this under its Swift name.
    return all(w.lower() in low for w in words)
def in_swift(sel):
    first = sel.split(":")[0]; first = re.sub(r"^(set|init[Ww]ith|is)(?=[A-Z])", "", first) or first
    return first.lower() in low or re.split(r"(?=[A-Z])", first)[0].lower() in low and len(re.split(r"(?=[A-Z])", first)[0]) > 3 or (sel == "init" or sel in ("alloc", "new"))
roll, people = [], []
for c in sorted(c for c in classes if not c.startswith("Opera")): since = next((x for x in classes[c] if x), ""); roll.append(f"{'?' if since else ''}c {c}"); people.append(f"class   {c}{' (from ' + since + ')' if since else ''}{'' if c in swift else '   [not named in Swift]'}")
for (c, k, sel, shape), marks in sorted(sends.items()):
    since = next((s for s, _ in marks if s), ""); unsure = any(u for _, u in marks)
    roll.append(f"{'?' if since else ''}{k} {c} {sel} {shape}"); people.append(f"message {k if k == '+' else '-'}[{c} {sel}] {shape}{' (from ' + since + ')' if since else ''}{' NOT CERTAIN' if unsure else ''}{'' if in_swift(sel) else '   [not named in Swift]'}")
for s, since in sorted(symbols.items()): roll.append(f"{'?' if since else ''}f {s}"); people.append(f"symbol  {s}{'' if s in swift else '   [not named in Swift]'}")
for x in sorted(protocols): roll.append(f"P {x}"); people.append(f"protocol {x}{'' if x in swift else '   [not named in Swift]'}")
roll += [f"O {x}" for x in sorted(parents)]
for sel, types in sorted(methods.items()):
    if not sel.startswith("opera"): roll.append(f"d {sel} {types}")
    people.append(f"answers {sel} {types}")
out = '/// Every name this app asks of Apple, for the roll call. Written by tools/names.py; do not change it by hand.\nnamespace ' + re.search(r"^namespace (\S+)", files[0].read_text(), re.M)[1] + '\n\npub const ROLL: str = "' + "\\n".join(roll) + '"\n'
report = f"{len(classes)} classes, {len(sends)} messages, {len(symbols)} C names, {len(protocols)} protocols, {len(methods)} methods of our own\n" + "\n".join(people) + "\n"
for f, new in ((app / "roll_names.blood", out), (app / "names.txt", report)):
    if check and (not f.exists() or f.read_text() != new): problems.append(f"{f} is out of date: run tools/names.py")
    if not check: f.write_text(new)
# Names that outlive the app: each constant in names.blood has to stand in the Swift sources, or in what goes with them.
keep = app / "names.blood"
if keep.exists():
    for name, value in re.findall(r'pub const (\w+): str = "([^"]*)"', keep.read_text()):
        if value not in swift: problems.append(f"{name}: \"{value}\" is not in the Swift sources")
print(report.split("\n")[0]); [print("PROBLEM", p) for p in problems]; sys.exit(bool(problems))
