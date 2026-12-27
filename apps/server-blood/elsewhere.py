#!/usr/bin/env python3
"""elsewhere.py SUITE.py ARGS...   runs one of the suites beside it on macOS or Windows, where it was not written for.
elsewhere.py all RUST_SERVER BLOOD_SERVER TAGGED_FILES SCRATCH_DIR [NAME...]   runs those that need nothing else, or the
named ones, one after another. `verify_tags.py` makes TAGGED_FILES.

On Linux with BLOOD_WITH=wine a Blood server that ends in .exe is run by Wine, next to a Rust server that is Linux's own.
BLOOD_TOOLS then names a folder with ffmpeg.exe, ffprobe.exe and t64.exe from `distlib`, and BLOOD_PYTHON a Python for Windows."""
import contextlib, errno, http.client, io, os, pathlib, re, runpy, shutil, signal, socket, sqlite3, subprocess, sys, tempfile, time, zipfile

WINDOWS, WITH = os.name == "nt", os.environ.get("BLOOD_WITH", "").split()
# What a Windows program does not start without, whatever else a suite keeps from it.
NEEDED = ("SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "TEMP", "TMP", "COMSPEC", "PATHEXT", "USERPROFILE", "NUMBER_OF_PROCESSORS") if WINDOWS else ("WINEPREFIX", "WINEDEBUG", "LANG", "LC_ALL") if WITH else ()
real_popen, real_link, real_connect = subprocess.Popen, os.symlink, sqlite3.connect


class Popen(real_popen):
    def __init__(self, args, *rest, **more):
        if isinstance(args, (list, tuple)):
            args = [str(a) for a in args]
            if WITH and args[0].endswith(".exe"):
                args = [*WITH, *args]
                if more.get("env") is not None: more["env"] = {**more["env"], "PATH": more["env"].get("PATH", "") + ":/usr/bin:/bin", "WINEPATH": more["env"].get("PATH", "")}
            if Connection.rust: Connection.note(args[0], (more.get("env") or {}).get("OPERALIBRE_SERVER_CONFIG"))
        if more.get("env") is not None: more["env"] = {**{k: os.environ[k] for k in NEEDED if k in os.environ}, **more["env"]}
        super().__init__(args, *rest, **more)

    def terminate(self):
        """As the launchers stop a server on Windows: with every process it started, all at once."""
        if not WINDOWS: return super().terminate()
        import psutil
        try: family = psutil.Process(self.pid).children(recursive=True)
        except psutil.NoSuchProcess: family = []
        super().terminate()
        for p in family:
            try: p.kill()
            except psutil.NoSuchProcess: pass
        psutil.wait_procs(family, 10)

    # On Windows Popen.kill is an alias of the base class's terminate. Without
    # rebinding it a simulated crash leaves the supervisor holding the port.
    if WINDOWS: kill = terminate


class Connection(http.client.HTTPConnection):
    """Rust refuses some requests before it has read all of them, and closes. Windows then drops the answer when the rest arrives,
    so Rust is asked again. Blood reads the rest first and gets no second chance here. A hostile book that ends the whole Rust
    server, as some in verify_export.py do, looks the same there; asking again then gets no answer either."""
    rust, ports, asked = None, set(), ((), {})

    @classmethod
    def note(cls, program, config):
        """Which ports are Rust's. A port may have been the other one's before."""
        with contextlib.suppress(OSError, TypeError, AttributeError):
            port = int(re.search(r"(?m)^port = (\d+)", pathlib.Path(config).read_text())[1])
            (cls.ports.add if os.path.samefile(program, cls.rust) else cls.ports.discard)(port)

    def request(self, *args, **more):
        self.asked = args, more; super().request(*args, **more)

    def getresponse(self):
        for _ in range(4 if self.port in self.ports else 0):
            try: return super().getresponse()
            # It hung up without an answer, as it does at some damaged books. That is the result.
            except http.client.RemoteDisconnected: raise
            except (ConnectionAbortedError, ConnectionResetError) as e: self.close(); print("asked Rust again:", *self.asked[0][:2], "after", type(e).__name__, flush=True)
            with contextlib.suppress(ConnectionError): super().request(*self.asked[0], **self.asked[1])
        return super().getresponse()


def symlink(to, at, *rest, **more):
    """A tool for the servers' PATH. Windows looks for it with an ending."""
    name = os.path.basename(str(at))
    if name in ("ffmpeg", "ffprobe"):
        if WINDOWS: return shutil.copy(to, f"{at}.exe")
        # Wine starts Linux programs too, but gives back a handle to them that is not one: closing it closes something else.
        if WITH: real_link(f"{os.environ['BLOOD_TOOLS']}/{name}.exe", f"{at}.exe")
    return real_link(to, at, *rest, **more)


def connect(database, *rest, **more):
    """On Windows a running Blood server keeps its database to itself, so what a suite reads there is a copy."""
    if WINDOWS or WITH:
        d = real_connect(database, *rest, **{**more, "timeout": .2})
        try: d.execute("SELECT count(*) FROM sqlite_master").fetchone()
        except sqlite3.OperationalError as e:
            if "locked" not in str(e): raise
            at = str(database).removeprefix("file:").partition("?")[0]; copy = os.path.join(tempfile.mkdtemp(prefix="opl-db-"), "copy.db")
            for end in ("", "-wal"): shutil.copy(at + end, copy + end)
            more.pop("uri", None); database = copy
        finally: d.close()
    return real_connect(database, *rest, **more)


def wrapped(script, at, name=None):
    """A Windows program that runs a Python script, as `pip` makes them: a small starter, which Python to use, and what to run.
    The script is told it was started as `name`."""
    try: import distlib; starter = pathlib.Path(distlib.__file__).with_name("t64.exe")
    except ImportError: starter = pathlib.Path(os.environ["BLOOD_TOOLS"]) / "t64.exe"
    inside = io.BytesIO(); python = os.environ.get("BLOOD_PYTHON", sys.executable)
    with zipfile.ZipFile(inside, "w") as z: z.writestr("__main__.py", f"import sys; sys.argv[0] = {name or str(script)!r}; exec(compile(open({str(script)!r}, encoding='utf8').read(), {str(script)!r}, 'exec'))")
    pathlib.Path(at).write_bytes(starter.read_bytes() + f"#!{python} -X utf8\r\n".encode() + inside.getvalue()); os.chmod(at, 0o755)
    return str(at)


# R is the Rust server, B the Blood one, T the folder with tagged files and O a folder of its own, which comes last if it is not named.
SUITES = {**{n: "RB" for n in "accounts safety hostile storage admin history year files backup cue ebooks zips shelf agents audio packets delivery export legacy sync libation move routes pictures".split()},
          "library": "RBT", "progress": "RBT", "crash": "BT", "media": "B"}
# These need a Rust server with the patches in `reference/`, which reach a stand-in instead of a service.
PATCHED = {"libro": "RB", "notes": "RB", "make": "RBO8R"}
if not (WINDOWS or WITH): SUITES["kept"] = "B"  # It writes to the database of a running server, which Windows does not let it.


def patient(connect):
    """A Mac has 16,384 ports for connections and keeps each for half a minute after its end. The suites open more than that."""
    def do(*args, **more):
        for _ in range(120):
            try: return connect(*args, **more)
            except OSError as e:
                if e.errno != errno.EADDRNOTAVAIL: raise
                time.sleep(.5)
        return connect(*args, **more)
    return do


def stuck(pid, programs):
    """What the servers under test are doing when one gives no answer. macOS can tell without any preparation."""
    if sys.platform != "darwin": return
    import psutil
    try: family = psutil.Process(pid).children(recursive=True)
    except psutil.Error: return
    for p in family:
        with contextlib.suppress(psutil.Error, OSError, subprocess.TimeoutExpired):  # It may just have ended.
            if p.exe() not in programs: continue
            t = subprocess.run(["sample", str(p.pid), "1", "-mayDie", "-file", "/dev/stdout"], capture_output=True, text=True, errors="replace", timeout=5).stdout.partition("Call graph:")[2].partition("Total number in stack")[0]
            print(f"FAIL {' '.join(p.cmdline())[:200]} ({p.pid}, {p.num_fds()} files, {p.cpu_times().user:.0f} s) is at", *[f"  {l.strip()[:120]}" for l in t.splitlines() if "???" not in l][:90], sep="\n", flush=True)


def windows_job():
    """Join a private job before starting any tools. Only the suite holds the handle, so even a forced exit ends its children."""
    import ctypes as c
    from ctypes.wintypes import DWORD, HANDLE

    class BasicLimits(c.Structure):
        _fields_ = [("process_time", c.c_int64), ("job_time", c.c_int64), ("flags", DWORD),
                    ("min_working_set", c.c_size_t), ("max_working_set", c.c_size_t),
                    ("active_processes", DWORD), ("affinity", c.c_size_t), ("priority", DWORD), ("scheduling", DWORD)]

    class ExtendedLimits(c.Structure):
        _fields_ = [("basic", BasicLimits), ("io_counters", c.c_uint64 * 6), ("memory_limits_and_peaks", c.c_size_t * 4)]

    kernel = c.WinDLL("kernel32", use_last_error=True)
    kernel.CreateJobObjectW.restype = kernel.GetCurrentProcess.restype = HANDLE
    job = HANDLE(kernel.CreateJobObjectW(None, None))
    if not job: raise c.WinError(c.get_last_error())
    limits = ExtendedLimits()
    limits.basic.flags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if not kernel.SetInformationJobObject(job, 9, c.byref(limits), c.sizeof(limits)):  # JobObjectExtendedLimitInformation
        raise c.WinError(c.get_last_error())
    if not kernel.AssignProcessToJobObject(job, HANDLE(kernel.GetCurrentProcess())):
        raise c.WinError(c.get_last_error())
    return job  # Windows closes this non-inheritable handle when the suite process exits.


def run_suite(args, log, programs, timeout=900):
    suite = subprocess.Popen([sys.executable, "-u", "-W", "ignore", __file__, *args],
                             stdout=log, stderr=subprocess.STDOUT, start_new_session=not WINDOWS)
    try:
        return suite.wait(timeout)
    except subprocess.TimeoutExpired:
        stuck(suite.pid, programs)
        return "too slow"
    finally:
        if suite.returncode != 0:
            if WINDOWS:
                if suite.returncode is None: suite.kill()
            else:
                # The suite owns this process group even if its leader already exited.
                with contextlib.suppress(ProcessLookupError): os.killpg(suite.pid, signal.SIGKILL)
            suite.wait()


def every(rust, blood, tagged, scratch, *names):
    scratch = pathlib.Path(scratch).resolve(); scratch.mkdir(parents=True, exist_ok=True); given = dict(zip("RBT", (os.path.abspath(p) for p in (rust, blood, tagged)))); failed = []
    if b"OPERALIBRE_TEST_LIBRO" in pathlib.Path(rust).read_bytes(): SUITES.update(PATCHED)
    for n in names or SUITES:
        began = time.time(); log = scratch / f"{n}.log"
        with open(log, "w") as f:
            args = [f"verify_{n}.py", *({**given, "O": str(scratch / n)}.get(c, c) for c in SUITES[n] + "O" * ("O" not in SUITES[n]))]
            code = run_suite(args, f, given.values())
        lines = log.read_text(errors="replace").splitlines(); print(f"== {n}: {'ok' if code == 0 else f'exit {code}'} in {time.time() - began:.0f} s: {lines[-1][:200] if lines else ''}", flush=True)
        if code != 0:
            # What failed with what is said about it, then the end, where a suite that stopped early says why.
            failed.append(n); told, about = [l[:200] for l in lines if l.startswith("ok")][-3:], False
            for i, l in enumerate(lines):
                about = not l.startswith("ok") and (l.startswith("FAIL") or about and l[:1] in " \t")
                if about or i >= len(lines) - 30 and not l.startswith("ok"): told.append(l[:900])
            print("\n".join(told[:60] + told[60:][-30:]), flush=True)
        else:
            shutil.rmtree(scratch / n, ignore_errors=True)
            if again := sorted({l for l in lines if l.startswith("asked Rust again")}): print("\n".join(again), flush=True)
    sys.exit(f"failed: {' '.join(failed)}" if failed else 0)


if __name__ == "__main__":
    here = pathlib.Path(__file__).resolve().parent
    if sys.argv[1] == "all": every(*sys.argv[2:])
    if WINDOWS: suite_job = windows_job()
    if WINDOWS or WITH:
        os.environ["BLOOD_ON"] = "windows"  # For what a suite cannot ask of Windows.
        os.environ["BLOOD_LIBATION"] = wrapped(here / "fake_libation.py", pathlib.Path(tempfile.mkdtemp(prefix="opl-tool-")) / "fake_libation.exe")
        if WINDOWS:
            signal.SIGKILL = signal.SIGTERM  # Which ends a program at once there.
            if {**SUITES, **PATCHED}.get(sys.argv[1][7:-3], "")[:1] == "R": Connection.rust, http.client.HTTPConnection = sys.argv[2], Connection
    subprocess.Popen, os.symlink, sqlite3.connect = Popen, symlink, connect
    if sys.platform == "darwin": socket.create_connection = patient(socket.create_connection)
    sys.argv = sys.argv[1:]; sys.path.insert(0, str(here))
    try: runpy.run_path(str(here / sys.argv[0]), run_name="__main__")
    except TimeoutError: stuck(os.getpid(), set(map(os.path.abspath, sys.argv[1:]))); raise
