import contextlib
import io
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import textwrap
import unittest
from unittest.mock import patch

from reuse_mac_checks import CHECKS_WORKFLOW, JOBS, MAC_HOST_STEPS, main, reusable

ROOT = Path(__file__).resolve().parents[2]
CI = (ROOT / '.github/workflows/ci.yml').read_text(encoding='utf-8')
EVERY = set(JOBS)


def ci_job(name):
    return re.split(r'\n  (?=[\w-]+:\n)', CI.split(f'\n  {name}:\n')[1])[0]


class ReuseTests(unittest.TestCase):
    def setUp(self):
        self.commits = {
            'push': {'tree': {'sha': 'tree'}, 'parents': [{'sha': 'before'}, {'sha': 'head'}]},
            'tested': {'tree': {'sha': 'tree'}, 'parents': []},
            'stale': {'tree': {'sha': 'other-tree'}, 'parents': []},
        }
        self.pulls = [{'number': 7, 'merged_at': '2026-12-28T00:00:00Z', 'merge_commit_sha': 'push',
                       'base': {'ref': 'main'}, 'head': {'sha': 'head'}}]
        self.runs = [self.run_of(1, 'tested')]
        steps = [{'name': name, 'conclusion': 'success'} for name in MAC_HOST_STEPS]
        self.jobs = {1: [{'name': name, 'conclusion': 'success', 'steps': steps} for name in JOBS.values()]}

    def run_of(self, id, commit):
        return {'id': id, 'run_number': id, 'referenced_workflows': [{
            'path': f'owner/repo/{CHECKS_WORKFLOW}@{commit}', 'sha': commit, 'ref': 'refs/pull/7/merge'}]}

    def get(self, path):
        if path.startswith('git/commits/'):
            return self.commits[path.rsplit('/', 1)[1]]
        if path == 'commits/push/pulls':
            return self.pulls
        if path == 'actions/workflows/ci.yml/runs?event=pull_request&head_sha=head&per_page=100':
            return {'workflow_runs': self.runs}
        if match := re.fullmatch(r'actions/runs/(\d+)/jobs\?per_page=100', path):
            return {'jobs': self.jobs[int(match[1])]}
        self.fail(path)

    def found(self, before='before', mac_host=True):
        return reusable('push', before, mac_host, self.get)

    def test_up_to_date_merge_reuses_every_passed_check(self):
        self.assertEqual(self.found(), EVERY)

    def test_only_a_success_counts(self):
        job = self.jobs[1][2]
        for conclusion in ['skipped', 'cancelled', 'failure', 'timed_out', 'neutral', None]:
            with self.subTest(conclusion=conclusion):
                job['conclusion'] = conclusion
                self.assertEqual(self.found(), {'apple', 'carplay'})
        self.jobs[1].remove(job)
        self.assertEqual(self.found(), {'apple', 'carplay'})

    def test_ambiguous_job_name_runs_again(self):
        self.jobs[1].append(self.jobs[1][0])
        self.assertEqual(self.found(), {'carplay', 'bookplayer'})

    def test_merge_of_a_pull_request_behind_main_runs_again(self):
        self.runs = [self.run_of(1, 'stale')]
        self.assertEqual(self.found(), set())

    def test_direct_squash_and_multi_merge_pushes_run_again(self):
        self.assertEqual(self.found(before='older'), set())
        for parents in [['before'], ['before', 'head', 'third'], ['head', 'before'], []]:
            with self.subTest(parents=parents):
                self.commits['push']['parents'] = [{'sha': parent} for parent in parents]
                self.assertEqual(self.found(), set())

    def test_needs_the_merged_pull_request(self):
        for change in [{'merged_at': None}, {'merge_commit_sha': 'other'},
                       {'base': {'ref': 'develop'}}, {'head': {'sha': 'other'}}]:
            with self.subTest(change=change):
                pull = self.pulls[0]
                self.pulls = [{**pull, **change}]
                self.assertEqual(self.found(), set())
                self.pulls = [pull]
        self.pulls = []
        self.assertEqual(self.found(), set())

    def test_needs_the_recorded_merge_commit(self):
        used = self.runs[0]['referenced_workflows'][0]
        other = {**used, 'sha': 'stale'}
        for recorded in [None, [], [{**used, 'ref': 'refs/heads/main'}], [{**used, 'ref': 'refs/pull/8/merge'}],
                         [{**used, 'path': 'owner/repo/.github/workflows/other.yml@tested'}], [used, other]]:
            with self.subTest(recorded=recorded):
                self.runs[0]['referenced_workflows'] = recorded
                self.assertEqual(self.found(), set())

    def test_newest_run_on_the_same_files_decides(self):
        self.runs = [self.run_of(1, 'tested'), self.run_of(3, 'stale'), self.run_of(2, 'tested')]
        self.jobs[2] = [{**job, 'conclusion': 'failure'} for job in self.jobs[1]]
        self.assertEqual(self.found(), set())

    def test_apple_needs_the_mac_host_steps_when_selected(self):
        for conclusion in ['skipped', 'failure', None]:
            with self.subTest(conclusion=conclusion):
                self.jobs[1][0]['steps'] = [{'name': MAC_HOST_STEPS[0], 'conclusion': 'success'},
                                            {'name': MAC_HOST_STEPS[1], 'conclusion': conclusion}]
                self.assertEqual(self.found(), {'carplay', 'bookplayer'})
                self.assertEqual(self.found(mac_host=False), EVERY)

    def outputs(self, get):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / 'output'
            env = {'GITHUB_SHA': 'push', 'PUSH_BASE': 'before', 'GITHUB_OUTPUT': str(path)}
            with patch.dict(os.environ, env), contextlib.redirect_stdout(io.StringIO()):
                main(get)
            return dict(line.split('=') for line in path.read_text().splitlines())

    def test_any_lookup_error_reuses_nothing(self):
        self.assertEqual(self.outputs(self.get), dict.fromkeys(JOBS, 'true'))
        errors = [subprocess.CalledProcessError(1, 'gh'), subprocess.TimeoutExpired('gh', 30), FileNotFoundError('gh')]
        for error in errors:
            with self.subTest(error=error):
                self.assertEqual(self.outputs(lambda path: (_ for _ in ()).throw(error)), dict.fromkeys(JOBS, 'false'))
        self.assertEqual(self.outputs(lambda path: {}), dict.fromkeys(JOBS, 'false'))


class WorkflowTests(unittest.TestCase):
    def test_names_match_the_workflow(self):
        for check, name in JOBS.items():
            with self.subTest(check=check):
                job = ci_job(check)
                self.assertIn(f'\n    name: {name}\n', job)
                self.assertIn('runs-on: macos-', job)
                self.assertIn(f"needs.changes.outputs.{check} == 'true' && needs.reuse.outputs.{check} != 'true'", job)
                self.assertIn('!cancelled()', job)
                self.assertIn(f'{check}: ${{{{ steps.reuse.outputs.{check} }}}}', ci_job('reuse'))
        for step in MAC_HOST_STEPS:
            self.assertIn(f"- name: {step}\n        if: needs.changes.outputs.mac_host == 'true'\n", ci_job('apple'))
        self.assertIn(f'uses: ./{CHECKS_WORKFLOW}\n', ci_job('changes'))
        self.assertIn("github.event_name == 'push'", ci_job('reuse'))

    def summary(self, results, outputs, reused):
        script = textwrap.dedent(ci_job('macos').split("<<'PYTHON'\n")[1].split('PYTHON')[0])
        needs = {'changes': {'result': 'success', 'outputs': outputs},
                 'reuse': {'result': 'success', 'outputs': reused}, **results}
        run = subprocess.run([sys.executable, '-c', script], env={**os.environ, 'RESULTS': json.dumps(needs)},
                             capture_output=True)
        return run.returncode == 0

    def test_summary_accepts_a_skip_only_when_unselected_or_reused(self):
        skipped = {'apple': {'result': 'skipped', 'outputs': {}}}
        failed = {'apple': {'result': 'failure', 'outputs': {}}}
        self.assertTrue(self.summary(skipped, {'apple': 'false'}, {}))
        self.assertTrue(self.summary(skipped, {'apple': 'true'}, {'apple': 'true'}))
        self.assertFalse(self.summary(skipped, {'apple': 'true'}, {}))
        self.assertFalse(self.summary(skipped, {'apple': 'true'}, {'apple': 'false', 'carplay': 'true'}))
        self.assertFalse(self.summary(failed, {'apple': 'true'}, {'apple': 'true'}))
        # A broken lookup is not a failed check.
        self.assertTrue(self.summary({'reuse': {'result': 'failure', 'outputs': {}},
                                      'apple': {'result': 'success', 'outputs': {}}}, {'apple': 'true'}, {}))


if __name__ == '__main__':
    unittest.main()
