"""Exercise both early-exit paths with an unrelated copy of the same running program."""
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import elsewhere


class SuiteCleanup(unittest.TestCase):
    def assert_released(self, port):
        # The server held this port until it exited. Allow for asynchronous exit.
        end = time.monotonic() + 5
        while True:
            with socket.socket() as probe:
                try:
                    probe.bind(("127.0.0.1", port))
                    return
                except OSError:
                    if time.monotonic() >= end: self.fail(f"suite child still holds port {port}")
                    time.sleep(.02)

    def test_failure_and_timeout_only_end_the_suites_own_children(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            # Give the two instances a private executable path, even on a shared test machine.
            exe = root / ("server.exe" if os.name == "nt" else "server")
            shutil.copy2(sys.executable, exe)
            (root / "t64.exe").touch()  # The Windows wrapper is prepared but never run here.
            server = root / "server.py"
            server.write_text("""\
import socket, time
sock = socket.socket()
sock.bind(("127.0.0.1", 0))
print(sock.getsockname()[1], flush=True)
time.sleep(60)
""")
            suite = root / "suite.py"
            suite.write_text("""\
import subprocess, sys, time
p = subprocess.Popen(sys.argv[2:], stdout=subprocess.PIPE, text=True)
print(p.stdout.readline().strip(), flush=True)
if sys.argv[1] == "crash":
    p.kill()
    p.wait(5)
    # The server's child must be gone before this suite exits or restarts it.
    if p.stdout.readline(): sys.exit(4)
    sys.exit(0)
if sys.argv[1] == "timeout":
    time.sleep(60)
sys.exit(3)
""")
            env = {"PYTHONHOME": sys.base_prefix, "PATH": sys.base_prefix + os.pathsep + os.environ["PATH"],
                   "BLOOD_WITH": "", "BLOOD_TOOLS": tmp, "TEMP": tmp, "TMP": tmp, "TMPDIR": tmp}
            cmd = [str(exe), "-S", str(server)]
            with patch.dict(os.environ, env), patch.object(elsewhere, "stuck"):
                other = subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True)
                try:
                    other_port = int(other.stdout.readline())
                    for mode, expected in (("failure", 3), ("timeout", "too slow")):
                        with self.subTest(mode=mode), (root / "log").open("w+") as log:
                            code = elsewhere.run_suite([str(suite), mode, *cmd], log, {str(exe)}, timeout=3)
                            log.seek(0)
                            output = log.read().strip()
                            self.assertEqual(code, expected, output)
                            self.assertTrue(output.isdigit(), output)
                            self.assertNotEqual(int(output), other_port)
                            self.assert_released(int(output))
                            self.assertIsNone(other.poll())
                    if os.name == "nt":
                        # Keep the pipe open in the grandchild. Killing only the
                        # parent would block the suite until the outer timeout.
                        parent = root / "parent.py"
                        parent.write_text("import subprocess, sys\nsubprocess.call(sys.argv[1:])\n")
                        with (root / "crash.log").open("w+") as log:
                            result = elsewhere.run_suite([str(suite), "crash", sys.executable, str(parent), *cmd], log, {str(exe)}, timeout=15)
                            log.seek(0)
                            output = log.read().strip()
                            self.assertEqual(result, 0, output)
                            self.assert_released(int(output))
                            self.assertIsNone(other.poll())
                finally:
                    other.kill()
                    other.wait(5)
                    other.stdout.close()


if __name__ == "__main__":
    unittest.main()
