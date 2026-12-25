#!/usr/bin/python3 -I
"""Stands in for Libation in tests: the same commands and output, over a made-up Audible in $FAKE/world.json."""
import json, os, pathlib, sys, time
W = pathlib.Path(os.environ["FAKE"]); world = json.loads((W / "world.json").read_text()); a = sys.argv[1:]; D = W / "shared"
if "--libationFiles" in a: i = a.index("--libationFiles"); D = pathlib.Path(a[i + 1]); del a[i:i + 2]
D.mkdir(parents=True, exist_ok=True); F = D / "fake.json"; db = json.loads(F.read_text()) if F.exists() else {"accounts": [], "owner": {}}
open(W / "calls", "a").write(json.dumps([D.name if D.name == "shared" else "own", *a[:2]]) + "\n")
def save(): t = D / "fake.tmp"; t.write_text(json.dumps(db)); t.replace(F)
def key(x): return f"{x['id']}:{x['locale']}"
if os.environ.get("DOTNET_SYSTEM_GLOBALIZATION_INVARIANT") != "0": sys.exit("no regions")
if world.get("slow"): time.sleep(world["slow"])
c = a[0] if a else ""
if c == "--help": print(world.get("help", "login-external list-accounts scan"))
elif c == "list-accounts":
    if world.get("list_fails"): print("the settings are locked", file=sys.stderr); sys.exit(4)
    for x in db["accounts"]: print(x["id"], x["name"], x["locale"], "Yes" if x["scan"] else "No", "Yes" if x["auth"] else "No", sep="\t")
    print("a line with\ttoo little")
elif c == "scan":
    bad = 0
    for x in db["accounts"]:
        if len(a) > 1 and x["id"].lower() != a[1].lower(): continue
        if not x["auth"]: print(f"{x['id']} needs to sign in"); bad = 1; continue
        for b in world["libraries"].get(key(x), []): db["owner"][b] = [x["id"], x["locale"]]
        print(f"Scanned {key(x)}")
    save(); sys.exit(3 if bad else 0)
elif c == "export":
    if world.get("export_fails"): print("export went wrong"); sys.exit(7)
    out = [{**world["books"][b], "Audible Product Id": b, "Account": o[0], "Locale": o[1]} for b, o in sorted(db["owner"].items())]
    if world.get("old_names"): out = [{{"Account": "AccountId", "Audible Product Id": "AudibleProductId", "Authors": "AuthorNames", "Length In Minutes": "LengthInMinutes", "Is Audible Plus?": "IsAudiblePlus", "Cover Id": "PictureId"}.get(k, k): v for k, v in r.items()} for r in out]
    pathlib.Path(a[a.index("--path") + 1]).write_text(world.get("garbage") or json.dumps(out))
elif c == "liberate":
    b = a[a.index("--id") + 1]; o = dict(x.split("=", 1) for i, x in enumerate(a) if a[i - 1] == "--override"); how = world.get("how", {}).get(b, ""); r = world["books"][b]
    assert "--force" in a and o["MoveMoovToBeginning"] == "true" and os.environ["TMPDIR"] == o["InProgress"] and os.environ["DOTNET_EnableDiagnostics"] == "0"
    print(f"Liberating {b}"); d = pathlib.Path(o["Books"]) / f"{r['Title'].replace('/', '_')} [{b}]"
    if how == "fail": print("network trouble", file=sys.stderr); sys.exit(9)
    if how == "quiet": sys.exit(5)
    if how == "throttled": print("Error: CustomerThrottled"); sys.exit(0)
    if how == "denied": print("Content License Denied for this title"); sys.exit(0)
    if how == "nothing": sys.exit(0)
    d.mkdir(parents=True)
    if how == "link": (d / "x.mp3").symlink_to("/etc/passwd"); sys.exit(0)
    if how == "fifo": os.mkfifo(d / "x"); time.sleep(3)
    if how == "large":
        with open(pathlib.Path(o["InProgress"]) / "big", "wb") as f: f.truncate(3 << 30)
        time.sleep(30)
    if how == "slow": open(W / "started", "w").close(); time.sleep(world.get("wait", 2))
    if how != "untitled": (d / f"{r['Title'].replace('/', '_')} [{b}].metadata.json").write_text(json.dumps({"asin": b, "title": r["Title"], "authors": [{"name": r.get("Authors")}], "series": [{"title": "Saga", "sequence": "2"}]}))
    (d / (f"{r['Title'].replace('/', '_')} [{b}].mp3" if how != "untitled" else "lost.mp3")).write_bytes((W / "tone.mp3").read_bytes())
elif c == "login-external":
    acct, loc = a[a.index("--account") + 1], a[a.index("--locale") + 1]
    if world.get("login") == "silent": time.sleep(60)
    if world.get("login") == "quits": print("no such marketplace"); sys.exit(2)
    print("Open this address:\n"); url = world.get("url", f"https://www.amazon.com/ap/signin?openid.x=1&for={acct}")
    for i in range(0, len(url), 256): print(url[i:i + 256], end="", flush=True); time.sleep(world.get("pause", 0))  # As .NET prints.
    print() if not world.get("unended") else (sys.stdout.flush(), time.sleep(6)); print("Paste URL: ", end="", flush=True); t = sys.stdin.readline().strip(); (W / "typed").write_text(t)
    if "good" not in t: print("\nSign-in was refused\nhttps://amazon.com/secret"); sys.exit(6)
    db["accounts"] = [x for x in db["accounts"] if (x["id"], x["locale"]) != (acct, loc)] + [{"id": acct, "name": acct.split("@")[0], "locale": loc, "scan": True, "auth": True}]; save(); print("\nWelcome")
else: sys.exit(f"unknown {c}")
