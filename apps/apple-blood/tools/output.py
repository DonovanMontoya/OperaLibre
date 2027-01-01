"""Resolve OUT before changing directories. Replace only the files from a previous run of the same tool."""
import json
import pathlib
import shutil
import sys


def contents(files):
    result = []
    for f in sorted(files):
        if f.is_symlink() or not f.is_file():
            sys.exit(f"OUT contains an unexpected entry: {f}")
        s = f.stat()
        result.append([f.name, s.st_size, s.st_mtime_ns])
    return result


def main(kind, given, built=None):
    if kind not in ("objects", "library"):
        sys.exit("Unknown build tool.")
    path = pathlib.Path(given)
    out = path.resolve()
    workspace = pathlib.Path(__file__).resolve().parents[1]
    if not given or "\n" in str(out) or path.is_symlink() or out in (workspace, *workspace.parents):
        sys.exit("OUT must be a dedicated build directory.")
    if workspace in out.parents and out.relative_to(workspace).parts[0].casefold() in {"mac", "phone", "shared", "tools", ".blood"}:
        sys.exit("OUT cannot be inside an Apple source folder.")
    caller = pathlib.Path.cwd()
    if built is None and out in (caller, *caller.parents):
        sys.exit("OUT cannot be the working directory or its parent.")
    out.mkdir(parents=True, exist_ok=True)
    marker = out / f".operalibre-{kind}"
    old = [f for f in out.iterdir() if f != marker]
    if old or marker.exists() or marker.is_symlink():
        if marker.is_symlink() or not marker.is_file() or marker.stat().st_nlink != 1 or marker.read_text() != json.dumps(contents(old)):
            sys.exit(f"{out} contains files not produced by {kind}. Choose an empty OUT.")
    if built is None:
        print(out)
        return

    # Build in private first. A failed compiler leaves the last successful build intact.
    parts = list(pathlib.Path(built).iterdir())
    if not parts:
        sys.exit("No build products to install.")
    contents(parts)
    for f in old:
        f.unlink()
    for f in parts:
        shutil.copy2(f, out / f.name)
    marker.write_text(json.dumps(contents(out / f.name for f in parts)))


if __name__ == "__main__":
    main(*sys.argv[1:])
