#!/usr/bin/env python3
"""harm.py LIST   breaks one thing at a time in a copy of this workspace and says whether the tests notice. LIST is a Python file with
PACKAGE, FILE and HARMS = [(what, old, new)]. Run it through run.sh. Each round stops at the first failing test."""
import os, pathlib, runpy, shutil, subprocess, sys, tempfile
here = pathlib.Path(__file__).resolve().parents[1]; plan = runpy.run_path(sys.argv[1]); part = sys.argv[2].split("/") if len(sys.argv) > 2 else ("1", "1")
work = pathlib.Path(tempfile.mkdtemp(prefix="opl-harm-")); shutil.copytree(here, work / "w", ignore=shutil.ignore_patterns("out", ".git", ".blood")); f = work / "w" / plan["FILE"]; clean = f.read_text(); missed = 0
r = subprocess.run(["blood", "test", plan["PACKAGE"]], cwd=work / "w", capture_output=True, text=True)
if r.returncode: sys.exit("The tests fail without any harm:\n" + (r.stdout + r.stderr)[-600:])
for i, (what, old, new) in enumerate(plan["HARMS"]):
    if os.environ.get("ONLY", "") not in what or i % int(part[1]) != int(part[0]) - 1: continue
    assert clean.count(old) == 1, (what, clean.count(old)); f.write_text(clean.replace(old, new))
    r = subprocess.run(["blood", "test", plan["PACKAGE"]], cwd=work / "w", capture_output=True, text=True); out = r.stdout + r.stderr
    built = "refused=0" in out; seen = r.returncode != 0 and built; missed += not seen
    first = next((l for l in out.split("\n") if "fail" in l.lower() and "failed=0" not in l), "")[:130]
    print(("noticed " if seen else "MISSED  " if built else "NO BUILD"), what, "|", first if seen else "" if built else out[-300:])
shutil.rmtree(work); sys.exit(missed > 0)
