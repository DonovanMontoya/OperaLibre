"""The container's start program, compared with release/docker-entrypoint.sh in the image both are made for.
Usage: python3 verify_container.py ENTRYPOINT [CASES] [SEED]
Needs Docker and the image debian:trixie-slim. Everything happens in one container without a network, which is gone afterwards."""
import collections, difflib, os, pathlib, random, re, shlex, subprocess, sys, time
new = pathlib.Path(sys.argv[1]).resolve(); CASES = int(sys.argv[2]) if len(sys.argv) > 2 else 150; SEED = int(sys.argv[3]) if len(sys.argv) > 3 else 1
old = pathlib.Path(__file__).resolve().parents[2] / "release/docker-entrypoint.sh"; r = random.Random(SEED); good = bad = 0; T0 = time.time()
IMAGE = os.environ.get("IMAGE", "debian:trixie-slim")
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:2500], flush=True)
def run(script):
    """What a shell in a fresh container says. Bytes that are no text stay apart."""
    x = subprocess.run(["docker", "run", "--rm", "-i", "--network", "none", "--memory", "1g", "-v", f"{new}:/new:ro", "-v", f"{old}:/old:ro", "--entrypoint", "sh", IMAGE], input=script.encode("latin-1"), capture_output=True, timeout=1500)
    if x.returncode: sys.exit(f"the container ended with {x.returncode}: {x.stderr.decode('latin-1')[-2000:]}")
    return x.stdout.decode("latin-1")


# What was there before, as shell lines run in the case's own folder.
DATA = {
    "missing": "", "missing, two deep": "", "empty, of root": "mkdir data", "of the right one": "mkdir data; touch data/db; chown -R @ data; touch data/of-root", "a file": "touch data",
    "of another": "mkdir -p data/covers/deep/er data/empty; touch data/db data/db-wal data/covers/a.jpg data/covers/deep/er/b; chown -R 501:20 data; chown 7:7 data/covers",
    "the right user, another group": "mkdir data; touch data/db; chown -R @ data; chgrp 4321 data",
    "with links out of it": "mkdir data other; touch other/kept; ln -s ../other data/folder; ln -s ../other/kept data/file; ln -s /nowhere data/nothing; mkfifo data/pipe",
    "strange names": "mkdir -p \"data/a b\" 'data/-R' 'data/$x `y`'; touch 'data/a b/\u00e9\u00ff' \"data/$(printf 'new\\nline')\" 'data/*'; mkdir 'data/\u00ff'; touch 'data/\u00ff/in'; chown -R 9:9 data",
    "closed folders": "mkdir -p data/shut/in; touch data/shut/in/x; chmod 0 data/shut/in data/shut; chmod 0 data", "a link": "mkdir real; touch real/db; ln -s real data",
    "many": "mkdir data; cd data; seq -f 'a-rather-long-name-of-a-cover-%05.0f.jpg' 1 3000 | xargs touch; cd ..",
}
LIBRARY = {"missing": "", "empty, of root": "mkdir books", "full, of root": "mkdir books; touch books/a.mp3", "empty, of another": "mkdir books; chown 501:20 books", "a hidden file in it": "mkdir books; touch books/.x", "a file": "touch books", "a link": "mkdir shelf; ln -s shelf books"}
# SigQ counts the signals of a user on the whole computer, so it changes with what else runs.
SEEN = 'id; pwd; env | grep -v "^_=" | sort; for a in "$@"; do echo "<$a>"; done; grep -E "^(Sig[^Q]|Shd|Cap|Groups|Threads|NoNewPrivs)" /proc/self/status; ls -l /proc/self/fd | wc -l; exit 7'
COMMAND = {"a shell": ["sh", "-c", SEEN, "x", "a b", "", "*", "--"], "by its path": ["/bin/sh", "-c", SEEN], "beside it": ["./tool", "1"], "options first": ["env", "-u", "PUID", "id"], "missing": ["no-such-program"], "missing, by its path": ["/no/such"], "not a program": ["./plain"], "a folder": ["/usr"]}
def case():
    c = {"data": r.choice(list(DATA)), "library": r.choice(list(LIBRARY)), "command": r.choice([*["a shell"] * 4, *COMMAND]), "as": r.choice(["root"] * 5 + ["1234:55", "1000:1000"]), "env": {}}
    for n in ("PUID", "PGID"):
        v = r.choice([None, None, "", "1000", "1234", "33", "0", "100999"])
        if v is not None: c["env"][n] = v
    c["env"]["OPERALIBRE_DATA_DIR"] = "/w/case/in/side/data" if "two deep" in c["data"] else r.choice(["/w/case/data", "data"]); c["env"]["OPERALIBRE_LIBRARY"] = r.choice(["/w/case/books", "books"])
    return c
def lines(c, program):
    me = f"{c['env'].get('PUID') or 1000}:{c['env'].get('PGID') or 1000}"
    out = ["rm -rf /w/case; mkdir -p /w/case; cd /w/case; printf '#!/bin/sh\\nid; echo $1\\n' > tool; chmod 755 tool; echo x > plain", DATA[c["data"]].replace("@", me), LIBRARY[c["library"]]]
    start = ["env", "-i", "PATH=/usr/local/bin:/usr/bin:/bin", "HOME=/root", "ODD=\u00ff x", *(f"{k}={v}" for k, v in c["env"].items()), *([] if c["as"] == "root" else ["setpriv", f"--reuid={c['as'].split(':')[0]}", f"--regid={c['as'].split(':')[1]}", "--clear-groups", "--"]), program, *COMMAND[c["command"]]]
    return "\n".join([*out, f"{shlex.join(start)} > /w/out 2> /w/err < /dev/null; echo \"code $?\"", "echo '-- out'; cat /w/out; echo '-- tree'; cd /w; find case -printf '%p %U:%G %m %y %l\\n' | sort; echo '-- err'; cat /w/err; echo '== done'", ""])
cases = [case() for _ in range(CASES)]
said = run("set +e; mkdir /w\n" + "".join(lines(c, p) for c in cases for p in ("/old", "/new"))).split("== done\n")[:-1]
assert len(said) == 2 * CASES, len(said)
seen = collections.Counter()
for n, c in enumerate(cases):
    a, b = (x.split("-- err\n") for x in said[2 * n:2 * n + 2]); code = re.match(r"code (\d+)", a[0])[1]; seen[f"{c['as'].split(':')[0] if c['as'] == 'root' else 'user'} {code}"] += 1
    # Both say why nothing was started, each in its own words.
    if a[0] != b[0] or (code not in ("0", "7")) != bool([x for x in b[1].splitlines() if not x.startswith("operalibre: giving ")]): check(f"case {n}: {c}", False, "\n" + "\n".join(difflib.unified_diff("-- err\n".join(a).splitlines(), "-- err\n".join(b).splitlines(), "the script", "Blood", n=1, lineterm="")))
    if ("operalibre: giving " in a[1]) != ("operalibre: giving " in b[1]): check(f"case {n}: says what it does to the data", False, (a[1], b[1]))
check(f"{CASES} starts are alike: {dict(sorted(seen.items()))}", bad == 0)

# What only one of them does.
x = run(r"""mkdir -p /data /w; for v in nobody 1.5 -1 4294967295 99999999999 ' 7'; do PUID="$v" /new id; echo "code $?"; done; stat -c %u /data
/new; echo "code $?"; /new true; echo "code $?"; ls -d /audiobooks; mkdir /audiobooks; /new true; stat -c %u:%g /data /audiobooks""")
check("a user that is no number is refused, and nothing was given away", re.findall(r"code (\d+)", x) == ["1"] * 7 + ["0"] and x.count("\n0\n") == 1, x); check("the usual folders and the usual owner", x.endswith("1000:1000\n1000:1000\n"), x)
# A start that is interrupted halfway: the folder itself comes last, so the next start does the rest.
x = run(r"""mkdir /data; cd /data; for d in $(seq 60); do mkdir d$d; (cd d$d; seq -f 'cover-%05.0f' 1 500 | xargs touch); done; cd /
/new true & sleep .02; kill -9 $! 2>/dev/null; wait; stat -c 'top %u' /data; find /data ! -user 1000 | wc -l; /new true; stat -c 'top %u' /data; find /data ! -user 1000 | wc -l""").split("\n")
check(f"interrupted with {x[1]} of 30,061 left, the next start finishes", x[2:4] == ["top 1000", "0"] and (x[0] == "top 0") == (x[1] != "0"), x)
x = run(r"""mkdir /data /audiobooks; chown 1000:1000 /data
time_of() { i=0; s=$(date +%s%N); while [ $i -lt 200 ]; do $1 true; i=$((i+1)); done; echo $(( ($(date +%s%N) - s) / 200000 )); }
time_of env; time_of /old; time_of /new; time_of env; time_of /old; time_of /new""").split()
env, script, blood = (min(int(x[i]), int(x[i + 3])) for i in range(3)); print(f"     a start: {script / 1000:.1f} ms with the script, {blood / 1000:.1f} ms in Blood, {env / 1000:.1f} ms with nothing but env; {old.stat().st_size} and {new.stat().st_size} bytes")
print(f"{good} ok, {bad} failed, {time.time() - T0:.0f} s"); sys.exit(bad > 0)
