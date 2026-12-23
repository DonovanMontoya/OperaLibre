"""Whether requests to other services carry one name, over real TLS, looking at the bytes that arrive.
Usage, as root of its own namespace: unshare -rm python3 verify_names.py BLOOD_SERVER SCRATCH_DIR
The certificates this system trusts are replaced by a test authority, for this script and the server it starts only."""
import http.client, json, os, pathlib, shutil, socket, ssl, subprocess, sys, threading, time
blood, work = sys.argv[1], pathlib.Path(sys.argv[2]).resolve(); work.mkdir(parents=True); good = bad = 0
def check(n, ok, note=""):
    global good, bad; good += bool(ok); bad += not ok; print("ok  " if ok else "FAIL", n, "" if ok else str(note)[:900], flush=True)
def openssl(*a): subprocess.run(["openssl", *map(str, a)], cwd=work, check=True, capture_output=True)
openssl("req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", "ca.key", "-out", "ca.pem", "-subj", "/CN=test", "-days", 9, "-addext", "keyUsage=critical,keyCertSign")
openssl("req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-keyout", "s.key", "-out", "s.csr", "-subj", "/CN=localhost")
(work / "ext").write_text("subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\nkeyUsage=digitalSignature\nbasicConstraints=CA:FALSE\n"); openssl("x509", "-req", "-in", "s.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-days", 9, "-extfile", "ext", "-out", "s.pem")
subprocess.run(["mount", "--bind", str(work / "ca.pem"), os.path.realpath("/etc/ssl/certs/ca-certificates.crt")], check=True)
seen = []; box = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); box.load_cert_chain(work / "s.pem", work / "s.key"); door = socket.create_server(("127.0.0.1", 0)); root = f"https://localhost:{door.getsockname()[1]}/"
def answer(k):
    try:
        with box.wrap_socket(k, server_side=True) as c:
            d = b""
            while b"\r\n\r\n" not in d: d += c.recv(65536)
            head, body = d.split(b"\r\n\r\n", 1); n = int(next((l.split(b":")[1] for l in head.split(b"\r\n") if l.lower().startswith(b"content-length:")), b"0"))
            while len(body) < n: body += c.recv(65536)
            seen.append((head.decode().split("\r\n"), body)); out = b'{"access_token":"t0ken","token_type":"bearer"}' if b"/oauth/token" in head else b'{"page":1,"total_pages":1,"audiobooks":[]}'
            c.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: %d\r\nConnection: close\r\n\r\n" % len(out) + out)
    except (OSError, ValueError) as e: seen.append(([f"broken: {e}"], b""))
def listen():
    while True: threading.Thread(target=answer, args=(door.accept()[0],), daemon=True).start()
threading.Thread(target=listen, daemon=True).start()
lib = work / "library"; lib.mkdir(); (work / "none").mkdir()
with socket.socket() as k: k.bind(("127.0.0.1", 0)); port = k.getsockname()[1]
(work / "c").write_text(f"port = {port}\nlibrary_root = {lib}\ndata_dir = {work / 'data'}\n"); log = open(work / "log", "w")
p = subprocess.Popen([blood], env={"PATH": str(work / "none"), "HOME": str(work), "OPERALIBRE_TEST_LIBRO": root, "OPERALIBRE_TEST_FAULTS": "1", "OPERALIBRE_SERVER_CONFIG": str(work / "c")}, stdout=log, stderr=log); token = ""
def ask(m, path, b=None):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=60); c.request(m, path, None if b is None else json.dumps(b), {"Content-Type": "application/json", **({"Authorization": f"Bearer {token}"} if token else {})}); x = c.getresponse(); d = x.read(); c.close()
    try: return x.status, json.loads(d)
    except ValueError: return x.status, d
try:
    for _ in range(400):
        try:
            if ask("GET", "/api/health")[1]["ready"]: break
        except (OSError, KeyError, TypeError): pass
        time.sleep(.05)
    token = ask("POST", "/api/auth/setup", {"username": "ann", "password": "correct horse battery"})[1]["token"]
    # What is typed may look like a header; it has to arrive as it was typed.
    odd = "x\r\nUser-Agent: blood\r\nuser-agent: me\r\n\r\n"; r = ask("POST", "/api/me/libro", {"email": "a@example.com", "password": odd}); check("the account is taken", r[0] < 300, r); r = ask("POST", "/api/me/libro/refresh"); check("the list is taken", r[0] < 300, r)
    for _ in range(200):
        if len(seen) > 1: break
        time.sleep(.05)
    check("requests came", len(seen) >= 2, seen)
    for head, body in seen: names = [l for l in head if l.lower().startswith("user-agent:")]; check(f"one name: {head[0]}", names == ["user-agent: okhttp/5.3.2"], head); check(f"no header twice: {head[0]}", len({l.split(":")[0].lower() for l in head[1:]}) == len(head) - 1, head)
    check("the password is whole", seen and json.loads(seen[0][1])["password"] == odd, seen[:1])
finally: p.terminate(); p.wait(20)
print(f"{good} ok, {bad} failed"); shutil.rmtree(work) if not bad else print("kept", work); sys.exit(bad > 0)
