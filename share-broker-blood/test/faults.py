"""Would both.mjs notice a mistake? Plants one small fault after another in the broker, builds it, and lists the ones the
comparison takes for no fault. About ten seconds each, two hours in all. Usage: python3 faults.py [NUMBER...]
NUMBER picks some of them again. RUN names a program that every build and comparison goes through, to limit its memory."""
import os, pathlib, re, shutil, subprocess, sys, tempfile
HERE = pathlib.Path(__file__).resolve().parent.parent; WANT = {int(a) for a in sys.argv[1:]}; RUN = os.environ.get("RUN", "").split()
work = pathlib.Path(tempfile.mkdtemp(prefix="faults-")); out = work / "out"; shutil.copytree(HERE / "host", out); shutil.copytree(HERE / "broker", work / "sound"); shutil.copy(HERE / "workspace.blood", work)
OTHER = {" == ": " != ", " != ": " == ", " || ": " && ", " && ": " || ", " < ": " <= ", " > ": " >= ", " <= ": " < ", " >= ": " > ", "true": "false", "false": "true"}
faults = []
for name in ["room", "claims", "front", "links", "reader", "main"]:
    text = (work / f"sound/{name}.blood").read_text(); at = 0
    for number, line in enumerate(text.split("\n"), 1):
        # What stands in a comment, a text or a letter is left alone.
        plain = line
        for part in (r"^\s*//.*", r'"(?:\\.|[^"\\])*"', r"'(?:\\.|[^'\\])'"): plain = re.sub(part, lambda m: "~" * len(m[0]), plain)
        for m in re.finditer(r" (?:==|!=|\|\||&&|<=|>=|<|>) |\b(?:true|false)\b|(?<![\w.x])\d+(?![\w.])", plain):
            faults.append((name, number, line.strip(), m[0], OTHER.get(m[0]) or str(int(m[0]) + 1), at + m.start(), text))
        at += len(line) + 1
print(len(faults), "faults", flush=True); built = missed = 0
try:
    for i, (name, number, line, old, new, a, text) in enumerate(faults):
        if WANT and i not in WANT: continue
        shutil.rmtree(work / "broker", ignore_errors=True); shutil.copytree(work / "sound", work / "broker"); (work / f"broker/{name}.blood").write_text(text[:a] + new + text[a + len(old):])
        if subprocess.run([*RUN, "blood", "build", "broker.broker_room", "--target", "wasm32-unknown-unknown", "--emit", "cdylib", "--opt", "1", "-o", str(out / "broker.wasm")], cwd=work, capture_output=True).returncode: continue
        built += 1
        # One that never ends is noticed too.
        try: same = "all the same" in subprocess.run([*RUN, "node", str(HERE / "test/both.mjs"), str(out), "14000"], capture_output=True, text=True, timeout=120).stdout
        except subprocess.TimeoutExpired: same = False
        if same: missed += 1; print(f"{i}: {name}.blood:{number} {old.strip()} -> {new.strip()} in …{text[max(0, a - 40):a + 40]}…".replace("\n", " "), flush=True)
finally: shutil.rmtree(work)
print(f"{built} built, {built - missed} noticed, {missed} not")
