from datetime import datetime, timezone
from pathlib import Path
import unittest

from retry_lost_runners import runs_to_retry

NOW = datetime(2026, 12, 25, 7, tzinfo=timezone.utc)
NOT_ACQUIRED = "The job was not acquired by Runner of type hosted even after multiple attempts"


def job(id, name, conclusion, runner=""):
    return {"id": id, "name": name, "conclusion": conclusion, "runner_name": runner}


class RetryLostRunnersTests(unittest.TestCase):
    def setUp(self):
        self.run = {"id": 1, "workflow_id": 9, "run_number": 50, "run_attempt": 1, "status": "completed",
                    "event": "pull_request", "head_sha": "abc", "head_branch": "fix/place"}
        self.jobs = [
            job(10, "Web (TypeScript)", "success", "Linux 1"),
            job(11, "Server (Rust)", "skipped"),
            job(12, "iOS simulator tests", "cancelled"),
            job(13, "macOS app (Swift)", "failure", "Linux 2"),
        ]
        self.notes = {12: [{"message": NOT_ACQUIRED}]}
        self.pulls = [{"state": "open", "head": {"sha": "abc"}}]
        self.others = []
        self.other_branches = []
        self.newer_failures = []

    def get(self, path):
        if path.startswith("actions/runs?"):
            self.assertIn("created=%3E%3D2026-12-25T01:00:00Z", path)
            start = (int(path.rsplit("=", 1)[1]) - 1) * 100
            return {"workflow_runs": [*self.newer_failures, self.run][start:start + 100]}
        if path.startswith("actions/runs/1/jobs"):
            return {"jobs": self.jobs}
        if path.startswith("check-runs/"):
            return self.notes.get(int(path.split("/")[1]), [])
        if path == "commits/abc/pulls":
            return self.pulls
        if path.startswith("actions/workflows/9/runs?branch=fix%2Fplace&"):
            return {"workflow_runs": [self.run, *self.others]}
        if path == "actions/workflows/9/runs?per_page=100":
            return {"workflow_runs": [self.run, *self.others, *self.other_branches]}
        self.fail(path)

    def retried(self):
        return [run["id"] for run in runs_to_retry(self.get, NOW)]

    def test_lost_runner_is_retried(self):
        self.assertEqual(self.retried(), [1])

    def test_real_failure_is_not_retried(self):
        self.jobs.append(job(14, "Android APK (unsigned)", "failure", "Linux 3"))
        self.assertEqual(self.retried(), [])

    def test_summary_failure_alone_is_not_retried(self):
        del self.jobs[2]
        self.assertEqual(self.retried(), [])

    def test_job_cancelled_by_hand_is_not_retried(self):
        self.notes[12] = [{"message": "The run was canceled by @someone."}]
        self.assertEqual(self.retried(), [])

    def test_stops_after_two_retries(self):
        self.run["run_attempt"] = 2
        self.assertEqual(self.retried(), [1])
        self.run["run_attempt"] = 3
        self.assertEqual(self.retried(), [])

    def test_old_or_merged_pull_request_head_is_not_retried(self):
        self.pulls[0]["head"]["sha"] = "def"
        self.assertEqual(self.retried(), [])
        self.pulls[0] = {"state": "closed", "head": {"sha": "abc"}}
        self.assertEqual(self.retried(), [])

    def test_never_competes_with_another_run(self):
        self.run["event"] = "repository_dispatch"
        self.others = [{"id": 2, "run_number": 51, "status": "completed", "event": "workflow_dispatch"}]
        self.assertEqual(self.retried(), [])
        self.others = [{"id": 2, "run_number": 49, "status": "queued", "event": "workflow_dispatch"}]
        self.assertEqual(self.retried(), [])
        self.others = [{"id": 2, "run_number": 49, "status": "completed", "event": "workflow_dispatch"}]
        self.assertEqual(self.retried(), [1])

    def test_release_waits_for_a_run_on_another_branch(self):
        self.other_branches = [{"id": 3, "run_number": 49, "status": "queued", "event": "workflow_dispatch"}]
        self.assertEqual(self.retried(), [1])
        self.run["event"] = "repository_dispatch"
        self.assertEqual(self.retried(), [])
        # Pull request runs of the same workflow have their own groups.
        self.other_branches[0]["event"] = "pull_request"
        self.assertEqual(self.retried(), [1])

    def test_reads_every_page_of_failures(self):
        self.newer_failures = [{"run_attempt": 3}] * 100
        self.assertEqual(self.retried(), [1])

    def test_scans_when_ci_fails(self):
        workflows = Path(__file__).resolve().parents[2] / '.github/workflows'
        source = (workflows / 'retry-lost-runners.yml').read_text(encoding='utf-8')
        self.assertIn('  workflow_run:\n    workflows: ["CI"]\n    types: [completed]\n', source)
        self.assertTrue((workflows / 'ci.yml').read_text(encoding='utf-8').startswith('name: CI\n'))
        self.assertIn('  schedule:\n', source)
        self.assertIn('  workflow_dispatch:\n', source)
        self.assertIn("    if: github.event_name != 'workflow_run' || "
                      "github.event.workflow_run.conclusion == 'failure'\n", source)
        # workflow_run has a write token, so it must never check out the pull request.
        self.assertNotIn('head_sha', source)
        self.assertNotIn('ref:', source)


if __name__ == "__main__":
    unittest.main()
