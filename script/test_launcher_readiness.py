"""Exercise a Linux combined package using only a private, empty test library."""
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time


def wait_for(predicate):
    deadline = time.monotonic() + 10
    while not predicate():
        if time.monotonic() >= deadline:
            raise AssertionError("Timed out waiting for the test package")
        time.sleep(0.025)


def exercise(root):
    launcher = root / "open-operalibre"
    server = root / "operalibre-server"
    shutil.copy2(sys.argv[1], launcher)
    shutil.copy2(sys.argv[2], server)
    (root / "audiobooks").mkdir()
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    config = root / "server.config"
    config.write_text(
        f"host = 127.0.0.1\nport = {port}\ndeployment_mode = local\n"
        "data_dir = state\nlibrary_root = audiobooks\n"
    )
    # Keep the browser and desktop notifications entirely inside the fixture.
    opened = root / "opened"
    for name, command in (("xdg-open", 'printf "%s\\n" "$1" >> opened'), ("zenity", "exit 0")):
        stub = root / name
        stub.write_text(f"#!/bin/sh\n{command}\n")
        stub.chmod(0o700)
    env = {k: v for k, v in os.environ.items() if not k.startswith("OPERALIBRE_")}
    env["PATH"] = f"{root}:{env['PATH']}"
    env["OPERALIBRE_SERVER_CONFIG"] = str(config)
    pid_file = root / "state/operalibre-server.pid"
    key_file = root / "state/operalibre-server.pub"
    url = f"http://127.0.0.1:{port}"

    def launch():
        return subprocess.run([launcher], cwd=root, env=env, timeout=30, check=False)

    try:
        for count in (1, 2):
            assert launch().returncode == 0
            wait_for(lambda: opened.exists() and len(opened.read_text().splitlines()) == count)
            assert opened.read_text().splitlines() == [url] * count
            if count == 1:
                pid = int(pid_file.read_text())
            else:
                assert int(pid_file.read_text()) == pid
        public = key_file.read_bytes()
        assert len(public) == 32
        assert key_file.stat().st_mode & 0o077 == 0
        key_file.write_bytes(bytes(32))
        assert launch().returncode != 0
        key_file.write_bytes(public)
        assert opened.read_text().splitlines() == [url, url]
        print("PASS: first launch, reopening the same server, and mismatched local identity")
    finally:
        # Only retire the server this fixture started from this unique directory.
        if pid_file.exists():
            pid = int(pid_file.read_text())
            exe = Path(f"/proc/{pid}/exe")
            if exe.exists() and exe.samefile(server):
                os.kill(pid, signal.SIGTERM)
                wait_for(lambda: not exe.exists())


if __name__ == "__main__":
    if sys.platform != "linux":
        raise SystemExit("This combined package test requires Linux")
    with tempfile.TemporaryDirectory(prefix="operalibre-readiness-") as folder:
        exercise(Path(folder))
