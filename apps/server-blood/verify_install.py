"""The installer, compared with script/install.sh: both get the same made-up release, computer and answers, and have to leave the
same files, settings and words. A small stand-in on 127.0.0.1 has the release; the script reaches it through a made-up `curl`.
Nothing of this computer is changed: every run has a home folder of its own, sees no Libation and finds no `sudo` but a made-up one.
Usage: python3 verify_install.py INSTALLER SCRATCH_DIR [CASES=120] [SEED]"""
import base64, collections, difflib, hashlib, http.server, itertools, json, os, pathlib, pty, random, re, select, shutil, signal, subprocess, sys, tarfile, threading, time
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
# In a network of its own, where nothing else answers: without settings a server is looked for at the usual port.
if "OWN_NETWORK" not in os.environ: os.execvpe("unshare", ["unshare", "-rn", "sh", "-c", 'ip link set lo up; exec "$@"', "sh", sys.executable, *sys.argv], {**os.environ, "OWN_NETWORK": "1"})
new, work = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve(); CASES = int((sys.argv + ["", "120"])[3] or 120) if len(sys.argv) > 3 else 120; SEED = int(sys.argv[4]) if len(sys.argv) > 4 else random.randrange(10**6)
root = pathlib.Path(__file__).resolve().parents[2]; work.mkdir(parents=True); R = random.Random(SEED); bad = 0; print(f"seed {SEED}, {CASES} cases", flush=True)
MACHINE = "arm64" if os.uname().machine in ("aarch64", "arm64") else "x64"; HERE = f"linux-{MACHINE}"
def check(name, ok, note=""):
    global bad; bad += not ok; print("ok  " if ok else "FAIL", name, "" if ok else str(note)[:3000], flush=True)


# The release.
def key(n): return Ed25519PrivateKey.from_private_bytes(bytes([n]) * 32)
def public(k): return k.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
KEY, STRANGER = key(11), key(99); PUB = base64.b64encode(public(KEY)).decode()
def signed(payload, k):
    text = json.dumps(payload, indent=2, ensure_ascii=False) + "\n"; sig = k.sign(b"operalibre-signed-v1\nmanifest\n" + text.encode())
    return json.dumps({"payload": text, "signatures": [{"keyid": hashlib.sha256(public(k)).hexdigest()[:16], "sig": base64.b64encode(sig).decode()}], "roots": []}, indent=2, ensure_ascii=False) + "\n"


# It answers when asked how it is, in the way of the port in its settings, and leaves the page it started with to be looked at.
SERVER = '''#!/usr/bin/env python3
import http.server, pathlib, re, sys
here = pathlib.Path(__file__).parent; text = (here / "server.config").read_text(errors="replace")
port = [int(m) for m in re.findall(r"(?mi)^\\s*port\\s*=\\s*(\\d+)", text)][-1]
class Page(http.server.BaseHTTPRequestHandler):
    def log_message(s, *a): pass
    def do_GET(s): s.send_response(200 if s.path == "/api/health" else 404); s.send_header("Content-Length", "0"); s.end_headers()
http.server.HTTPServer(("127.0.0.1", port), Page).serve_forever()
'''
OPEN = '''#!/bin/sh
cd "$(dirname "$0")"; mkdir -p data; [ ! -f deaf ] || exit 1
nohup ./operalibre-server >/dev/null 2>&1 </dev/null & echo $! > data/operalibre-server.pid
'''
STOP = '''#!/bin/sh
cd "$(dirname "$0")"; [ -f data/operalibre-server.pid ] || exit 0
kill "$(cat data/operalibre-server.pid)"; rm data/operalibre-server.pid
'''
files = work / "release"; files.mkdir()
def make_package(version, name=None, leave=(), modes={}, many=0):
    top = f"operalibre-{version}-combined-{HERE}"; at = work / "make" / top; shutil.rmtree(at.parent, ignore_errors=True); at.mkdir(parents=True)
    def put(p, text, mode=0o644): f = at / p; f.parent.mkdir(parents=True, exist_ok=True); f.write_text(text); f.chmod(mode)
    put("operalibre-server", SERVER + f"# {version}\n", 0o755); put("operalibre-updater", "#!/bin/sh\n", 0o755); put("operalibre-service", "#!/bin/sh\n", 0o755)
    put("open-operalibre", OPEN, 0o755); put("stop-operalibre", STOP, 0o755); put("start.sh", "#!/bin/sh\n", 0o755); put("web/index.html", f"<p>{version}"); put("web/assets/app.js", "1")
    put("VERSION.txt", version + "\n"); put("server.config", (root / "release/combined.config").read_text()); put("START-HERE.txt", "hello\n"); put("audiobooks/PUT_AUDIOBOOKS_HERE.txt", "here\n"); (at / "data").mkdir(); put(".hidden", "x"); put("systemd/a.service", "x")
    for i in range(many): put(f"web/assets/{i % 30}/{i}.js", "1")
    for p in leave: shutil.rmtree(at / p) if (at / p).is_dir() else (at / p).unlink()
    for p in (at, *at.rglob("*")): p.is_dir() and p.chmod(0o755)  # As in a release, whatever new folders get here.
    for p, mode in modes.items(): (at / p).chmod(mode)
    out = files / "download" / version; out.mkdir(parents=True, exist_ok=True); subprocess.run(["tar", "--owner=0", "--group=0", "-czf", out / f"{top}.tar.gz", "-C", at.parent, top], check=True); return top
class Page(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(s, *a): pass
    def do_GET(s):
        f = files / s.path[1:]; data = f.read_bytes() if f.is_file() else b""; asked[s.path] += 1
        s.send_response(200 if f.is_file() else 404); s.send_header("Content-Length", str(len(data))); s.end_headers()
        if slow and s.path.endswith(".tar.gz"):
            step = len(data) // 40 + 1
            try:
                for i in range(0, len(data), step): s.wfile.write(data[i:i + step]); s.wfile.flush(); time.sleep(.01)
            except OSError: pass  # The program was ended.
        else: s.wfile.write(data)
slow = []; asked = collections.Counter(); web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Page); threading.Thread(target=web.serve_forever, daemon=True).start(); AT = f"http://127.0.0.1:{web.server_address[1]}/"
def offer(version, k=KEY, says=None, spoil=False, platform=HERE, latest=False, leave=(), modes={}, many=0):
    top = make_package(version, leave=leave, modes=modes, many=many); f = files / "download" / version / f"{top}.tar.gz"; data = f.read_bytes()
    entry = {"component": "server", "platform": platform, "version": version, "url": f"{AT}download/{version}/{f.name}", "sha256": hashlib.sha256(data).hexdigest(), "size": len(data), "format": "tar.gz", "root": top}
    if platform != HERE: entry["url"] = entry["url"].replace(HERE, platform)
    other = {**entry, "platform": "macos-arm64", "url": entry["url"].replace(HERE, "macos-arm64")}
    payload = {"type": "manifest", "schema": 1, "version": says or version, "published": "2026-01-01T00:00:00.000Z", "releaseUrl": "https://example.com/r", "notes": "It's \"new\" — \\ é\n", "bridges": [], "packages": [other, entry]}
    (f.parent / "operalibre-manifest-v1.json").write_text(signed(payload, k)); (f.parent / "SHA256SUMS.txt").write_text(f"{'0' * 64}  other.tar.gz\n{hashlib.sha256(data).hexdigest()}  {f.name}\n")
    if spoil: f.write_bytes(data[:-9] + bytes([data[-9] ^ 1]) + data[-8:])
    if latest: (files / "latest.json").write_text(json.dumps({"url": "x", "tag_name": version, "name": "n"})); shutil.copytree(f.parent, files / "latest/download", dirs_exist_ok=True)
offer("2.0.0", latest=True); offer("1.0.0"); offer("3.0.0-nightly.20261201.4", modes={"web": 0o750, "web/assets": 0o700, "systemd": 0o775, "audiobooks": 0o711}); offer("4.0.1", k=STRANGER); offer("4.0.2", says="4.0.9"); offer("4.0.3", spoil=True); offer("4.0.4", platform="linux-riscv"); offer("5.0.0", many=3000)


# Libation: a `.deb` with the program, and one that is damaged.
def make_deb(out, whole=True, data="data.tar.xz", pack="-cJf"):
    at = work / "make/deb"; shutil.rmtree(at, ignore_errors=True); cli = at / "usr/lib/libation/LibationCli"; cli.parent.mkdir(parents=True); cli.write_text("#!/bin/sh\n"); cli.chmod(0o755); (at / "usr/share").mkdir()
    subprocess.run(["tar", pack, work / "make/data.tar.xz", "-C", at, "."], check=True); parts = [("debian-binary", b"2.0\n"), ("control.tar.xz", b"odd"), (data, (work / "make/data.tar.xz").read_bytes())]
    out.write_bytes(b"!<arch>\n" + b"".join(f"{n:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(d):<10}`\n".encode() + d + b"\n" * (len(d) % 2) for n, d in parts if whole or n != data))
def offer_libation(state):
    name = f"Libation.13.1.0-linux-chardonnay-{'arm64' if MACHINE == 'arm64' else 'amd64'}.deb"; f = files / "libation" / name; f.parent.mkdir(exist_ok=True); make_deb(f, state != "damaged"); data = f.read_bytes()
    asset = {"name": name, "size": len(data), "browser_download_url": f"{AT}libation/{name}", "digest": "sha256:" + hashlib.sha256(data).hexdigest()}
    (files / "libation.json").unlink(missing_ok=True)
    if state != "gone": (files / "libation.json").write_text(json.dumps({"tag_name": "v13.1.0", "assets": [] if state == "none" else [asset]}, indent=1))
    if state in ("missing", "none"): f.unlink()


# The computer: only these programs, and some that are made up.
TOOLS = "sh env awk basename cat chmod cp cut dirname grep head id kill ls mkdir mktemp mv nohup openssl ps python3 rm rmdir sed sha256sum sleep tail tar touch tr uname wc xz gzip printf".split()
CURL = f'''#!/bin/sh
out= url= all="$*"
while [ $# -gt 0 ]; do case $1 in -o) out=$2; shift 2 ;; --retry|--max-time) shift 2 ;; -*) shift ;; *) url=$1; shift ;; esac; done
case $url in
  http://127.0.0.1:*/api/health) exec {shutil.which("curl")} $all ;;
  https://api.github.com/repos/DonovanMontoya/OperaLibre/releases/latest) f=latest.json ;;
  https://api.github.com/repos/rmcrackan/Libation/releases/latest) f=libation.json ;;
  https://github.com/rmcrackan/Libation/releases/download/v13.1.0/*) f=libation/${{url##*/}} ;;
  https://github.com/DonovanMontoya/OperaLibre/releases/download/*) f=download/${{url#*/releases/download/}} ;;
  *) echo "unexpected: $url" >&2; exit 9 ;;
esac
[ -f "{files}/$f" ] || exit 22
if [ -n "$out" ]; then cp "{files}/$f" "$out"; else cat "{files}/$f"; fi
'''
old = work / "install.sh"; text = (root / "script/install.sh").read_text(); keys = re.search(r'^MANIFEST_KEYS="[^"]*"', text, re.M)[0]
old.write_text(text.replace(keys, 'MANIFEST_KEYS="' + base64.b64encode(bytes.fromhex("302a300506032b6570032100") + public(KEY)).decode() + '"'))
def computer(at, c):
    b = at / "bin"; b.mkdir(parents=True)
    for t in TOOLS + ["dpkg-deb"] * c["dpkg"] + ["ar"] * c["ar"]:
        if shutil.which(t): (b / t).symlink_to(shutil.which(t))
    def program(n, text): (b / n).write_text(text); (b / n).chmod(0o755)
    program("curl", CURL); note = f'echo "{{}} $*" >> "{at}/asked"\n'
    program("ldconfig", f'#!/bin/sh\n[ ! -f "{at}/icu" ] || echo "	libicuuc.so.74 (libc6,x86-64) => /x"\n')
    if c["icu"] == "ldconfig": (at / "icu").touch()
    if c["manager"]:
        program(c["manager"], "#!/bin/sh\n" + note.format(c["manager"]) + (f'case "$*" in update) ;; *) touch "{at}/icu" ;; esac\n' if c["installs"] == "well" else "exit 1\n" if c["installs"] == "fails" else ""))
        if c["manager"] == "apt-get" and c["cache"]: program("apt-cache", "#!/bin/sh\nprintf '  Depends: libicu74\\n  Suggests: x\\n'\n")
    if c["sudo"]: program("sudo", "#!/bin/sh\n" + note.format("sudo") + 'exec "$@"\n')


# A room where this computer's own Libation and ICU are out of sight. In it a run is an ordinary user, or root when asked.
LIBS = next((p for p in map(pathlib.Path, ("/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu")) if p.exists()), None); ICU = sorted(LIBS.glob("libicuuc.so*")) if LIBS else []
ROOM = '''set -e; inner=$PATH; PATH=/usr/bin:/bin:/usr/sbin:/sbin
for d in /usr/lib/libation /opt/Libation; do [ ! -d $d ] || mount -t tmpfs none $d; done
if [ "$1" = hidden ] && [ -n "$2" ]; then mkdir -p "$3/up" "$3/work"; for f in $2; do mknod "$3/up/$f" c 0 0; done; mount -t overlay overlay -o "lowerdir=$4,upperdir=$3/up,workdir=$3/work" "$4"; fi
who=$5; shift 5; umask "$1"; shift; cd "$1"; shift
[ "$who" = root ] || set -- unshare -U --map-user=1000 --map-group=1000 env PATH="$inner" "$@"
[ "$who" = root ] && exec env PATH="$inner" "$@"; exec "$@"'''
def room(at, c, command, here): return [shutil.which("unshare"), "-rm", "/bin/sh", "-c", ROOM, "sh", "hidden" if c["icu"] != "file" else "seen", " ".join(p.name for p in ICU), str(at / "room"), str(LIBS), c["who"], c["umask"], str(here), *command]


def talk(command, env, answers):
    """Runs it with a terminal of its own and answers its questions. What it wrote, and its end."""
    pid, fd = pty.fork()
    if pid == 0:
        null = os.open("/dev/null", os.O_RDONLY); os.dup2(null, 0); os.execvpe(command[0], command, env)
    out, seen, end = b"", 0, time.time() + 120
    try:
        while time.time() < end:
            if select.select([fd], [], [], .5)[0]:
                try: more = os.read(fd, 65536)
                except OSError: break
                if not more: break
                out += more
            m = re.search(rb"([^\n]*)\[([^\]\n]*)\]: $", out[seen:])
            if m:
                seen = len(out); said = answers(m[1].decode())
                os.write(fd, b"\x04" if said is None else said.encode() if said == "\x03" else said.encode() + b"\n")
        return out.decode().replace("\r\n", "\n"), os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
    finally: os.close(fd)


def tree(at):
    out, d = {}, at / "home"
    for p in sorted(d.rglob("*")):
        n = str(p.relative_to(d))
        if p.name == "operalibre-server.pid" or "/data/server.log" in f"/{n}": continue
        what = "folder" if p.is_dir() and not p.is_symlink() else os.readlink(p) if p.is_symlink() else plain(p.read_bytes().decode("utf8", "replace"), at)
        out[n] = (oct(p.lstat().st_mode & 0o777), what)
    return out


# What stands in a folder before the installer comes.
def before(c, home):
    d = home / c["place"]; k = c["there"]
    if k == "nothing": return
    d.mkdir(parents=True)
    if k == "empty": return
    if k == "strange": (d / "letter").write_text("x"); return
    def put(p, text, mode=0o644): f = d / p; f.parent.mkdir(parents=True, exist_ok=True); f.write_text(text); f.chmod(mode)
    put("operalibre-server", SERVER, 0o755); put("data/operalibre.db", "db"); put("audiobooks/a.mp3", "a"); put("mine.txt", "mine"); put("START-HERE.txt", "old")
    if c["said"] is not None: put("VERSION.txt", c["said"])
    config = (root / "release/combined.config").read_text() if c["config"] else "# mine\n"
    for line in c["lines"]: config += line + "\n"
    config = re.sub(r"(?m)^port = 4920$", "", config); config += f"port = {c['port']}\n"
    if not c["newline"]: config = config[:-1]
    if c["no config"]: pass
    else: put("server.config", config, c["mode"])
    if k == "combined": put("web/index.html", "old"); put("web/gone.js", "old"); put("open-operalibre", OPEN, 0o755); put("stop-operalibre", STOP if c["stops"] else "#!/bin/sh\n", 0o755)
    if k == "web": put("web/index.html", "old")
    if k == "server": put("start-operalibre.sh", OPEN, 0o755); put("stop-operalibre.sh", STOP, 0o755)
    if k == "start.sh": put("start.sh", "#!/bin/sh\n", 0o755); put("web/index.html", "old")
    if c["runs"] and not c["no config"]: subprocess.run(["sh", "-c", OPEN.split("\n", 1)[1].replace('"$(dirname "$0")"', '"$0"').replace("&1 </dev/null", "&1 </dev/null"), str(d)], check=True, cwd=d); time.sleep(.3)


ports = iter(range(21000 + os.getpid() % 5000 * 4, 65000))
def case(n):
    pick = lambda *a: R.choice(a); chance = lambda p: R.random() < p
    there = pick("nothing", "nothing", "nothing", "empty", "strange", "combined", "combined", "server", "web", "start.sh"); place = pick("OperaLibre", "OperaLibre", "a b/It's $x `y`", "deep/er")
    c = {"there": there, "place": place, "said": pick("1.0.0\n", "1.0.0\n", "1.0.0\n", None, "", "1.5.0-nightly.20260901.1\n"), "config": chance(.7), "lines": [], "newline": chance(.8), "mode": pick(0o644, 0o644, 0o600), "no config": chance(.05), "runs": chance(.3), "stops": chance(.9), "port": next(ports), "umask": pick("022", "022", "002", "077"),
         "dpkg": chance(.5), "ar": True, "icu": pick("file", "file", "ldconfig", "none"), "manager": pick("apt-get", "apt-get", "dnf", "yum", "apk", "pacman", "zypper", ""), "installs": pick("well", "well", "fails", "nothing"), "cache": chance(.7), "sudo": chance(.8), "who": pick(*["me"] * 9, "root")}
    for line in ("web_dist_dir =", 'Web-Dist-Dir = ""', "web_dist_dir = web", "library_root = /old", "  LIBRARY-ROOT=x", "data_dir = other data", 'data_dir = "/nowhere/x"', "libation_cli_path = /bin/x", "libation_files_dir = lib files", "deployment_mode = proxy", "deployment_mode = local"):
        if chance(.08): c["lines"].append(line)
    args, env = [], {}
    def option(o, variable, value): (env.__setitem__(variable, value) if chance(.25) else args.extend([f"{o}={value}"] if chance(.4) else [o, value]))
    talks = chance(.5); c["here"] = pick(".", "sub")
    if place != "OperaLibre" or chance(.3): option("--dir", "OPERALIBRE_DIR", pick(f"~/{place}", f"HOME/{place}", f"HOME//./{place}/", f"HOME/sub/../{place}") if c["here"] == "sub" else pick(f"~/{place}", place, f"./{place}/."))
    if chance(.3): option("--library", "OPERALIBRE_LIBRARY", pick("~/My Books", "books", "HOME/new/books & more"))
    if chance(.4): option("--mode", "OPERALIBRE_MODE", pick("local", "lan", "lan", "proxy" if chance(.3) else "lan"))
    if chance(.35): option("--version", "OPERALIBRE_VERSION", pick("2.0.0", "1.0.0", "3.0.0-nightly.20261201.4", "4.0.1", "4.0.2", "4.0.3", "4.0.4", "9.9.9"))
    if chance(.25): args.append("--server-only") if chance(.7) else env.__setitem__("OPERALIBRE_SERVER_ONLY", "1")
    if chance(.35): args.append(pick("--libation", "--libation", "--no-libation"))
    if chance(.12): option("--libation-path", "OPERALIBRE_LIBATION_PATH", pick("~/tools/cli", "HOME/tools/cli", "HOME/tools/none"))
    if not talks and chance(.6): args.append(pick("--yes", "-y"))
    if chance(.8) or there in ("nothing", "empty"): args.append("--no-start")
    if chance(.04): args.append(pick("--what", "--dir", "--help", "-h"))
    R.shuffle(args) if chance(.0) else None
    c["libation"] = pick("good", "good", "good", "gone", "none", "missing", "damaged"); c["has libation"] = pick("", "", "", ".local/lib/libation/LibationCli", "installed", "path")
    said = {"Install folder": pick("", "", place, f"~/{place}", None), "Update it": pick("", "y", "n", "YES", "maybe"), "Audiobook folder": pick("", "~/My Books", "x y"), "Choose local or lan": pick("", "lan", "local", "LAN", "proxy") if chance(.4) else pick("", "lan"),
            "does not exist": pick("", "y", "n", "Yes"), "Set up the Audible": pick("", "y", "y", "n"), "Use it?": pick("", "n", "y"), "Download Libation": pick("", "n", "y"), "Path to an installed": pick("", "~/tools/cli", "nothing"), "Install the ICU": pick("", "y", "n"), "Continue as root": pick("y", "y", "", "n")}
    return c, args, env, said if talks else None


def plain(text, at): return text.replace(str(at / "home"), "HOME").replace(str(at), "AT")


# Where the new one is different on purpose. Each is a rule for both texts: what is left has to be the same.
GONE = ["Verifying the download...", "Looking up the newest release..."]
def words(out, at):
    out = plain(out, at)
    out = re.sub(r"(?m)^Downloading (Libation\S+) \(about \d+ MB\)", r"Downloading \1", out); out = re.sub(r"(?m)^Installed Libation .*", "Installed Libation", out)
    # The release says which packages there are, so one that is not there is not asked for.
    out = re.sub(r"(?m)^Downloading Libation\S+\nCould not download Libation v13.*|^Libation does not publish a package for .*", "No Libation", out)
    out = re.sub(r"(?<!\n)Error: ", "\nError: ", out)  # No line end comes after an answer that was none.
    # The new one opens a package itself, so the unpackers have nothing to say.
    return [l for l in out.split("\n") if l not in GONE and not re.match(r"(\x1b\[\d+m)*(tar|xz|gzip|zstd|ar|dpkg-deb):|no entry data\.tar", l)]
SORTS = [("option", r"Unknown option|needs a path|needs a value|needs local|--mode accepts"), ("release", r"no release|not signed by|does not match|different release|is for release|SHA-256|no package for|is not listed|Could not download|could not be looked up|size did not"), ("libation path", "not an executable Libation"),
         ("folder", "already exists and is not"), ("nightly", "Choose Nightly|update this nightly"), ("kind", "holds a combined"), ("mode", "Network access must be"), ("root", "as a regular user"), ("books", "Choose an existing audiobook"), ("running", "still running")]
def reason(out):
    e = [l for l in out if l.startswith("Error: ")]; return next((n for n, p in SORTS if e and re.search(p, e[-1])), e[-1] if e else "")


def compare(n, c, args, env, said, quiet=True):
    offer_libation(c["libation"]); results = []
    for who in ("old", "new"):
        at = work / f"case{n}" / who; home = at / "home"; (home / "sub").mkdir(parents=True); (home / "tools").mkdir(); (home / "tools/cli").write_text("x"); (home / "tools/cli").chmod(0o755)
        computer(at, c); before(c, home); cli = {"": None, "path": at / "bin/libationcli", "installed": home / c["place"] / "libation/usr/lib/libation/LibationCli"}.get(c["has libation"], home / c["has libation"])
        if cli and (c["has libation"] != "installed" or c["there"] not in ("nothing", "empty", "strange")): cli.parent.mkdir(parents=True, exist_ok=True); cli.write_text("#!/bin/sh\n"); cli.chmod(0o755)
        fill = lambda s: s.replace("HOME", str(home)); e = {"PATH": str(at / "bin"), "HOME": str(home), "TMPDIR": str(at), "LANG": "C.UTF-8", **{k: fill(v) for k, v in env.items()}}
        if who == "new": e |= {"OPERALIBRE_TEST_FAULTS": "1", "OPERALIBRE_TEST_UPDATES": AT, "OPERALIBRE_TEST_UPDATE_KEYS": PUB}
        command = room(at, c, [*(["sh", str(old)] if who == "old" else [new]), *map(fill, args)], home / c["here"].replace(".", "") if c["here"] != "." else home); began = time.time()
        questions, first = [], tree(at)
        if said is None: p = subprocess.run(command, env=e, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120, start_new_session=True); out, code = p.stdout + p.stderr, p.returncode
        else:
            def answer(q): questions.append(plain(q, at)); return next((v for k, v in said.items() if k in q), "")
            out, code = talk(command, e, answer)
        took = time.time() - began; (at / 'room/work/work').exists() and (at / 'room/work/work').chmod(0o700)  # The kernel shut it.
        pids = [int(p.read_text()) for p in home.rglob("operalibre-server.pid") if p.read_text().strip().isdigit()]; alive = [p for p in pids if os.path.exists(f"/proc/{p}") and "operalibre-server" in pathlib.Path(f"/proc/{p}/cmdline").read_text()]
        for p in alive: os.kill(p, signal.SIGKILL)
        w = words(out, at); asked_for = (at / "asked").read_text() if (at / "asked").exists() else ""
        results.append({"code": code, "words": w, "why": reason(w), "tree": tree(at), "before": first, "running": len(alive), "questions": questions, "asked": asked_for, "took": took, "left": sorted(p.name for p in at.iterdir() if p.name not in ("bin", "home", "asked", "icu", "room"))})
    a, b = results; wrong = []
    for r in results: times[("old", "new")[r is b]].append(r["took"])
    # A release that is no good is refused before anything is looked at, asked or changed; a spoiled package when it has come.
    early = b["why"] == "release"
    if early and (b["tree"] != b["before"] or b["questions"] not in ([], ["Continue as root anyway? "], a["questions"]) or b["running"] != a["running"] and a["why"] == "release"): wrong.append("a bad release changed something")
    if early and not a["why"] and a["code"] == 0 and "Nothing was changed." not in a["words"]: wrong.append("the script took this release")
    if early and not wrong: reasons["release"] += 1; shutil.rmtree(work / f"case{n}"); return
    if a["code"] != b["code"]: wrong.append(f"end {a['code']} and {b['code']}")
    if a["why"] != b["why"]: wrong.append(f"why: {a['why']!r} and {b['why']!r}")
    reasons[a["why"] or ("done" if a["code"] == 0 else "?")] += 1
    if a["questions"] != b["questions"]: wrong.append(f"questions {a['questions']} and {b['questions']}")
    x, y = ([l for l in r["words"] if not l.startswith("Error: ")] for r in results)
    if x != y: wrong.append("words:\n" + "\n".join(difflib.unified_diff(x, y, lineterm="", n=0)))
    if a["asked"] != b["asked"]: wrong.append(f"asked for {a['asked']!r} and {b['asked']!r}")
    if a["running"] != b["running"]: wrong.append(f"running {a['running']} and {b['running']}")
    if b["left"]: wrong.append(f"left behind: {b['left']}")
    x, y = a["tree"], b["tree"]
    for p in sorted(set(x) | set(y)):
        if x.get(p) != y.get(p) and not on_purpose(c, a, p, x.get(p), y.get(p)): wrong.append(f"{p}:\n   {str(x.get(p))[:300]}\n   {str(y.get(p))[:300]}")
    if wrong: check(f"case {n}: {c['there']} {args} {env} {said and {k: v for k, v in said.items() if any(k in q for q in a['questions'] + b['questions'])}}\n   {c}", False, "\n   ".join(wrong)[:2500])
    else: shutil.rmtree(work / f"case{n}")


def on_purpose(c, a, p, x, y):
    # Who may read the settings stays as it was, and the two scripts are what the system makes of new files.
    if p.endswith("server.config") and x and y and x[1] == y[1] and y[0] in (oct(c["mode"] & ~int(c["umask"], 8)), oct(0o644 & ~int(c["umask"], 8))): return True
    if p.endswith("-operalibre.sh") and p in a["before"] and x and y and x[1] == y[1] and y[0] == oct(0o777 & ~int(c["umask"], 8)): return True
    # Libation is only put in place whole; the script leaves an empty or half one, and removes the one that was there before.
    if "/libation" in p and c["libation"] != "good": return True
    return False


times, reasons = {"old": [], "new": []}, collections.Counter()
for n in range(CASES): compare(n, *case(n))
# The release whose folders have other permissions comes up too seldom above.
def usual(there, **more): return {**case(0)[0], "there": there, "place": "OperaLibre", "said": "1.0.0\n", "config": True, "lines": [], "no config": False, "runs": False, "port": next(ports), "umask": "022", "icu": "file", "manager": "", "who": "me", "has libation": "", **more}
for there, umask in itertools.product(("nothing", "empty", "combined", "server"), ("022", "002", "077")):
    compare(f"-{there}-{umask}", usual(there, said="1.5.0-nightly.20260901.1\n", umask=umask, here=".", libation="good"), ["--version", "3.0.0-nightly.20261201.4", "--yes", "--no-start", "--no-libation"], {}, None)
check(f"{CASES} installations and updates end the same: {dict(reasons)}", bad == 0)


# What only the program promises: an end at any moment leaves the old version or the new one whole, and nothing on the way.
def alone(name, args, there="combined", more={}, inside=False):
    c = usual(there, **more)
    at = work / name; home = at / "home"; home.mkdir(parents=True); computer(at, c); before(c, home); d = home / "OperaLibre"
    if there != "nothing": (d / "operalibre-server").write_text(SERVER + "# 1.0.0\n"); (d / "web/index.html").write_text("<p>1.0.0")
    e = {"PATH": str(at / "bin"), "HOME": str(home), "TMPDIR": str(at), "LANG": "C.UTF-8", "OPERALIBRE_TEST_FAULTS": "1", "OPERALIBRE_TEST_UPDATES": AT, "OPERALIBRE_TEST_UPDATE_KEYS": PUB}
    return at, d, subprocess.Popen(room(at, c, [new, *args], home) if inside else [new, *args], env=e, cwd=home, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True), tree(at)
def whole(d):
    """The version that is there, when all of it is of one."""
    said = {(d / "VERSION.txt").read_text().strip(), (d / "operalibre-server").read_text().rsplit("# ", 1)[1].strip(), (d / "web/index.html").read_text()[3:]}
    return next(iter(said)) if len(said) == 1 and not list(d.glob(".staged*")) and not list(d.glob(".previous*")) else f"mixed: {said} {sorted(p.name for p in d.iterdir())}"
ends = collections.Counter(); slow.append(1)
for n in range(max(12, CASES // 4)):
    fresh = n % 3 == 0; at, d, p, first = alone(f"end{n}", ["--yes", "--no-start", "--no-libation"], "nothing" if fresh else "combined"); time.sleep(R.uniform(0, .75)); p.send_signal(R.choice([signal.SIGINT, signal.SIGTERM])); out = p.communicate(timeout=20)[0]
    is_ = "nothing" if not d.exists() else whole(d) if (d / "VERSION.txt").exists() else "half"
    # Before it listens a signal ends it as any other program.
    fine = p.returncode in (0, 130, -2, -15) and is_ in (("nothing" if fresh else "1.0.0"), "2.0.0") and (is_ == "2.0.0" or tree(at) == first) and (p.returncode or is_ == "2.0.0") and not [q for q in at.iterdir() if q.name not in ("bin", "home")]
    ends[f"{p.returncode} {is_}"] += 1
    if not fine: check(f"ended early {n}", False, (p.returncode, is_, out, sorted(set(tree(at).items()) ^ set(first.items()))[:6]))
    else: shutil.rmtree(at)
# Ended in the middle of unpacking many files, which goes on for a moment.
met = 0; slow.clear()
for n in range(max(12, CASES // 6)):
    at, d, p, first = alone(f"middle{n}", ["--version", "5.0.0", "--yes", "--no-start", "--no-libation"])
    while p.poll() is None and not list(d.glob(".staged-*/new/*/web/assets")): time.sleep(.0005)
    time.sleep(R.uniform(0, .04)); going = p.poll() is None; p.send_signal(R.choice([signal.SIGINT, signal.SIGTERM])); out = p.communicate(timeout=30)[0]; met += going and p.returncode == 130
    if (is_ := whole(d)) not in ("1.0.0", "5.0.0") or is_ == "1.0.0" and tree(at) != first or [q for q in at.iterdir() if q.name not in ("bin", "home")]: check(f"ended while unpacking {n}", False, (p.returncode, is_, out, sorted(set(tree(at).items()) ^ set(first.items()))[:6]))
    else: shutil.rmtree(at)
check(f"an end while unpacking leaves nothing behind, {met} times", met > 5); slow.append(1)
at = work / "asked-end"; home = at / "home"; home.mkdir(parents=True); computer(at, {**case(0)[0], "icu": "file", "manager": ""})
out, code = talk([new, "--no-start"], {"PATH": str(at / "bin"), "HOME": str(home), "OPERALIBRE_TEST_FAULTS": "1", "OPERALIBRE_TEST_UPDATES": AT, "OPERALIBRE_TEST_UPDATE_KEYS": PUB}, lambda q: "\x03"); check("Ctrl-C at a question ends it", code == 130 and not any(home.iterdir()), (code, out))
slow.clear(); check(f"an end at any moment leaves the old or the new: {dict(ends)}", len(ends) > 2)
# A file that cannot be moved: something is mounted on it.
for name in ("operalibre-server", "web", "web/assets", "systemd"):
    at, d, p, first = alone("held-" + name.replace("/", "-"), ["--version"]); p.communicate(); (d / name).mkdir(exist_ok=True) if name in ("systemd", "web/assets") else None; first = tree(at)
    e = {"PATH": str(at / "bin"), "HOME": str(d.parent), "OPERALIBRE_TEST_FAULTS": "1", "OPERALIBRE_TEST_UPDATES": AT, "OPERALIBRE_TEST_UPDATE_KEYS": PUB}
    q = subprocess.run([shutil.which("unshare"), "-rm", "/bin/sh", "-c", '/usr/bin/mount --bind "$1" "$1"; shift; exec "$@"', "sh", d / name, new, "--yes", "--no-start", "--no-libation"], env=e, cwd=d.parent, capture_output=True, text=True)
    last = name == "web/assets"  # Its folder can be moved, but not removed.
    check(f"{name} is held: {'what stays is told' if last else 'all is put back'}", (q.returncode == 0 and "could not be removed and remain in" in q.stdout) if last else q.returncode == 1 and re.search("previous version was restored|Nothing was installed", q.stderr) and tree(at) == first, (q, sorted(set(tree(at).items()) ^ set(first.items()))[:6]))
# Libation comes in packages of more than one make.
for data, pack in (("data.tar.xz", "-cJf"), ("data.tar.gz", "-czf"), ("data.tar.zst", "--zstd"), ("data.tar", "-cf"), ("data.tar.xz/", "-cJf")):
    offer_libation("good"); f = next((files / "libation").glob("*.deb"))
    if pack == "--zstd":
        if not shutil.which("zstd"): print("     zstd is missing: not tried"); continue
        make_deb(f, True, data, "-cf"); raw = subprocess.run(["zstd", "-qc", work / "make/data.tar.xz"], capture_output=True, check=True).stdout; f.write_bytes(b"!<arch>\n" + b"".join(f"{n:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(b):<10}`\n".encode() + b + b"\n" * (len(b) % 2) for n, b in (("debian-binary", b"2.0\n"), (data, raw))))
    else: make_deb(f, True, data, pack)
    about = json.loads((files / "libation.json").read_text()); about["assets"][0] |= {"size": f.stat().st_size, "digest": "sha256:" + hashlib.sha256(f.read_bytes()).hexdigest()}; (files / "libation.json").write_text(json.dumps(about))
    at, d, p, first = alone("deb-" + data.replace("/", "-named"), ["--yes", "--no-start", "--libation"], more={"dpkg": False, "ar": False}, inside=True)
    if (at / "bin/zstd").exists() is False and shutil.which("zstd"): (at / "bin/zstd").symlink_to(shutil.which("zstd"))
    out = p.communicate(timeout=60)[0]; cli = d / "libation/usr/lib/libation/LibationCli"; check(f"Libation from {data}", p.returncode == 0 and cli.exists() and os.access(cli, os.X_OK), out); (at / "room/work/work").exists() and (at / "room/work/work").chmod(0o700)
print(f"     seconds in all: script {sum(times['old']):.1f}, program {sum(times['new']):.1f}")
if not bad: shutil.rmtree(work)
sys.exit(bad > 0)
