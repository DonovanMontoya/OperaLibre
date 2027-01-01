"""What the suites ask about running programs: from /proc on Linux, elsewhere through psutil, which has to be installed there."""
import os, pathlib, re, shutil, time

PROC = pathlib.Path("/proc")
if not (PROC / "self").exists(): import psutil


def ask(pid, f, gone=None):
    try: return f(psutil.Process(pid))
    except (psutil.Error, SystemError): return gone  # On a Mac, SystemError for one that is just ending.


def kids(pid):
    """The programs it started, none once it has ended. Windows adds one of its own for a window."""
    if PROC.exists():
        out = []
        try:
            for t in (PROC / str(pid) / "task").iterdir():
                try: out += map(int, (t / "children").read_text().split())
                except (FileNotFoundError, ProcessLookupError): pass  # A thread that has just ended.
        except (FileNotFoundError, ProcessLookupError): pass
        return out
    return ask(pid, lambda p: [c.pid for c in p.children() if c.name() != "conhost.exe"], [])


def command(pid):
    """Its command line, empty once it has ended. Only on Linux."""
    try: return (PROC / str(pid) / "cmdline").read_bytes()
    except (FileNotFoundError, ProcessLookupError): return b""


def alive(pid):
    if not PROC.exists(): return ask(pid, lambda p: p.status() != psutil.STATUS_ZOMBIE, False)
    try: return (PROC / str(pid) / "stat").read_text().rsplit(")", 1)[1].split()[0] not in "ZX"
    except (FileNotFoundError, ProcessLookupError): return False


def opened(pid):
    """How many files and connections it has open."""
    return len(os.listdir(PROC / str(pid) / "fd")) if PROC.exists() else ask(pid, lambda p: p.num_handles() if os.name == "nt" else p.num_fds())


def peak(pid):
    """The most memory it ever used, in MB; on macOS what it uses now."""
    if PROC.exists():
        used = re.search(r"VmHWM:\s+(\d+)", (PROC / str(pid) / "status").read_text())
        return int(used[1]) >> 10 if used else 0  # one that is just dying has none
    return ask(pid, lambda p: getattr(p.memory_info(), "peak_wset", p.memory_info().rss) >> 20, 0)


def busy(pid):
    """Seconds it has kept a processor busy."""
    if PROC.exists(): return sum(map(int, (PROC / str(pid) / "stat").read_text().rsplit(")", 1)[1].split()[11:13])) / os.sysconf("SC_CLK_TCK")
    return ask(pid, lambda p: sum(p.cpu_times()[:2]), 0)


def running(*words):
    """Programs whose command line has all of these words."""
    if PROC.exists():
        out = []
        for p in PROC.iterdir():
            try: line = (p / "cmdline").read_bytes().decode("utf8", "replace") if p.name.isdigit() else ""
            except OSError: continue
            if line and all(w in line for w in words): out.append(int(p.name))
        return out
    return [p for p in psutil.pids() if (line := "\0".join(ask(p, lambda q: q.cmdline(), []))) and all(w in line for w in words)]


def clear(folder, patience=30):
    """Deletes a folder of a server that has stopped. Windows lets nobody delete what is open, and a program's files close a little after its end."""
    def again(do, path, _): os.chmod(path, 0o700); do(path)
    end = time.time() + patience
    while os.path.lexists(folder):
        try: shutil.rmtree(folder, onexc=again)
        except OSError:
            if time.time() > end: raise
            time.sleep(.1)
