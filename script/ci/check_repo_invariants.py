"""Fast static checks for repository invariants previously kept only in prose."""
from pathlib import Path
import re
import subprocess
import sys

REPO_ROOT = Path(__file__).resolve().parents[2]
FULL_SHA_RE = re.compile(r"@[0-9a-f]{40}$")
FORBIDDEN_TRACKED_PREFIXES = (
    "server.config",
    ".env",
    "data/",
    "output/",
    "dist/",
    "apps/web/dist/",
)


def check_workflow_action_pinning(root: Path) -> list[str]:
    errors: list[str] = []
    workflows_dir = root / ".github/workflows"
    if not workflows_dir.is_dir():
        return errors
    for workflow in sorted(workflows_dir.glob("*.yml")):
        rel = workflow.relative_to(root)
        for line_no, line in enumerate(workflow.read_text().splitlines(), 1):
            stripped = line.split("#", 1)[0]
            match = re.search(r"\buses:\s*(\S+)", stripped)
            if not match:
                continue
            ref = match.group(1).strip("'\"")
            if ref.startswith("./") or ref.startswith("docker://"):
                continue
            if not FULL_SHA_RE.search(ref):
                errors.append(
                    f"{rel}:{line_no}: workflow action `{ref}` must be pinned to a 40-character commit SHA"
                )
    return errors


def check_no_forbidden_tracked_files(root: Path, tracked_files: list[str] | None = None) -> list[str]:
    if tracked_files is None:
        output = subprocess.check_output(
            ["git", "ls-files", "-z"], cwd=root
        ).decode()
        tracked_files = [path for path in output.split("\0") if path]
    errors: list[str] = []
    for path in tracked_files:
        for prefix in FORBIDDEN_TRACKED_PREFIXES:
            if (prefix.endswith("/") and path.startswith(prefix)) or path == prefix:
                errors.append(
                    f"{path}: local config, runtime data, or build output must not be tracked in git"
                )
    return errors


def check_server_config_parity(root: Path) -> list[str]:
    errors: list[str] = []
    config_rs = root / "apps/server/src/config.rs"
    if not config_rs.is_file():
        return errors
    source = config_rs.read_text()
    match = re.search(r"let\s+allowed_keys\s*=\s*\[(.*?)\];", source, re.S)
    if not match:
        return ["apps/server/src/config.rs: could not locate allowed_keys list"]
    allowed_keys = set(re.findall(r'"([a-z0-9_]+)"', match.group(1)))

    for template in ("server.config.example", "release/combined.config"):
        path = root / template
        if not path.is_file():
            continue
        for line_no, raw_line in enumerate(path.read_text().splitlines(), 1):
            line = raw_line.strip()
            if line.startswith("#"):
                candidate = line.lstrip("#").strip()
                key_match = re.match(r"^([a-z][a-z0-9_-]*)\s*=", candidate)
            elif "=" in line:
                key_match = re.match(r"^([a-z][a-z0-9_-]*)\s*=", line)
            else:
                key_match = None
            if not key_match:
                continue
            key = key_match.group(1).lower().replace("-", "_")
            if key not in allowed_keys:
                errors.append(
                    f"{template}:{line_no}: unknown server.config key `{key}` (not in apps/server/src/config.rs allowed_keys)"
                )

    docs_config = root / "docs/configuration.md"
    if docs_config.is_file():
        docs_text = docs_config.read_text()
        for key in sorted(allowed_keys):
            if key not in docs_text:
                errors.append(
                    f"docs/configuration.md: missing documentation for server.config key `{key}`"
                )
    return errors


def check_mapping_revision_literal(root: Path) -> list[str]:
    mod_rs = root / "apps/server/src/alignment/mod.rs"
    if not mod_rs.is_file():
        return []
    text = mod_rs.read_text()
    match = re.search(r"^pub\s+const\s+MAPPING_REVISION:\s*u32\s*=\s*([^;]+);", text, re.M)
    if not match:
        return ["apps/server/src/alignment/mod.rs: MAPPING_REVISION constant not found"]
    expr = match.group(1).strip()
    if not re.fullmatch(r"[1-9][0-9]*", expr):
        return [
            f"apps/server/src/alignment/mod.rs: MAPPING_REVISION must be a positive integer literal (found `{expr}`), never derived from a version"
        ]
    return []


def check_playback_speed_parity(root: Path) -> list[str]:
    web_path = root / "apps/web/src/playbackSpeed.ts"
    ios_path = root / "apps/web/ios/App/App/CarPlayCoordinator.swift"
    if not (web_path.is_file() and ios_path.is_file()):
        return []
    web_match = re.search(r"PLAYBACK_SPEED_PRESETS\s*=\s*\[([^\]]+)\]", web_path.read_text())
    ios_match = re.search(r"playbackRates:\s*\[Double\]\s*=\s*\[([^\]]+)\]", ios_path.read_text())
    if not web_match or not ios_match:
        return ["Could not parse playback speed presets from web and iOS sources"]
    web_speeds = sorted(float(x) for x in re.findall(r"\d+(?:\.\d+)?", web_match.group(1)))
    ios_speeds = sorted(float(x) for x in re.findall(r"\d+(?:\.\d+)?", ios_match.group(1)))
    if web_speeds != ios_speeds:
        return [
            f"Playback speed presets drifted: web={web_speeds} vs iOS CarPlay={ios_speeds}"
        ]
    return []


def check_ffmpeg_protocol_whitelist(root: Path) -> list[str]:
    errors: list[str] = []
    server_src = root / "apps/server/src"
    if not server_src.is_dir():
        return errors
    for path in sorted(server_src.rglob("*.rs")):
        rel = str(path.relative_to(root))
        if "unit_tests" in rel or "http_tests" in rel or rel.endswith("_tests.rs") or "/tests/" in rel or rel.endswith("/tests.rs"):
            continue
        lines = path.read_text().splitlines()
        in_cfg_test = False
        for i, line in enumerate(lines):
            if "#[cfg(test)]" in line:
                in_cfg_test = True
            if in_cfg_test:
                continue
            if re.search(r"Command::new\([^)]*(?:ffmpeg|ffprobe)", line):
                window = "\n".join(lines[max(0, i - 2):min(len(lines), i + 20)])
                if "FFMPEG_TRACK_INPUT_OPTIONS" not in window and "allow-unwhitelisted-media-tool:" not in window:
                    errors.append(
                        f"{rel}:{i + 1}: ffmpeg/ffprobe media command must pass FFMPEG_TRACK_INPUT_OPTIONS"
                    )
    return errors


def check_no_unannotated_test_sleeps(root: Path) -> list[str]:
    errors: list[str] = []
    test_dir = root / "apps/web/test"
    if not test_dir.is_dir():
        return errors
    for path in sorted(test_dir.rglob("*.ts")):
        rel = path.relative_to(root)
        lines = path.read_text().splitlines()
        for i, line in enumerate(lines):
            if ".waitForTimeout(" not in line:
                continue
            context = (lines[i - 1] if i > 0 else "") + "\n" + line
            if "allow-sleep:" not in context:
                errors.append(
                    f"{rel}:{i + 1}: wait on a real condition instead of waitForTimeout (or document with `// allow-sleep: <reason>`)"
                )
    return errors


def check_web_no_import_cycles(root: Path) -> list[str]:
    src = root / "apps/web/src"
    if not src.is_dir():
        return []
    files = sorted(src.glob("*.ts")) + sorted(src.glob("*.tsx"))
    known = {p.stem for p in files}
    graph: dict[str, set[str]] = {}
    import_re = re.compile(
        r"""(?:import|export)\s+(?!type\b)(?:[^'"]*?\s+from\s+)?['"]\./([^'"]+)['"]"""
    )
    for path in files:
        targets: set[str] = set()
        for match in import_re.finditer(path.read_text()):
            target = re.sub(r"\.(?:ts|tsx|js|mjs)$", "", match.group(1))
            if target in known:
                targets.add(target)
        graph[path.stem] = targets

    state: dict[str, int] = {}
    cycles: list[list[str]] = []

    def dfs(node: str, trail: list[str]) -> None:
        state[node] = 1
        for nxt in sorted(graph.get(node, ())):
            if state.get(nxt) == 1:
                idx = trail.index(nxt)
                cycles.append(trail[idx:] + [nxt])
            elif state.get(nxt, 0) == 0:
                dfs(nxt, trail + [nxt])
        state[node] = 2

    for node in sorted(graph):
        if state.get(node, 0) == 0:
            dfs(node, [node])

    return [
        f"apps/web/src: circular value import detected: {' -> '.join(cycle)}"
        for cycle in cycles
    ]


UNDOCUMENTED_EXPERIMENTAL_API_ROUTES = {
    "/api/admin/shares/config/abandon",
    "/api/admin/shares/config/cleanup",
    "/api/admin/shares/config/recover",
}


def check_api_routes_documented(root: Path) -> list[str]:
    app_rs = root / "apps/server/src/app.rs"
    docs_api = root / "docs/api.md"
    if not (app_rs.is_file() and docs_api.is_file()):
        return []
    lines = app_rs.read_text().splitlines()
    docs_text = docs_api.read_text()
    routes: set[str] = set()
    skip_next_stmt = False
    for line in lines:
        stripped = line.strip()
        if stripped == "#[cfg(test)]":
            skip_next_stmt = True
            continue
        if skip_next_stmt:
            if ";" in stripped:
                skip_next_stmt = False
            continue
        for match in re.finditer(r'\.route\(\s*"(/api/[^"]+)"', line):
            route = match.group(1)
            if "{*path}" in route:
                continue
            routes.add(route)

    def normalize_route(route: str) -> str:
        return re.sub(r"\{[^}]+\}", "{}", route)

    documented_routes = {
        normalize_route(match.group(0))
        for match in re.finditer(r"/api/[A-Za-z0-9_./{*}-]+", docs_text)
    }

    errors: list[str] = []
    for route in sorted(routes):
        if route in UNDOCUMENTED_EXPERIMENTAL_API_ROUTES:
            continue
        if normalize_route(route) not in documented_routes:
            errors.append(
                f"docs/api.md: missing documentation for server route `{route}`"
            )
    return errors


def check_verification_configs_exist(root: Path) -> list[str]:
    run_sh = root / "verification/run.sh"
    if not run_sh.is_file():
        return []
    errors: list[str] = []
    for spec, cfg in re.findall(r'"([^"]+\.tla)\|([^"]+\.cfg)\|', run_sh.read_text()):
        spec_path = root / "verification" / spec
        cfg_path = spec_path.parent / cfg
        if not spec_path.is_file():
            errors.append(f"verification/run.sh: missing TLA+ spec `{spec}`")
        if not cfg_path.is_file():
            errors.append(f"verification/run.sh: missing TLA+ config `{cfg}` for `{spec}`")
    return errors


def run_all_checks(root: Path = REPO_ROOT) -> list[str]:
    return [
        *check_workflow_action_pinning(root),
        *check_no_forbidden_tracked_files(root),
        *check_server_config_parity(root),
        *check_mapping_revision_literal(root),
        *check_playback_speed_parity(root),
        *check_ffmpeg_protocol_whitelist(root),
        *check_no_unannotated_test_sleeps(root),
        *check_web_no_import_cycles(root),
        *check_api_routes_documented(root),
        *check_verification_configs_exist(root),
    ]


if __name__ == "__main__":
    failures = run_all_checks()
    if failures:
        for failure in failures:
            print(f"ERROR: {failure}", file=sys.stderr)
        sys.exit(1)
    print("All repository invariant checks passed.")
