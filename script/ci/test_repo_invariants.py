from pathlib import Path
import tempfile
import unittest

from check_repo_invariants import (
    REPO_ROOT,
    check_api_routes_documented,
    check_case_distinct_module_names,
    check_ffmpeg_protocol_whitelist,
    check_mapping_revision_literal,
    check_no_cross_crate_path_includes,
    check_no_forbidden_tracked_files,
    check_no_unannotated_test_sleeps,
    check_playback_speed_parity,
    check_rust_crates_deny_allow_attributes,
    check_server_config_parity,
    check_verification_configs_exist,
    check_web_no_import_cycles,
    check_workflow_action_pinning,
)


def write(root: Path, rel: str, content: str) -> None:
    path = root / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content)


class RepoInvariantTests(unittest.TestCase):
    def test_workflow_action_pinning_rejects_tags_and_allows_shas_and_local_calls(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(
                root,
                ".github/workflows/example.yml",
                "steps:\n"
                "  - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7\n"
                "  - uses: ./.github/workflows/select-checks.yml\n"
                "  - uses: actions/setup-node@v4\n",
            )
            errors = check_workflow_action_pinning(root)
            self.assertEqual(len(errors), 1)
            self.assertIn("actions/setup-node@v4", errors[0])

    def test_reusable_workflows_cannot_inherit_all_secrets(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(root, ".github/workflows/release.yaml",
                  "jobs:\n  release:\n    uses: ./.github/workflows/build-release.yml\n"
                  "    secrets: inherit # includes future secrets\n")
            errors = check_workflow_action_pinning(root)
            self.assertEqual(len(errors), 1)
            self.assertIn("all secrets", errors[0])

    def test_forbidden_tracked_files(self):
        errors = check_no_forbidden_tracked_files(
            REPO_ROOT,
            tracked_files=[
                "server.config.example",
                "server.config",
                "data/operalibre.db",
                "apps/web/dist/index.html",
                "apps/server/src/main.rs",
            ],
        )
        self.assertEqual(len(errors), 3)

    def test_cross_crate_path_includes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "apps/server/Cargo.toml": "",
                "apps/server/src/main.rs": '#[path = "../../shared/update_backups.rs"]\nmod update_backups;\n',
                "apps/server/src/share.rs": '#[path = "share_recovery.rs"]\nmod recovery;\n',
                "apps/server/src/http_tests/mod.rs": '#[path = "../performance_tests.rs"]\nmod performance;\n',
                "apps/desktop/Cargo.toml": "",
                "apps/desktop/src/reader/document.rs": (
                    "use std::io::Cursor;\n"
                    '#[path = "../../../shared/epub_text.rs"]\n'
                    "#[expect(dead_code)]\n"
                    "mod epub;\n"
                ),
                "apps/desktop/src/main.rs": '// #[path = "../../shared/x.rs"] is only a comment\n',
            }
            for rel, content in files.items():
                write(root, rel, content)
            tracked = [*files, "apps/shared/update_backups.rs", "apps/shared/epub_text.rs"]

            errors = check_no_cross_crate_path_includes(root, tracked_files=tracked)

            self.assertEqual(
                errors,
                [
                    "apps/desktop/src/reader/document.rs:2: `#[path]` includes apps/shared/epub_text.rs, "
                    "which is outside the crate at apps/desktop/; move apps/shared/epub_text.rs into a "
                    "crate under crates/ and add it as a path dependency (see crates/m4b-chapters)"
                ],
            )

    def test_cross_crate_include_macro_of_rust_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "apps/server/Cargo.toml": "",
                "apps/server/src/alignment/epub.rs": 'include!("../../../shared/epub_text.rs");\n',
                "apps/server/src/local.rs": 'include!("generated.rs");\n',
                "apps/server/src/data.rs": (
                    'const A: &str = include_str!("../../../shared/epub_text.rs");\n'
                    'const B: &[u8] = include_bytes!("../../../release/x.rs");\n'
                    '// include!("../../shared/commented.rs");\n'
                ),
            }
            for rel, content in files.items():
                write(root, rel, content)

            errors = check_no_cross_crate_path_includes(root, tracked_files=list(files))

            self.assertEqual(
                errors,
                [
                    "apps/server/src/alignment/epub.rs:1: `include!` includes apps/shared/epub_text.rs, "
                    "which is outside the crate at apps/server/; move apps/shared/epub_text.rs into a "
                    "crate under crates/ and add it as a path dependency (see crates/m4b-chapters)"
                ],
            )

    def test_cross_crate_path_include_allowlist_is_keyed_by_including_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(root, "apps/desktop/Cargo.toml", "")
            write(root, "apps/desktop/src/main.rs", '#[path = "../../shared/update_backups.rs"]\nmod b;\n')
            errors = check_no_cross_crate_path_includes(
                root, tracked_files=["apps/desktop/Cargo.toml", "apps/desktop/src/main.rs"]
            )
            self.assertEqual(len(errors), 1)
            self.assertIn("apps/desktop/src/main.rs:1:", errors[0])

    def test_cross_crate_includes_split_across_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "apps/server/Cargo.toml": "",
                "apps/server/src/main.rs": (
                    "/* a block comment\n"
                    "   spanning two lines */\n"
                    "include!(\n"
                    '    "../../shared/example.rs"\n'
                    ");\n"
                    "#[\n"
                    '    path = "../../shared/other.rs"\n'
                    "]\n"
                    "mod other;\n"
                ),
            }
            for rel, content in files.items():
                write(root, rel, content)

            errors = check_no_cross_crate_path_includes(root, tracked_files=list(files))

            self.assertEqual([error.split(" includes ")[0] for error in errors], [
                "apps/server/src/main.rs:3: `include!`",
                "apps/server/src/main.rs:6: `#[path]`",
            ])

    def test_cross_crate_includes_in_raw_strings_cfg_attr_and_other_delimiters(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "apps/server/Cargo.toml": "",
                "apps/server/src/main.rs": (
                    '#[path = r"../../shared/raw.rs"]\n'
                    "mod raw;\n"
                    'include!(r#"../../shared/hashed.rs"#);\n'
                    '#[cfg_attr(all(unix, test), path = "../../shared/cfg.rs")]\n'
                    "mod cfg;\n"
                    'include! { "../../shared/brace.rs" }\n'
                    'std::include!["../../shared/bracket.rs"];\n'
                    "#[cfg_attr(test, derive(Debug))]\n"
                    '#[cfg_attr(test, path = "local.rs")]\n'
                    "mod local;\n"
                    'const T: &str = include!("../../shared/data.txt");\n'
                ),
            }
            for rel, content in files.items():
                write(root, rel, content)

            errors = check_no_cross_crate_path_includes(root, tracked_files=list(files))

            self.assertEqual([error.split(", which")[0] for error in errors], [
                "apps/server/src/main.rs:1: `#[path]` includes apps/shared/raw.rs",
                "apps/server/src/main.rs:3: `include!` includes apps/shared/hashed.rs",
                "apps/server/src/main.rs:4: `#[path]` includes apps/shared/cfg.rs",
                "apps/server/src/main.rs:6: `include!` includes apps/shared/brace.rs",
                "apps/server/src/main.rs:7: `include!` includes apps/shared/bracket.rs",
            ])

    def test_cross_crate_includes_via_manifest_dir_and_with_inner_comments(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "apps/server/Cargo.toml": "",
                "apps/server/src/main.rs": (
                    'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../shared/", "manifest.rs"));\n'
                    'include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/generated.rs"));\n'
                    'include!(concat!(env!("OUT_DIR"), "/bindings.rs"));\n'
                    '#[/* note */ path = "../../shared/commented.rs"]\n'
                    "mod commented;\n"
                    'include!(/* note */ "../../shared/inner.rs" // trailing\n'
                    ");\n"
                ),
                # Each file holds one include, so nothing else gets it past the prefilter.
                "apps/server/src/attr.rs": '#[path /* why */ = "../../shared/between.rs"]\nmod between;\n',
                "apps/server/src/macro.rs": 'include /* a */ ! /* b */ ("../../shared/split.rs");\n',
            }
            for rel, content in files.items():
                write(root, rel, content)

            errors = check_no_cross_crate_path_includes(root, tracked_files=list(files))

            self.assertEqual([error.split(", which")[0] for error in errors], [
                "apps/server/src/main.rs:1: `include!` includes apps/shared/manifest.rs",
                "apps/server/src/main.rs:4: `#[path]` includes apps/shared/commented.rs",
                "apps/server/src/main.rs:6: `include!` includes apps/shared/inner.rs",
                "apps/server/src/attr.rs:1: `#[path]` includes apps/shared/between.rs",
                "apps/server/src/macro.rs:1: `include!` includes apps/shared/split.rs",
            ])

    def test_cross_crate_includes_decode_string_escapes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "apps/server/Cargo.toml": "",
                "apps/server/src/main.rs": (
                    '#[path = "\\x2e\\x2e/\\x2e\\x2e/shared/hex.rs"]\n'
                    "mod hex;\n"
                    'include!("\\u{2e}\\u{2E}/../shared/\\\n'
                    '    unicode.rs");\n'
                    '#[path = r"\\x2e\\x2e/raw.rs"]\n'
                    "mod raw;\n"
                ),
            }
            for rel, content in files.items():
                write(root, rel, content)

            errors = check_no_cross_crate_path_includes(root, tracked_files=list(files))

            self.assertEqual([error.split(", which")[0] for error in errors], [
                "apps/server/src/main.rs:1: `#[path]` includes apps/shared/hex.rs",
                "apps/server/src/main.rs:3: `include!` includes apps/shared/unicode.rs",
            ])

    def test_cross_crate_includes_ignore_comments_and_strings(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = {
                "apps/server/Cargo.toml": "",
                "apps/server/src/main.rs": (
                    "/*\n"
                    '#[path = "../../shared/block.rs"]\n'
                    "/* nested */\n"
                    'include!("../../shared/block.rs");\n'
                    "*/\n"
                    "const RAW: &str = r#\"\n"
                    '#[path = "../../shared/raw.rs"]\n'
                    'include!("../../shared/raw.rs");\n'
                    '"#;\n'
                    'const PLAIN: &str = "#[path = \\"../../shared/plain.rs\\"] include!(\\"../../x.rs\\")";\n'
                    '// #[path = "../../shared/line.rs"]\n'
                    '#[path = "../../shared/real.rs"]\n'
                    "mod real;\n"
                ),
            }
            for rel, content in files.items():
                write(root, rel, content)

            errors = check_no_cross_crate_path_includes(root, tracked_files=list(files))

            self.assertEqual(len(errors), 1)
            self.assertTrue(
                errors[0].startswith("apps/server/src/main.rs:12: `#[path]` includes apps/shared/real.rs,"),
                errors[0],
            )

    def test_case_distinct_module_names_flags_import_stems_that_differ_only_by_case(self):
        errors = check_case_distinct_module_names(
            REPO_ROOT,
            tracked_files=[
                "apps/web/src/PopOutPlayer.tsx",
                "apps/web/src/popOutPlayer.ts",
                "apps/web/src/popOutPlayer.css",
                "apps/web/src/Settings/index.tsx",
                "apps/web/src/settings.ts",
                "apps/web/src/other/popOutPlayer.ts",
                "apps/web/src/Gifts/index.ts",
                "apps/web/src/gifts/index.tsx",
            ],
        )
        self.assertEqual(len(errors), 4)
        self.assertIn(
            "apps/web/src/PopOutPlayer.tsx and apps/web/src/popOutPlayer.ts resolve to the same module "
            "on case-insensitive filesystems (macOS); rename one so the names differ by more than case",
            errors,
        )
        self.assertTrue(any("apps/web/src/Settings/ and apps/web/src/settings.ts" in e for e in errors))
        self.assertTrue(any("apps/web/src/Gifts/ and apps/web/src/gifts/" in e for e in errors))
        self.assertTrue(any("apps/web/src/Gifts/index.ts and apps/web/src/gifts/index.tsx" in e for e in errors))

    def test_case_distinct_module_names_allows_assets_and_same_stem_modules(self):
        errors = check_case_distinct_module_names(
            REPO_ROOT,
            tracked_files=[
                "apps/web/src/GiftScreen.tsx",
                "apps/web/src/giftScreen.css",
                "apps/web/src/Wrapped.tsx",
                "apps/web/src/wrapped.css",
                "apps/web/src/player.ts",
                "apps/web/src/player.test.ts",
                "apps/web/src/player.tsx",
            ],
        )
        self.assertEqual(errors, [])

    def test_case_distinct_module_names_flags_paths_equal_ignoring_case(self):
        errors = check_case_distinct_module_names(
            REPO_ROOT,
            tracked_files=["docs/README.md", "docs/readme.md", "apps/web/src/a.ts", "apps/web/src/A.ts"],
        )
        self.assertEqual(len(errors), 2)
        self.assertTrue(all("differ only by case" in e for e in errors))
        self.assertTrue(any("apps/web/src/A.ts and apps/web/src/a.ts" in e for e in errors))

    def test_rust_crates_deny_allow_attributes(self):
        policy = '[lints.clippy]\nallow_attributes = "deny"\nallow_attributes_without_reason = { level = "deny", priority = 1 }\n'
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(root, "crates/ok/Cargo.toml", '[package]\nname = "ok"\n\n' + policy)
            write(root, "crates/bare/Cargo.toml", '[package]\nname = "bare"\n')
            write(
                root,
                "crates/half/Cargo.toml",
                '[package]\nname = "half"\n\n[lints.clippy]\nallow_attributes = "deny"\n',
            )
            write(
                root,
                "crates/warn/Cargo.toml",
                '[package]\nname = "warn"\n\n[lints.clippy]\nallow_attributes = "warn"\n'
                'allow_attributes_without_reason = "deny"\n',
            )
            write(root, "Cargo.toml", '[workspace]\nmembers = []\n')
            errors = check_rust_crates_deny_allow_attributes(
                root,
                tracked_files=[
                    "Cargo.toml",
                    "crates/ok/Cargo.toml",
                    "crates/bare/Cargo.toml",
                    "crates/half/Cargo.toml",
                    "crates/warn/Cargo.toml",
                ],
            )
        self.assertEqual(len(errors), 3)
        self.assertTrue(errors[0].startswith("crates/bare/Cargo.toml: add [lints.clippy]"))
        self.assertIn("missing: allow_attributes, allow_attributes_without_reason", errors[0])
        self.assertTrue(errors[1].startswith("crates/half/Cargo.toml: add [lints.clippy]"))
        self.assertIn("missing: allow_attributes_without_reason)", errors[1])
        self.assertIn('#[expect(lint, reason = "...")]', errors[1])
        self.assertTrue(errors[2].endswith("(missing: allow_attributes)"))

    def test_server_config_parity_catches_unknown_template_key_and_undocumented_key(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(
                root,
                "apps/server/src/config.rs",
                'let allowed_keys = ["port", "undocumented_key"];\n',
            )
            write(root, "server.config.example", "port = 4920\n# bogus_key = 1\n")
            write(root, "docs/configuration.md", "| `port` | Port |\n")
            errors = check_server_config_parity(root)
            self.assertEqual(len(errors), 2)
            self.assertTrue(any("bogus_key" in e for e in errors))
            self.assertTrue(any("undocumented_key" in e for e in errors))

    def test_mapping_revision_must_be_positive_integer_literal(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(root, "apps/server/crates/alignment/src/lib.rs", "pub const MAPPING_REVISION: u32 = 0;\n")
            self.assertEqual(len(check_mapping_revision_literal(root)), 1)
            write(root, "apps/server/crates/alignment/src/lib.rs", "pub const MAPPING_REVISION: u32 = 2;\n")
            self.assertEqual(check_mapping_revision_literal(root), [])

    def test_playback_speed_parity_catches_drift(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(root, "apps/web/src/playbackSpeed.ts", "export const PLAYBACK_SPEED_PRESETS = [0.75, 1, 1.5] as const;\n")
            write(root, "apps/web/ios/App/App/CarPlayCoordinator.swift", "static let playbackRates: [Double] = [1, 1.5, 2]\n")
            self.assertEqual(len(check_playback_speed_parity(root)), 1)

    def test_ffmpeg_whitelist_check_flags_missing_options(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(
                root,
                "apps/server/crates/audio/src/faststart.rs",
                'fn run(ffmpeg: &str) { let _ = Command::new(ffmpeg).arg("-i").arg("a.mp3"); }\n',
            )
            self.assertEqual(len(check_ffmpeg_protocol_whitelist(root)), 1)
            write(
                root,
                "apps/server/crates/audio/src/faststart.rs",
                'fn run(ffmpeg: &str) { let _ = Command::new(ffmpeg).args(FFMPEG_TRACK_INPUT_OPTIONS).arg("a.mp3"); }\n',
            )
            self.assertEqual(check_ffmpeg_protocol_whitelist(root), [])

    def test_ffmpeg_whitelist_check_scopes_cfg_test_to_marked_item(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(
                root,
                "apps/server/src/media.rs",
                '#[cfg(test)]\n'
                'fn test_helper(ffmpeg: &str) {\n'
                '    let _ = Command::new(ffmpeg).arg("-version");\n'
                '}\n'
                '\n'
                'fn prod_run(ffmpeg: &str) {\n'
                '    let _ = Command::new(ffmpeg).arg("-i").arg("a.mp3");\n'
                '}\n',
            )
            errors = check_ffmpeg_protocol_whitelist(root)
            self.assertEqual(len(errors), 1)
            self.assertIn("media.rs:7:", errors[0])

    def test_unannotated_playwright_sleep_fails_and_annotated_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(root, "apps/web/test/a.spec.ts", "await page.waitForTimeout(500);\n")
            self.assertEqual(len(check_no_unannotated_test_sleeps(root)), 1)
            write(
                root,
                "apps/web/test/a.spec.ts",
                "// allow-sleep: gesture timing\nawait page.waitForTimeout(50);\n",
            )
            self.assertEqual(check_no_unannotated_test_sleeps(root), [])

    def test_web_import_cycle_detection_flags_value_cycles_and_allows_type_imports(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(root, "apps/web/src/a.ts", 'import { b } from "./b.ts";\nexport const a = () => b();\n')
            write(root, "apps/web/src/b.ts", 'import { a } from "./a.ts";\nexport const b = () => a();\n')
            errors = check_web_no_import_cycles(root)
            self.assertEqual(len(errors), 1)
            self.assertIn("a -> b -> a", errors[0])
            write(root, "apps/web/src/b.ts", 'import type { A } from "./a.ts";\nexport const b = 1;\n')
            self.assertEqual(check_web_no_import_cycles(root), [])
            write(
                root,
                "apps/web/src/b.ts",
                'import { type A, type A2 as Alias } from "./a.ts";\n'
                'export { type A } from "./a.ts";\n'
                'export const b = 1;\n',
            )
            self.assertEqual(check_web_no_import_cycles(root), [])
            write(
                root,
                "apps/web/src/b.ts",
                'import { type A, a } from "./a.ts";\nexport const b = () => a();\n',
            )
            self.assertEqual(len(check_web_no_import_cycles(root)), 1)

    def test_api_routes_documented_catches_undocumented_route_and_ignores_cfg_test(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(
                root,
                "apps/server/src/app.rs",
                'Router::new()\n'
                '  .route("/api/books/{book_id}/progress", get(get_progress))\n'
                '  .route("/api/books/{book_id}/progress/reset", post(reset_progress))\n'
                '  .route(\n'
                '      "/api/update/channel",\n'
                '      get(get_channel),\n'
                '  );\n'
                '#[cfg(test)]\n'
                'let test_only = Router::new().route(\n'
                '    "/api/test-only",\n'
                '    get(ok),\n'
                ');\n'
                'let after_test = Router::new().route(\n'
                '    "/api/library/migration",\n'
                '    get(migration_status),\n'
                ');\n',
            )
            write(
                root,
                "docs/api.md",
                "| `GET` | `/api/books/{book_id}/progress` | Read |\n"
                "| `GET` | `/api/library/migration` | Status |\n",
            )
            errors = check_api_routes_documented(root)
            self.assertEqual(len(errors), 2)
            self.assertTrue(any("/api/books/{book_id}/progress/reset" in e for e in errors))
            self.assertTrue(any("/api/update/channel" in e for e in errors))

    def test_verification_configs_exist_catches_missing_cfg(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            write(root, "verification/progress-replay/ProgressReplay.tla", "")
            write(
                root,
                "verification/run.sh",
                'checks=(\n  "progress-replay/ProgressReplay.tla|explicit-reset.cfg|pass"\n)\n',
            )
            errors = check_verification_configs_exist(root)
            self.assertEqual(len(errors), 1)
            self.assertIn("explicit-reset.cfg", errors[0])
