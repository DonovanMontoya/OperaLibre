from pathlib import Path
import re
import unittest
from unittest.mock import patch
from select_checks import BOOKPLAYER_INPUTS, CHECKS, FORMAL_INPUTS, STANDALONE_WORKFLOWS, VERSION_FILES, only_package_version, select, select_revision


class SelectionTests(unittest.TestCase):
    def test_docs_only(self):
        self.assertEqual(select(['docs/api.md', 'README.md', 'CHANGELOG.md']), set())

    def test_unknown_and_shared_inputs_fail_open(self):
        for path in ['new-area/file', 'package-lock.json', 'script/test_car_artwork.py', '.github/workflows/ci.yml']:
            with self.subTest(path=path):
                self.assertEqual(select([path]), CHECKS)

    def test_blood_versions_have_their_own_workflows(self):
        for path in ['apps/server-blood/server/version.blood', 'apps/web-blood/build.sh', 'apps/android-blood/app/build.sh',
                     'addons/readalong-sync-blood/sync/main.blood', 'share-broker-blood/build.sh', 'script-blood/tools/main.blood']:
            with self.subTest(path=path):
                self.assertEqual(select([path]), set())
                self.assertEqual(select([path, 'apps/launcher/src/main.rs']), {'launcher', 'web'})
        for path in ['script/ci/link_blood.py', '.github/workflows/blood-server.yml', 'apps/server-blood', 'new-blood/file']:
            with self.subTest(path=path):
                self.assertEqual(select([path]), CHECKS)

    def test_server_contract_and_playback(self):
        self.assertTrue({'server', 'server_windows', 'bookplayer', 'playback', 'web'} <= select(['apps/server/src/http.rs']))

    def test_pull_requests_run_bookplayer_only_for_code_it_reaches(self):
        for path in BOOKPLAYER_INPUTS:
            with self.subTest(path=path):
                self.assertIn('bookplayer', select([path], pull_request=True))
        others = ['apps/server/src/share.rs', 'apps/server/src/library/scan.rs', 'apps/server/Cargo.lock',
                  'apps/server/crates/audio/src/lib.rs', 'apps/server/src/http_tests/clips.rs']
        for path in others:
            with self.subTest(path=path):
                self.assertEqual(select([path], pull_request=True), {'server', 'server_windows', 'playback', 'web'})
                self.assertIn('bookplayer', select([path]))
        self.assertIn('bookplayer', select([*others, 'apps/server/src/abs.rs'], pull_request=True))
        for path in ['script/test-bookplayer-compat.swift', 'script/test-bookplayer-compat.py',
                     '.github/workflows/ci.yml', 'new-area/file']:
            with self.subTest(path=path):
                self.assertEqual(select([path], pull_request=True), CHECKS)

    def test_bookplayer_inputs_cover_its_routes(self):
        root = Path(__file__).resolve().parents[2]
        for path in BOOKPLAYER_INPUTS:
            self.assertTrue((root / path).is_file(), path)
        sources = {path.relative_to(root).as_posix(): path.read_text(encoding='utf-8')
                   for path in (root / 'apps/server/src').rglob('*.rs')}
        self.assertIn('fn bookplayer_live_contract()', ''.join(sources[path] for path in BOOKPLAYER_INPUTS))
        routes = re.findall(r'\.route\(\s*"(/abs/[^"]*|/api/opds[^"]*)",\s*\w+\((\w+)\)',
                            sources['apps/server/src/app.rs'])
        self.assertGreater(len(routes), 15)
        for route, handler in routes:
            if route.endswith('/cover'):
                continue  # The contract test does not fetch artwork.
            files = {path for path, source in sources.items()
                     if re.search(rf'^pub(?:\(\w+\))? async fn {handler}\b', source, re.MULTILINE)}
            with self.subTest(route=route, handler=handler):
                self.assertTrue(files)
                self.assertLessEqual(files, BOOKPLAYER_INPUTS)

    def test_standalone_workflows_do_not_run_everything(self):
        workflows = Path(__file__).resolve().parents[2] / '.github/workflows'
        for path in STANDALONE_WORKFLOWS:
            with self.subTest(path=path):
                # Never empty: that would skip the audits this may be changing.
                self.assertEqual(select([path]), {'web'})
                source = (workflows / path.rsplit('/', 1)[-1]).read_text(encoding='utf-8')
                self.assertNotIn('workflow_call', source)
        self.assertEqual(select(['.github/workflows/security.yml', 'new-area/file']), CHECKS)
        self.assertEqual(select(['.github/workflows/docs.yml', 'apps/web/ios/App/App/CarLibrary.swift']),
                         {'apple', 'carplay', 'web'})

    def test_core_workflows_and_scripts_run_everything(self):
        names = ['ci', 'select-checks', 'codeql', 'follow-along', 'build-release', 'release', 'docker-image',
                 'blood-readalong', 'upgrade-tests', 'some-new-workflow']
        for path in [*(f'.github/workflows/{name}.yml' for name in names), 'script/ci/select_checks.py',
                     'script/ci/reuse_mac_checks.py', 'script/ci/retry_lost_runners.py', '.github/dependabot.yml']:
            with self.subTest(path=path):
                self.assertEqual(select([path], pull_request=True), CHECKS)

    def test_follow_along_setup_node_runs_only_when_installing(self):
        root = Path(__file__).resolve().parents[2]
        workflow = (root / '.github/workflows/follow-along.yml').read_text(encoding='utf-8')
        portable = workflow.split('\n  portable:\n')[1].split('\n  audio:\n')[0]
        steps = re.split(r'^      - ', portable, flags=re.MULTILINE)
        setup = next(step for step in steps if step.startswith('uses: actions/setup-node@'))
        install = next(step for step in steps if step.startswith('run: npm ci\n'))
        condition = "        if: needs.changes.outputs.server_rust_only_pr != 'true'"
        self.assertIn(condition, install)
        self.assertIn(condition, setup)

    def test_browser_shards_only_need_browser_inputs(self):
        for path in ['apps/server/src/http.rs', 'apps/launcher/src/main.rs',
                     'apps/web/ios/App/App/CarLibrary.swift', 'apps/web/android/build.gradle',
                     'share-broker/src/index.ts']:
            with self.subTest(path=path):
                self.assertIn('web', select([path]))
                self.assertNotIn('web_lifecycle', select([path]))
        for path in ['apps/web/test/lifecycle/player.spec.ts', 'apps/web/playwright.lifecycle.config.ts',
                     'apps/web/vite.config.ts', 'package-lock.json', 'new-area/file']:
            with self.subTest(path=path):
                self.assertIn('web_lifecycle', select([path]))

    def test_web_reaches_packaged_android(self):
        self.assertEqual(select(['apps/web/src/App.tsx']), {'web', 'web_lifecycle', 'playback', 'android'})

    def test_native_checks_remain_separate(self):
        self.assertEqual(select(['apps/web/ios/App/App/CarLibrary.swift']), {'apple', 'carplay', 'web'})
        for path in ['apps/macos/Sources/App.swift', 'Package.swift', 'Package.resolved']:
            with self.subTest(path=path):
                self.assertEqual(select([path]), {'apple', 'mac_host'})
                self.assertEqual(select([path, 'apps/web/ios/App/App/CarLibrary.swift']),
                                 {'apple', 'mac_host', 'carplay', 'web'})

    def test_mixed_changes_union_coverage(self):
        self.assertEqual(select(['docs/api.md', 'apps/launcher/src/main.rs', 'apps/web/src/App.tsx']), {'launcher', 'server_windows', 'web', 'web_lifecycle', 'playback', 'android'})

    def test_formal_inputs_match_the_model_coverage_record(self):
        model = (Path(__file__).resolve().parents[2] / 'verification/progress-replay/ProgressReplay.tla').read_text()
        covered = {path for path in re.findall(r'apps/[\w/.-]+\.(?:rs|ts)', model)}
        self.assertEqual(covered, FORMAL_INPUTS)

    def test_formal_models_run_for_the_model_and_the_code_it_describes(self):
        self.assertEqual(select(['verification/run.sh', 'verification/progress-replay/current.cfg']), {'formal'})
        for path in FORMAL_INPUTS:
            with self.subTest(path=path):
                self.assertIn('formal', select([path]))
        self.assertEqual(select(['apps/web/src/usePlaybackRestore.ts']), {'web', 'web_lifecycle', 'playback', 'android', 'formal'})
        self.assertNotIn('formal', select(['apps/server/src/http.rs']))

    def test_gift_contract_inputs_run_the_server_job(self):
        root = Path(__file__).resolve().parents[2]
        workflow = (root / '.github/workflows/ci.yml').read_text(encoding='utf-8')
        server = workflow.split('\n  server:\n')[1].split('\n  server-windows:\n')[0]
        pending = [root / path for path in re.findall(r'apps/web/test/\S+\.test\.ts', server)]
        self.assertTrue(pending)
        archive = (root / 'script/test_gift_server_archive.mjs').read_text(encoding='utf-8')
        native = re.findall(r'apps/web/android/[\w/.-]+\.java', archive)
        self.assertTrue(native)
        # Follow runtime imports so a new shared dependency cannot be missed.
        inputs = set(native) | {'apps/web/test/giftLocalReader.browser.mjs',
                                'apps/web/test/gift-local-reader.tsx'}
        while pending:
            source = pending.pop().resolve()
            path = source.relative_to(root).as_posix()
            if path in inputs:
                continue
            inputs.add(path)
            for name in re.findall(r'^(?:import|export)\s+(?!type\b)(?:[^;"\']*?\sfrom\s+)?["\'](\.{1,2}/[^"\']+)["\']',
                                   source.read_text(encoding='utf-8'), re.MULTILINE):
                target = source.parent / name
                pending.append(target if target.suffix else target.with_suffix('.ts'))
        self.assertIn('apps/web/src/giftSelectionModel.ts', inputs)
        for path in inputs:
            with self.subTest(path=path):
                self.assertIn('server', select([path]))
        self.assertEqual(select(['apps/web/src/giftSelectionModel.ts']),
                         {'server', 'web', 'web_lifecycle', 'playback', 'android'})
        for path in ['apps/web/src/App.tsx', 'apps/web/android/build.gradle']:
            with self.subTest(path=path):
                self.assertNotIn('server', select([path]))

    def test_changelog_does_not_hide_code_changes(self):
        self.assertEqual(select(['CHANGELOG.md', 'apps/web/src/App.tsx']), {'web', 'web_lifecycle', 'playback', 'android'})

    def test_independent_subprojects_do_not_trigger_unrelated_jobs(self):
        self.assertEqual(select(['com-operalibre-site/public/app.js']), set())
        self.assertEqual(select(['addons/readalong-sync/recognize.mjs']), set())
        self.assertEqual(select(['share-broker/src/index.ts']), {'web', 'server'})


class PackageVersionTests(unittest.TestCase):
    def fixture(self, path, name):
        if path.endswith('.toml'):
            return (f'[package]\nname = "{name}"\nversion = "0.5.4"\n'
                    'edition = "2024"\nautobins = true\n[dependencies]\nexample = "1.0"\n')
        return ('version = 4\n[[package]]\nname = "example"\nversion = "1.0.0"\n'
                'checksum = "original"\n[[package]]\n'
                f'name = "{name}"\nversion = "0.5.4"\ndependencies = ["example"]\n')

    def test_server_rust_only_requires_the_full_diff(self):
        manifest = 'apps/server/Cargo.toml'
        before = self.fixture(manifest, 'operalibre-server').encode()
        after = before.replace(b'0.5.4', b'0.5.5')

        def rust_only(*paths):
            diff = b''.join(path.encode() + b'\0' for path in paths)
            with patch('subprocess.check_output', side_effect=[b'ancestor', diff, before, after]):
                _, result = select_revision('base', 'head')
            return result

        src = 'apps/server/src/main.rs'
        self.assertTrue(rust_only(src))
        self.assertTrue(rust_only(src, 'apps/server/src/sync/mod.rs'))
        self.assertFalse(rust_only())
        for other in [manifest, 'docs/api.md', 'apps/server/src/data.json',
                      'apps/server/src2/main.rs', 'apps/server/crates/alignment/src/lib.rs',
                      'apps/web/src/App.tsx', '.github/workflows/follow-along.yml',
                      'addons/readalong-sync/recognize.mjs', 'new-area/file']:
            with self.subTest(other=other):
                self.assertFalse(rust_only(src, other))

    def test_pull_request_scope_reaches_the_diff(self):
        for pull_request in (True, False):
            with self.subTest(pull_request=pull_request), \
                    patch('subprocess.check_output', side_effect=[b'ancestor', b'apps/server/src/share.rs\0']):
                selected, _ = select_revision('base', 'head', pull_request=pull_request)
                self.assertEqual('bookplayer' in selected, not pull_request)

    def test_own_stable_version_only(self):
        for path, name in VERSION_FILES.items():
            with self.subTest(path=path):
                before = self.fixture(path, name)
                after = before.replace('"0.5.4"', '"0.5.5"')
                self.assertTrue(only_package_version(path, before, after))

    def test_dependency_and_build_changes_still_need_checks(self):
        for path, name in VERSION_FILES.items():
            before = self.fixture(path, name)
            version_bump = before.replace('"0.5.4"', '"0.5.5"')
            if path.endswith('.toml'):
                changes = [('"1.0"', '"2.0"'), ('"2024"', '"2021"'),
                           ('autobins = true', 'autobins = 1'),
                           ('[dependencies]', '[build-dependencies]')]
            else:
                changes = [('"1.0.0"', '"2.0.0"'), ('"original"', '"changed"'),
                           ('["example"]', '[]'), ('version = 4', 'version = 3')]
            for old, new in changes:
                with self.subTest(path=path, change=old):
                    self.assertFalse(only_package_version(path, before, version_bump.replace(old, new)))

    def test_unrecognized_or_malformed_versions_still_need_checks(self):
        path = 'apps/server/Cargo.toml'
        before = self.fixture(path, 'operalibre-server')
        for after in ['', 'invalid TOML', before.replace('0.5.4', '0.5.5-nightly.1'),
                      before.replace('version = "0.5.4"', ''),
                      before.replace('operalibre-server', 'other-package')]:
            with self.subTest(after=after):
                self.assertFalse(only_package_version(path, before, after))
        self.assertFalse(only_package_version('other/Cargo.toml', before, before))

    def test_lockfile_must_have_exactly_one_own_package(self):
        path = 'apps/launcher/Cargo.lock'
        before = self.fixture(path, 'operalibre-launcher')
        for after in [before.replace('operalibre-launcher', 'other-package'),
                      before + '[[package]]\nname = "operalibre-launcher"\nversion = "0.5.5"\n']:
            with self.subTest(after=after):
                self.assertFalse(only_package_version(path, before, after))

    def test_leading_zero_versions_keep_cargo_checks(self):
        for path, name in VERSION_FILES.items():
            before = self.fixture(path, name)
            for version in ['00.5.4', '0.05.4', '0.5.04']:
                with self.subTest(path=path, version=version):
                    self.assertFalse(only_package_version(path, before, before.replace('0.5.4', version)))
            for version in ['0.0.0', '10.50.400']:
                with self.subTest(path=path, version=version):
                    self.assertTrue(only_package_version(path, before, before.replace('0.5.4', version)))
