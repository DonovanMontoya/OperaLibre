import unittest
from datetime import datetime, timezone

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

    def get(self, path):
        if path.startswith("actions/runs?"):
            self.assertIn("created=%3E%3D2026-12-25T01:00:00Z", path)
            return {"workflow_runs": [self.run]}
        if path.startswith("actions/runs/1/jobs"):
            return {"jobs": self.jobs}
        if path.startswith("check-runs/"):
            return self.notes.get(int(path.split("/")[1]), [])
        if path == "commits/abc/pulls":
            return self.pulls
        if path.startswith("actions/workflows/9/runs?branch=fix%2Fplace&"):
            return {"workflow_runs": [self.run, *self.others]}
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
        self.others = [{"id": 2, "run_number": 51, "status": "completed"}]
        self.assertEqual(self.retried(), [])
        self.others = [{"id": 2, "run_number": 49, "status": "queued"}]
        self.assertEqual(self.retried(), [])
        self.others = [{"id": 2, "run_number": 49, "status": "completed"}]
        self.assertEqual(self.retried(), [1])


if __name__ == "__main__":
    unittest.main()
