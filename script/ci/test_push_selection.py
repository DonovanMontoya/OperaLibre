from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

from select_checks import CHECKS, select_push


class PushSelectionTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.repo = Path(tmp.name)
        self.git('init', '-q')
        self.git('config', 'user.email', 'test@example.org')
        self.git('config', 'user.name', 'Test')
        self.base = self.commit('README.md')

    def git(self, *args):
        return subprocess.check_output(['git', *args], cwd=self.repo, text=True).strip()

    def commit(self, name):
        path = self.repo / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.touch()
        self.git('add', name)
        self.git('commit', '-qm', name)
        return self.git('rev-parse', 'HEAD')

    def selected(self, base, head):
        with patch.dict('os.environ', GIT_DIR=str(self.repo / '.git')):
            return select_push(base, head)

    def test_includes_earlier_commits_in_the_push(self):
        self.commit('apps/launcher/src/main.rs')
        head = self.commit('apps/web/android/example.java')
        self.assertEqual(self.selected(self.base, head), {'launcher', 'server', 'server_windows', 'web', 'android'})

    def test_web_gift_change_runs_server_contracts(self):
        head = self.commit('apps/web/src/giftSelectionModel.ts')
        self.assertIn('server', self.selected(self.base, head))

    def test_any_server_change_runs_bookplayer_on_main(self):
        head = self.commit('apps/server/src/share.rs')
        self.assertIn('bookplayer', self.selected(self.base, head))

    def test_docs_and_unknown_files(self):
        docs = self.commit('docs/example.md')
        self.assertEqual(self.selected(self.base, docs), set())
        self.assertEqual(self.selected(docs, self.commit('new-area/file')), CHECKS)

    def test_new_or_rewritten_branch_and_default_callers_run_everything(self):
        old = self.commit('apps/server/src/main.rs')
        self.git('checkout', '-q', self.base)
        head = self.commit('docs/example.md')
        for base in (None, '', '0' * 40, old):
            with self.subTest(base=base):
                self.assertEqual(self.selected(base, head), CHECKS)
