"""Whether the HTTPS client refuses certificates it should. Local servers, and a test authority it is told to trust.
Usage: python3 verify_https.py WEBPROBE SCRATCH_DIR"""
import atexit, datetime, os, pathlib, socket, subprocess, sys, time
probe, work = sys.argv[1], pathlib.Path(sys.argv[2]); work.mkdir(parents=True); good = bad = 0
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:600], flush=True)
def ssl(*a, i=None): subprocess.run(["openssl", *map(str, a)], cwd=work, check=True, capture_output=True, input=i)
def key(n, kind): ssl(*(("ecparam", "-name", "prime256v1", "-genkey", "-noout") if kind == "ec" else ("genrsa", 2048)), "-out", f"{n}.key") if kind == "ec" else ssl("genrsa", "-out", f"{n}.key", 2048)
def authority(n): key(n, "ec"); ssl("req", "-x509", "-new", "-key", f"{n}.key", "-subj", f"/CN={n}", "-days", 30, "-out", f"{n}.pem", "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign")
def cert(n, ca, names=("localhost",), days=(-2, 20), authority=False, use="server", kind="ec"):
    from cryptography import x509; from cryptography.hazmat.primitives import hashes, serialization as pem; from cryptography.x509.oid import ExtendedKeyUsageOID as U, NameOID
    key(n, kind); load = lambda q: pem.load_pem_private_key((work / f"{q}.key").read_bytes(), None); top = x509.load_pem_x509_certificates((work / f"{ca}.pem").read_bytes())[0]; now = datetime.datetime.now(datetime.timezone.utc); k = load(n); off = lambda b: x509.KeyUsage(not authority, False, False, False, False, authority, authority, False, False)
    b = x509.CertificateBuilder().subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "localhost" if not authority else n)])).issuer_name(top.subject).public_key(k.public_key()).serial_number(x509.random_serial_number()).not_valid_before(now + datetime.timedelta(days=days[0])).not_valid_after(now + datetime.timedelta(days=days[1])).add_extension(x509.BasicConstraints(authority, None), True).add_extension(off(0), True)
    if names: b = b.add_extension(x509.SubjectAlternativeName([x509.DNSName(q) for q in names]), False)
    if not authority: b = b.add_extension(x509.ExtendedKeyUsage([U.SERVER_AUTH if use == "server" else U.CLIENT_AUTH]), False)
    (work / f"{n}.pem").write_bytes(b.sign(load(ca), hashes.SHA256()).public_bytes(pem.Encoding.PEM))
authority("trusted"); authority("stranger")
cert("fine", "trusted"); cert("rsa", "trusted", kind="rsa"); cert("other", "trusted", ("libro.fm",)); cert("unnamed", "trusted", ()); cert("wild", "trusted", ("*.localhost",)); cert("unknown", "stranger"); cert("old", "trusted", days=(-900, -500)); cert("early", "trusted", days=(500, 900)); cert("client", "trusted", use="client"); cert("middle", "trusted", (), authority=True); cert("chained", "middle"); (work / "chained.pem").write_bytes((work / "chained.pem").read_bytes() + (work / "middle.pem").read_bytes())
cert("leafca", "fine"); (work / "leafca.pem").write_bytes((work / "leafca.pem").read_bytes() + (work / "fine.pem").read_bytes()); key("selfmade", "ec"); ssl("req", "-x509", "-new", "-key", "selfmade.key", "-subj", "/CN=localhost", "-days", 9, "-out", "selfmade.pem", "-addext", "subjectAltName=DNS:localhost")
def ask(name, *more, host="localhost"):
    with socket.socket() as k: k.bind(("127.0.0.1", 0)); port = k.getsockname()[1]
    p = subprocess.Popen(["openssl", "s_server", "-accept", f"127.0.0.1:{port}", "-cert", f"{name}.pem", "-cert_chain", f"{name}.pem", "-key", f"{name}.key", "-www", *more], cwd=work, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); atexit.register(lambda: p.poll() is None and p.kill())
    for _ in range(100):
        try: socket.create_connection(("127.0.0.1", port), 1).close(); break
        except OSError: time.sleep(.03)
    o = subprocess.run([probe, f"https://{host}:{port}/"], capture_output=True, text=True, timeout=60, env={"PATH": "/usr/bin", "TRUST": str(work / "trusted.pem")}); p.kill(); p.wait(); return o.stderr
for n, why in (("fine", "a good certificate"), ("rsa", "a good one with an RSA key"), ("chained", "one through a middle authority")): o = ask(n); check(f"{why} is taken", " 200, " in o, o)
for n, why in (("other", "another site's"), ("unnamed", "one naming no site"), ("wild", "one for sites below"), ("unknown", "a stranger's"), ("selfmade", "a home-made one"), ("old", "an expired one"), ("early", "one not valid yet"), ("client", "one not meant for servers"), ("leafca", "one signed by an ordinary site")): o = ask(n); check(f"{why} is refused", "refused: RequestError.Tls" in o and "Alert { code: 40" not in o, o); print("    ", o.split("detail:")[-1].strip()[:110])
o = ask("fine", host="127.0.0.1"); check("a name's certificate does not serve for an address", "refused" in o, o); o = ask("fine", "-tls1_2"); check("TLS 1.2 is taken, as Rust takes it", " 200, " in o, o); o = ask("other", "-tls1_2"); check("and checked as well", "refused: RequestError.Tls" in o, o); o = ask("fine", "-tls1_1", "-cipher", "DEFAULT@SECLEVEL=0"); check("older TLS is refused", "refused" in o, o)
print(f"{good} ok, {bad} failed"); sys.exit(bad > 0)
