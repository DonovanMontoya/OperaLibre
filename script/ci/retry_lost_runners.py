"""Rerun workflow runs that failed only because GitHub found no runner for a job.

Usage: python3 script/ci/retry_lost_runners.py [--dry-run]
"""
import json
import subprocess
import sys
from datetime import datetime, timedelta, timezone
from urllib.parse import quote

LOST = "was not acquired by Runner"
# Fails whenever a job it needs did not succeed, so it says nothing by itself.
SUMMARY_JOB = "macOS app (Swift)"
MAX_ATTEMPTS = 3
WINDOW = timedelta(hours=6)


def api(path):
    return json.loads(subprocess.check_output(["gh", "api", "repos/{owner}/{repo}/" + path]))


def rerun(run_id):
    subprocess.run(["gh", "api", "-X", "POST", f"repos/{{owner}}/{{repo}}/actions/runs/{run_id}/rerun-failed-jobs"],
                   check=True, stdout=subprocess.DEVNULL)


def lost_runner(job, get):
    if job["conclusion"] != "cancelled" or job["runner_name"]:
        return False
    return any(LOST in (note["message"] or "") for note in get(f"check-runs/{job['id']}/annotations"))


def only_lost_runners(run, get):
    jobs = get(f"actions/runs/{run['id']}/jobs?per_page=100")["jobs"]
    unfinished = [job for job in jobs if job["conclusion"] not in ("success", "skipped") and job["name"] != SUMMARY_JOB]
    return bool(unfinished) and all(lost_runner(job, get) for job in unfinished)


def still_wanted(run, get):
    if run["event"] == "pull_request":
        pulls = get(f"commits/{run['head_sha']}/pulls")
        if not any(pull["state"] == "open" and pull["head"]["sha"] == run["head_sha"] for pull in pulls):
            return False
    # Rerunning beside another run could cancel it: both can share a concurrency group.
    runs = f"actions/workflows/{run['workflow_id']}/runs"
    same_branch = get(f"{runs}?branch={quote(run['head_branch'], safe='')}&per_page=30")["workflow_runs"]
    if any(other["run_number"] > run["run_number"] or other["status"] != "completed"
           for other in same_branch if other["id"] != run["id"]):
        return False
    if run["event"] == "pull_request":
        return True
    # Releases and the docs site have one group for every branch.
    return not any(other["status"] != "completed" and other["event"] != "pull_request"
                   for other in get(f"{runs}?per_page=100")["workflow_runs"] if other["id"] != run["id"])


def failed_runs(get, now):
    since = (now - WINDOW).strftime("%Y-%m-%dT%H:%M:%SZ")
    found, page = [], 1
    while True:
        runs = get(f"actions/runs?status=failure&created=%3E%3D{since}&per_page=100&page={page}")["workflow_runs"]
        found += runs
        if len(runs) < 100:
            return found
        page += 1


def runs_to_retry(get, now):
    return [run for run in failed_runs(get, now)
            if run["run_attempt"] < MAX_ATTEMPTS and only_lost_runners(run, get) and still_wanted(run, get)]


if __name__ == "__main__":
    dry_run = "--dry-run" in sys.argv[1:]
    found = runs_to_retry(api, datetime.now(timezone.utc))
    for run in found:
        print(f"{'Would rerun' if dry_run else 'Rerunning'} {run['name']} on {run['head_branch']}, "
              f"attempt {run['run_attempt'] + 1}: {run['html_url']}")
        if not dry_run:
            rerun(run["id"])
    if not found:
        print("No run failed only for lack of a runner.")
