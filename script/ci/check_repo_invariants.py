"""Fast static checks for repository invariants previously kept only in prose."""
from pathlib import Path
import posixpath
import re
import subprocess
import sys
import tomllib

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
REQUIRED_CLIPPY_DENY_LINTS = ("allow_attributes", "allow_attributes_without_reason")
MODULE_EXTENSIONS = {".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"}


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


def _git_tracked_files(root: Path) -> list[str]:
    output = subprocess.check_output(["git", "ls-files", "-z"], cwd=root).decode()
    return [path for path in output.split("\0") if path]


def check_no_forbidden_tracked_files(root: Path, tracked_files: list[str] | None = None) -> list[str]:
    if tracked_files is None:
        tracked_files = _git_tracked_files(root)
    errors: list[str] = []
    for path in tracked_files:
        for prefix in FORBIDDEN_TRACKED_PREFIXES:
            if (prefix.endswith("/") and path.startswith(prefix)) or path == prefix:
                errors.append(
                    f"{path}: local config, runtime data, or build output must not be tracked in git"
                )
    return errors


def check_case_distinct_module_names(root: Path, tracked_files: list[str] | None = None) -> list[str]:
    """Reject tracked paths, or extensionless import targets, that differ only by letter case."""
    if tracked_files is None:
        tracked_files = _git_tracked_files(root)
    errors: list[str] = []
    by_lower_path: dict[str, list[str]] = {}
    for path in tracked_files:
        by_lower_path.setdefault(path.lower(), []).append(path)
    for paths in by_lower_path.values():
        unique = sorted(set(paths))
        for other in unique[1:]:
            errors.append(
                f"{unique[0]} and {other} differ only by case and cannot both be checked out "
                "on case-insensitive filesystems (macOS); rename one so the names differ by more than case"
            )

    # Lowercased import specifier -> {(exact specifier, path)}; a directory counts via its index file.
    modules: dict[str, set[tuple[str, str]]] = {}
    for path in tracked_files:
        rel = Path(path)
        if rel.suffix not in MODULE_EXTENSIONS:
            continue
        specifier = rel.with_suffix("").as_posix()
        modules.setdefault(specifier.lower(), set()).add((specifier, path))
        if rel.stem == "index" and rel.parent != Path("."):
            directory = rel.parent.as_posix()
            modules.setdefault(directory.lower(), set()).add((directory, directory + "/"))
    for entries in modules.values():
        ordered = sorted(entries)
        for i, (spec_a, path_a) in enumerate(ordered):
            for spec_b, path_b in ordered[i + 1:]:
                if spec_a == spec_b or (path_a.lower() == path_b.lower() and not path_a.endswith("/")):
                    continue
                errors.append(
                    f"{path_a} and {path_b} resolve to the same module on case-insensitive filesystems "
                    "(macOS); rename one so the names differ by more than case"
                )
    return errors


# A Rust string literal, plain or raw (`r"..."`, `r#"..."#`); see _rust_str_lit_value.
_RUST_STR_LIT = r'(?:"(?P<s>(?:[^"\\]|\\.)*)"|r(?P<h>#*)"(?P<r>.*?)"(?P=h))'
_RUST_STR_LIT_RE = re.compile(_RUST_STR_LIT, re.S)
# Attributes that can set a module path: `#[path = ...]` and `#[cfg_attr(cond, path = ...)]`.
RUST_PATH_ATTR_NAME_RE = re.compile(r'(?:path|cfg_attr)(?!\w)')
# A `path = ...` argument, matched in the attribute's text with comments blanked out.
RUST_PATH_ATTR_ARG_RE = re.compile(r'[\[(,]\s*path\s*=\s*' + _RUST_STR_LIT, re.S)
# The `include` macro name; `include_str!`/`include_bytes!` do not match.
RUST_INCLUDE_NAME_RE = re.compile(r'(?<![\w!])include(?!\w)')
# `include!` arguments (comments blanked): a literal relative to the file, or
# `concat!(env!("CARGO_MANIFEST_DIR"), literals...)` relative to the crate.
RUST_INCLUDE_LIT_ARG_RE = re.compile(r'\s*' + _RUST_STR_LIT + r'\s*,?\s*', re.S)
RUST_INCLUDE_MANIFEST_ARG_RE = re.compile(
    r'\s*concat\s*!\s*\(\s*env\s*!\s*\(\s*"CARGO_MANIFEST_DIR"\s*,?\s*\)'
    r'(?P<parts>(?:\s*,\s*' + _RUST_STR_LIT + r')*)\s*,?\s*\)\s*,?\s*',
    re.S,
)
# Prefilter: every form above contains the word `path` or `include`, whatever comments surround it.
RUST_INCLUDE_CANDIDATE_RE = re.compile(r'(?<!\w)(?:path|include)(?!\w)')
# Where a comment, string, char literal, attribute or `include` can start; the scan skips the rest.
_RUST_INCLUDE_SCAN_STOP_RE = re.compile(r'[/"\'#]|(?<!\w)[rbi]')
# (including file, resolved target) -> reason. Each entry predates the check; add none without review.
CROSS_CRATE_PATH_INCLUDE_ALLOWLIST = {
    ("apps/server/src/main.rs", "apps/shared/update_backups.rs"):
        "predates this check; the server and launcher share one backup format",
    ("apps/launcher/src/main.rs", "apps/shared/update_backups.rs"):
        "predates this check; the launcher restores backups the server writes",
}


def check_no_cross_crate_path_includes(root: Path, tracked_files: list[str] | None = None) -> list[str]:
    """Reject `#[path = "..."]` modules and `include!("....rs")` that reach outside the file's crate.

    Targets are resolved against the including file's directory. That is how rustc resolves
    `include!`, and a `#[path]` on a top-level `mod x;` (or any `mod x;` in a mod-rs file).
    `include!(concat!(env!("CARGO_MANIFEST_DIR"), "..."))` resolves against the crate directory. A
    `#[path]` inside an inline `mod a { ... }` of a non-mod-rs file resolves one level deeper; the
    repo has none.
    The owning crate is the nearest ancestor directory with a tracked Cargo.toml.
    """
    if tracked_files is None:
        tracked_files = _git_tracked_files(root)
    crate_dirs = {
        posixpath.dirname(path) for path in tracked_files if posixpath.basename(path) == "Cargo.toml"
    }
    errors: list[str] = []
    for path in tracked_files:
        if not path.endswith(".rs"):
            continue
        crate_dir = posixpath.dirname(path)
        while crate_dir not in crate_dirs and crate_dir:
            crate_dir = posixpath.dirname(crate_dir)
        if crate_dir not in crate_dirs:
            continue
        source = (root / path).read_text(encoding="utf-8", errors="replace")
        for line_no, kind, raw, from_crate_dir in _rust_source_includes(source):
            base = crate_dir if from_crate_dir else posixpath.dirname(path)
            target = posixpath.normpath(posixpath.join(base, raw))
            inside = crate_dir == "" or target.startswith(crate_dir + "/")
            if inside or (path, target) in CROSS_CRATE_PATH_INCLUDE_ALLOWLIST:
                continue
            errors.append(
                f"{path}:{line_no}: `{kind}` includes {target}, which is outside the crate at "
                f"{crate_dir}/; move {target} into a crate under crates/ and add it as a path "
                "dependency (see crates/m4b-chapters)"
            )
    return errors


def _rust_source_includes(source: str) -> list[tuple[int, str, str, bool]]:
    """Return (line, kind, raw path, relative to crate dir) for `#[path]` and `include!("*.rs")`.

    Only code counts: comments and string literals are skipped. A match may span lines and contain
    comments; the line is where it starts.
    """
    found: list[tuple[int, str, str, bool]] = []
    if not RUST_INCLUDE_CANDIDATE_RE.search(source):
        return found
    i, n = 0, len(source)
    while stop := _RUST_INCLUDE_SCAN_STOP_RE.search(source, i):
        i = stop.start()
        nxt = _advance_rust_comment_or_string(source, i)
        if nxt != i:
            i = nxt
            continue
        if source[i] == "#":
            open_idx = _skip_rust_ws_and_comments(source, i + 1)
            if open_idx < n and source[open_idx] == "[" and RUST_PATH_ATTR_NAME_RE.match(
                source, _skip_rust_ws_and_comments(source, open_idx + 1)
            ):
                end = _rust_delimited_end(source, open_idx)
                for m in RUST_PATH_ATTR_ARG_RE.finditer(_blank_rust_comments(source, open_idx, end)):
                    found.append((source.count("\n", 0, i) + 1, "#[path]", _rust_str_lit_value(m), False))
                i = end
                continue
        if RUST_INCLUDE_NAME_RE.match(source, i):
            bang = _skip_rust_ws_and_comments(source, i + len("include"))
            open_idx = _skip_rust_ws_and_comments(source, bang + 1) if source[bang:bang + 1] == "!" else n
            if open_idx < n and source[open_idx] in "([{":
                end = _rust_delimited_end(source, open_idx)
                target = _rust_include_target(_blank_rust_comments(source, open_idx + 1, end - 1))
                if target and target[0].endswith(".rs"):
                    found.append((source.count("\n", 0, i) + 1, "include!", *target))
                i = end
                continue
        i += 1
    return found


def _rust_include_target(args: str) -> tuple[str, bool] | None:
    """(raw path, relative to crate dir) for an `include!` argument list, or None if not static."""
    m = RUST_INCLUDE_LIT_ARG_RE.fullmatch(args)
    if m:
        return _rust_str_lit_value(m), False
    m = RUST_INCLUDE_MANIFEST_ARG_RE.fullmatch(args)
    if m:
        parts = _RUST_STR_LIT_RE.finditer(m.group("parts"))
        return "".join(_rust_str_lit_value(part) for part in parts).lstrip("/"), True
    return None


def _rust_str_lit_value(m: re.Match[str]) -> str:
    """The value rustc sees: plain strings have their escapes decoded, raw strings are as written."""
    if m.group("s") is None:
        return m.group("r")
    return _RUST_STR_ESCAPE_RE.sub(_decode_rust_escape, m.group("s"))


_RUST_STR_ESCAPE_RE = re.compile(r'\\(?:x([0-9a-fA-F]{2})|u\{([0-9a-fA-F_]{1,8})\}|\r?\n\s*|(.))', re.S)
_RUST_SIMPLE_ESCAPES = {"n": "\n", "r": "\r", "t": "\t", "\\": "\\", "0": "\0", "'": "'", '"': '"'}


def _decode_rust_escape(m: re.Match[str]) -> str:
    byte, code_point, simple = m.groups()
    if byte:
        return chr(int(byte, 16))
    if code_point:
        return chr(int(code_point.replace("_", ""), 16))
    if simple is not None:
        return _RUST_SIMPLE_ESCAPES.get(simple, m.group(0))
    return ""  # backslash-newline continuation drops the newline and leading whitespace


def _rust_delimited_end(source: str, open_idx: int) -> int:
    """Index just past the delimiter matching the (, [ or { at open_idx, skipping comments and strings."""
    opener = source[open_idx]
    closer = {"(": ")", "[": "]", "{": "}"}[opener]
    depth, j, n = 0, open_idx, len(source)
    while j < n:
        nxt = _advance_rust_comment_or_string(source, j)
        if nxt != j:
            j = nxt
            continue
        if source[j] == opener:
            depth += 1
        elif source[j] == closer:
            depth -= 1
            if depth == 0:
                return j + 1
        j += 1
    return n


def _blank_rust_comments(source: str, start: int, end: int) -> str:
    """source[start:end] with each comment replaced by a space; strings are kept."""
    out: list[str] = []
    j = start
    while j < end:
        nxt = _advance_rust_comment_or_string(source, j)
        if nxt == j:
            out.append(source[j])
            j += 1
        else:
            out.append(" " if source[j] == "/" else source[j:nxt])
            j = nxt
    return "".join(out)


def check_rust_crates_deny_allow_attributes(root: Path, tracked_files: list[str] | None = None) -> list[str]:
    """Require every tracked Rust package to deny bare #[allow] so suppressions use reasoned #[expect]."""
    if tracked_files is None:
        tracked_files = _git_tracked_files(root)
    errors: list[str] = []
    for path in sorted(tracked_files):
        if Path(path).name != "Cargo.toml":
            continue
        try:
            manifest = tomllib.loads((root / path).read_text())
        except (OSError, tomllib.TOMLDecodeError) as exc:
            errors.append(f"{path}: cannot parse Cargo manifest: {exc}")
            continue
        if "package" not in manifest:
            continue
        clippy = manifest.get("lints", {}).get("clippy", {})
        missing = []
        for lint in REQUIRED_CLIPPY_DENY_LINTS:
            level = clippy.get(lint)
            if isinstance(level, dict):
                level = level.get("level")
            if level not in ("deny", "forbid"):
                missing.append(lint)
        if missing:
            errors.append(
                f"{path}: add [lints.clippy] allow_attributes = \"deny\" and "
                "allow_attributes_without_reason = \"deny\" (see apps/server/Cargo.toml); "
                "use #[expect(lint, reason = \"...\")] instead of #[allow] "
                f"(missing: {', '.join(missing)})"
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


_RUST_SEMICOLON_PREFIXES = ("use", "let", "const", "static", "type")
_RUST_ITEM_OR_STMT_KEYWORDS = (
    "pub",
    "async",
    "unsafe",
    "extern",
    "fn",
    "mod",
    "impl",
    "struct",
    "enum",
    "trait",
    "union",
    "use",
    "let",
    "const",
    "static",
    "type",
    "if",
    "match",
    "for",
    "while",
    "loop",
)


def _advance_rust_comment_or_string(source: str, i: int) -> int:
    """If source[i] starts a Rust comment, string, or char literal, return index after it; else i."""
    n = len(source)
    ch = source[i]
    if ch == "/" and i + 1 < n:
        nxt = source[i + 1]
        if nxt == "/":
            end = source.find("\n", i + 2)
            return n if end == -1 else end
        if nxt == "*":
            depth = 1
            j = i + 2
            while j + 1 < n and depth > 0:
                if source[j:j + 2] == "/*":
                    depth += 1
                    j += 2
                elif source[j:j + 2] == "*/":
                    depth -= 1
                    j += 2
                else:
                    j += 1
            return j
    # Raw string literal: r"...", r#"..."#, br#"..."#
    if ch in ("r", "b"):
        j = i + 1 if ch == "r" else (i + 2 if i + 1 < n and source[i + 1] == "r" else -1)
        if j != -1 and (i == 0 or not (source[i - 1].isalnum() or source[i - 1] == "_")):
            hashes = 0
            while j < n and source[j] == "#":
                hashes += 1
                j += 1
            if j < n and source[j] == '"':
                closing = '"' + ("#" * hashes)
                end = source.find(closing, j + 1)
                return n if end == -1 else end + len(closing)
    if ch == '"':
        j = i + 1
        while j < n:
            if source[j] == "\\":
                j += 2
            elif source[j] == '"':
                return j + 1
            else:
                j += 1
        return n
    if ch == "'":
        # Char literal ('a', '\'', '\n', '\x7f', '\u{...}') vs lifetime ('a).
        if i + 2 < n and source[i + 1] == "\\":
            j = i + 3
            while j < n and source[j] != "'":
                j += 1
            return min(n, j + 1)
        if i + 2 < n and source[i + 2] == "'":
            return i + 3
    return i


def _skip_rust_ws_and_comments(source: str, i: int) -> int:
    n = len(source)
    while i < n:
        if source[i].isspace():
            i += 1
        elif source[i] == "/" and i + 1 < n and source[i + 1] in ("/", "*"):
            i = _advance_rust_comment_or_string(source, i)
        else:
            break
    return i


def _find_cfg_test_item_end(source: str, start: int) -> int:
    """Return index right after the item/statement annotated by #[cfg(test)] starting at `start`."""
    n = len(source)
    i = _skip_rust_ws_and_comments(source, start)

    # Skip stacked outer attributes like #[derive(...)] or #[allow(...)]
    while i + 1 < n and source[i:i + 2] == "#[":
        bracket_depth = 0
        while i < n:
            nxt = _advance_rust_comment_or_string(source, i)
            if nxt != i:
                i = nxt
                continue
            if source[i] == "[":
                bracket_depth += 1
            elif source[i] == "]":
                bracket_depth -= 1
                if bracket_depth == 0:
                    i += 1
                    break
            i += 1
        i = _skip_rust_ws_and_comments(source, i)

    lead_match = re.match(r"[A-Za-z_][A-Za-z0-9_]*", source[i:])
    lead_word = lead_match.group(0) if lead_match else ""
    # Handle `pub(crate) use ...` / `pub const ...`
    first_keyword = lead_word
    if lead_word == "pub":
        j = i + 3
        j = _skip_rust_ws_and_comments(source, j)
        if j < n and source[j] == "(":
            p = 0
            while j < n:
                if source[j] == "(":
                    p += 1
                elif source[j] == ")":
                    p -= 1
                    if p == 0:
                        j += 1
                        break
                j += 1
            j = _skip_rust_ws_and_comments(source, j)
        m2 = re.match(r"[A-Za-z_][A-Za-z0-9_]*", source[j:])
        if m2:
            first_keyword = m2.group(0)

    needs_semicolon = first_keyword in _RUST_SEMICOLON_PREFIXES
    is_item_or_stmt = lead_word in _RUST_ITEM_OR_STMT_KEYWORDS or (i < n and source[i] == "{")
    is_if = lead_word == "if"

    brace_depth = 0
    paren_depth = 0
    bracket_depth = 0
    saw_top_brace = False

    while i < n:
        nxt = _advance_rust_comment_or_string(source, i)
        if nxt != i:
            i = nxt
            continue
        ch = source[i]
        if ch == "(":
            paren_depth += 1
        elif ch == ")":
            paren_depth = max(0, paren_depth - 1)
        elif ch == "[":
            bracket_depth += 1
        elif ch == "]":
            bracket_depth = max(0, bracket_depth - 1)
        elif ch == "{":
            if brace_depth == 0 and paren_depth == 0 and bracket_depth == 0:
                saw_top_brace = True
            brace_depth += 1
        elif ch == "}":
            if brace_depth == 0:
                # Reached enclosing block's closing brace (e.g. last struct field without comma).
                return i
            brace_depth -= 1
            if brace_depth == 0 and paren_depth == 0 and bracket_depth == 0 and saw_top_brace and not needs_semicolon:
                after = i + 1
                if is_if:
                    lookahead = _skip_rust_ws_and_comments(source, after)
                    if re.match(r"else\b", source[lookahead:]):
                        i = lookahead + 4
                        continue
                return after
        elif ch == ";" and brace_depth == 0 and paren_depth == 0 and bracket_depth == 0:
            return i + 1
        elif ch == "," and not is_item_or_stmt and brace_depth == 0 and paren_depth == 0 and bracket_depth == 0:
            return i + 1
        i += 1
    return n


def strip_rust_cfg_test(source: str) -> str:
    """Replace #[cfg(test)]-annotated items/statements with spaces while preserving line numbers."""
    out: list[str] = []
    i = 0
    n = len(source)
    cfg_re = re.compile(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]")
    while i < n:
        nxt = _advance_rust_comment_or_string(source, i)
        if nxt != i:
            out.append(source[i:nxt])
            i = nxt
            continue
        if source[i] == "#":
            m = cfg_re.match(source, i)
            if m:
                end = _find_cfg_test_item_end(source, m.end())
                segment = source[i:end]
                out.append("".join("\n" if c == "\n" else " " for c in segment))
                i = end
                continue
        out.append(source[i])
        i += 1
    return "".join(out)


def check_ffmpeg_protocol_whitelist(root: Path) -> list[str]:
    errors: list[str] = []
    server_src = root / "apps/server/src"
    if not server_src.is_dir():
        return errors
    for path in sorted(server_src.rglob("*.rs")):
        rel = str(path.relative_to(root))
        if "unit_tests" in rel or "http_tests" in rel or rel.endswith("_tests.rs") or "/tests/" in rel or rel.endswith("/tests.rs"):
            continue
        lines = strip_rust_cfg_test(path.read_text()).splitlines()
        for i, line in enumerate(lines):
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


def _strip_js_comments(source: str) -> str:
    pattern = re.compile(
        r"""("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)|//[^\n]*|/\*.*?\*/""",
        re.S,
    )
    return pattern.sub(lambda m: m.group(1) or "", source)


def _is_type_only_clause(clause: str) -> bool:
    stripped = clause.strip()
    if re.match(r"^type(?:\s|\{|\*)", stripped):
        return True
    if stripped.startswith("{") and stripped.endswith("}"):
        inner = stripped[1:-1].strip()
        if not inner:
            return False
        specifiers = [part.strip() for part in inner.split(",") if part.strip()]
        return bool(specifiers) and all(
            re.match(r"^type\s+(?!as\s+[A-Za-z_$])[A-Za-z_$]", spec)
            for spec in specifiers
        )
    return False


def check_web_no_import_cycles(root: Path) -> list[str]:
    src = root / "apps/web/src"
    if not src.is_dir():
        return []
    files = sorted(src.glob("*.ts")) + sorted(src.glob("*.tsx"))
    known = {p.stem for p in files}
    graph: dict[str, set[str]] = {}
    import_re = re.compile(
        r"""(?:^|[;\n])\s*(?:import|export)\s+(?:(?P<clause>[^;'"]*?)\s+from\s+)?['"]\./(?P<target>[^'"]+)['"]""",
        re.S,
    )
    for path in files:
        targets: set[str] = set()
        cleaned = _strip_js_comments(path.read_text())
        for match in import_re.finditer(cleaned):
            clause = match.group("clause")
            if clause is not None and _is_type_only_clause(clause):
                continue
            target = re.sub(r"\.(?:ts|tsx|js|mjs)$", "", match.group("target"))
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
    "/api/admin/shares/config",
    "/api/admin/shares/config/abandon",
    "/api/admin/shares/config/cleanup",
    "/api/admin/shares/config/recover",
}


def check_api_routes_documented(root: Path) -> list[str]:
    app_rs = root / "apps/server/src/app.rs"
    docs_api = root / "docs/api.md"
    if not (app_rs.is_file() and docs_api.is_file()):
        return []
    production_source = strip_rust_cfg_test(app_rs.read_text())
    docs_text = docs_api.read_text()
    routes: set[str] = set()
    for match in re.finditer(r'\.route\(\s*"(/api/[^"]+)"', production_source):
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


def check_native_streaming_boundaries(root: Path) -> list[str]:
    """Keep stream failures and restarts with the native engine that owns them."""
    app = Path("apps/web/ios/App/App")
    player_file = app / "AudiobookPlayer.swift"
    packet_file = app / "PacketAudioAsset.swift"
    errors: list[str] = []

    def require(file: Path, source: str, pattern: str, message: str) -> None:
        if not re.search(pattern, source):
            errors.append(f"{file}: {message}")

    if (root / player_file).is_file():
        player = (root / player_file).read_text()

        def function(name: str, visibility: str = "private ") -> str:
            match = re.search(rf"(?ms)^    {visibility}func {name}\(.*?^    \}}", player)
            return match.group(0) if match else ""

        start = function("startPlayback")
        require(
            player_file, start,
            r"(?s)if isRemoteTrack\(\)\s*\{[^}]*if packetAudio != nil, player.currentItem === queuedItems\.first\s*\{[^}]*\.playImmediately\([^}]*\}\s*else\s*\{[^}]*\.rate\s*=[^}]*\}\s*watchForStalledStream\(",
            "startPlayback must start packet audio immediately, let direct HTTP audio buffer, and watch both for stalls",
        )
        if re.search(r"\.playImmediately\s*\(", player.replace(start, "", 1) if start else player):
            errors.append(f"{player_file}: call startPlayback so the buffering policy matches the transport")

        require(
            player_file, function("load"),
            r"(?s)installObservers\([^\n]+\)\s*self\.watchForStalledStream\(player\)",
            "arm watchForStalledStream when installing a load, before AVPlayer is ready",
        )
        watchdog = function("watchForStalledStream")
        require(
            player_file, watchdog,
            r"(?s)guard\s+starting\s*\|\|\s*isStalledStream\(player\).*"
            r"starting\s*\?\s*Self\.streamStartupTimeout\s*:\s*Self\.streamStallTimeout.*asyncAfter",
            "watchForStalledStream must bound both initial loading and playback stalls",
        )
        require(
            player_file, function("isStalledStream"),
            r"shouldAutoplay[\s\S]*timeControlStatus\s*!=\s*\.playing",
            "detect an unexpected .paused as well as buffering while playback is requested",
        )

        require(
            player_file, function("handlePlaybackFailure"),
            r"(?s)emitError\(message,\s*retryInNativeAt:.*if UIApplication\.shared\.applicationState == \.active \{ emitState\(\) \}",
            "report stream failure before publishing paused state so fallback can read Play intent",
        )
        require(
            player_file, function("emitError"),
            r'(?s)data\["scopeKey"\]\s*=\s*recoveryScopeKey.*data\["trackId"\]\s*=\s*recoveryTrackId',
            "scope bridge errors to the failing playback session and track",
        )

        require(
            player_file, function("play", visibility=""),
            r"(?s)if let failedItem.*?let (\w+)\s*=\s*self\.stablePosition.*?"
            r"reloadActiveItem\(failedItem,\s*streamRetryPosition:\s*\1\)",
            "keep the saved position and native retry eligibility when Play retries a failed stream",
        )
        require(
            player_file, function("emitState"),
            r"guard let player, pendingErrorWhileInactive == nil",
            "flush a background error before emitting the foreground playback clock",
        )

        observers = function("installObservers")
        preload = re.search(r"(?ms)^        failureObservations\s*=.*?(?=^        currentItemObservation\s*=)", observers)
        if not preload or re.search(r"\.emitError\(", preload.group(0)):
            errors.append(f"{player_file}: route a failed preload through the queue boundary, never emit an error for the live track")
        for pattern, message in [
            (r"(?s)if self\.queuedItems\[self\.activeQueueIndex\] === observedItem.*?else \{\s*self\.holdBeforeFailedSuccessor\(",
             "only fail the active item and hold the queue before a failed successor"),
            (r"(?s)endObserver\s*=.*?status\s*==\s*\.failed\s*\{\s*self\.retryQueuedTrack\(",
             "retry a failed successor at the track boundary instead of silently advancing past it"),
        ]:
            require(player_file, observers, pattern, message)

    if (root / packet_file).is_file():
        packet = (root / packet_file).read_text()
        require(
            packet_file, packet,
            r'(?s)get\("bootstrap"\)\s*\{[^}]*guard[^}]+\}\s+self\.loadingBootstrap\s*=\s*false\s+do\s*\{',
            "clear loadingBootstrap before handling either result, even if AVFoundation cancelled every request",
        )

    web_file = Path("apps/web/src/MainApp.tsx")
    if (root / web_file).is_file():
        require(
            web_file, (root / web_file).read_text(),
            r"const nativeAudio\s*=.*nativeAudioFailedBook\s*!==\s*playbackBookId",
            "limit HTML fallback to the failed book instead of disabling native playback for the page",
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
        *check_case_distinct_module_names(root),
        *check_no_cross_crate_path_includes(root),
        *check_rust_crates_deny_allow_attributes(root),
        *check_server_config_parity(root),
        *check_mapping_revision_literal(root),
        *check_playback_speed_parity(root),
        *check_native_streaming_boundaries(root),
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
