"""Find the Mac checks a merged pull request already passed on the pushed files.

A check is reused only when all of this holds:
- the push is one merge commit on top of the previous main, made by merging a
  pull request into main;
- the pull request's CI run for the merged head tested a merge commit with the
  same Git tree as the push, so every file is identical, workflows included;
- that check succeeded there. A skipped, cancelled or unfinished check runs again.

Direct pushes, squashes, rebases, merges of a pull request that was behind main
and any API error reuse nothing, so every selected Mac check runs.
"""
import json
import os
import subprocess

CHECKS_WORKFLOW = '.github/workflows/select-checks.yml'
JOBS = {
    'apple': 'Apple build and policies',
    'carplay': 'iOS simulator tests',
    'bookplayer': 'BookPlayer compatibility',
}
# The Apple job skips these unless the macOS host was selected.
MAC_HOST_STEPS = ('Build macOS host', 'Test macOS release signatures and frontend rollback')


def api(path):
    return json.loads(subprocess.check_output(
        ['gh', 'api', 'repos/{owner}/{repo}/' + path], timeout=30))


def merged_pull(sha, head, get):
    for pull in get(f'commits/{sha}/pulls'):
        if (pull['merged_at'] and pull['merge_commit_sha'] == sha
                and pull['base']['ref'] == 'main' and pull['head']['sha'] == head):
            return pull['number']
    return None


def tested_commit(run, number):
    """Return the merge commit a pull request run checked out.

    The run's head_sha is only the branch tip. GitHub loads a local reusable
    workflow from the commit under test and records that commit here.
    """
    commits = {used['sha'] for used in run.get('referenced_workflows') or []
               if f'/{CHECKS_WORKFLOW}@' in used['path'] and used.get('ref') == f'refs/pull/{number}/merge'}
    return commits.pop() if len(commits) == 1 else None


def passed(job, needs_mac_host):
    if job['conclusion'] != 'success':
        return False
    if job['name'] != JOBS['apple'] or not needs_mac_host:
        return True
    steps = {step['name']: step['conclusion'] for step in job['steps']}
    return all(steps.get(name) == 'success' for name in MAC_HOST_STEPS)


def reusable(sha, before, needs_mac_host, get):
    pushed = get(f'git/commits/{sha}')
    parents = [parent['sha'] for parent in pushed['parents']]
    if len(parents) != 2 or parents[0] != before:
        return set()
    head = parents[1]
    number = merged_pull(sha, head, get)
    if number is None:
        return set()
    runs = get(f'actions/workflows/ci.yml/runs?event=pull_request&head_sha={head}&per_page=100')['workflow_runs']
    for run in sorted(runs, key=lambda run: run['run_number'], reverse=True):
        commit = tested_commit(run, number)
        if commit is None or get(f'git/commits/{commit}')['tree']['sha'] != pushed['tree']['sha']:
            continue
        # The newest run on these files decides. By default GitHub lists the
        # latest attempt of each job.
        jobs = get(f"actions/runs/{run['id']}/jobs?per_page=100")['jobs']
        return {check for check, name in JOBS.items()
                if [passed(job, needs_mac_host) for job in jobs if job['name'] == name] == [True]}
    return set()


def main(get=api):
    try:
        found = reusable(os.environ['GITHUB_SHA'], os.environ['PUSH_BASE'],
                         os.environ.get('MAC_HOST') != 'false', get)
    except Exception as error:  # Never let a failed lookup skip or fail a check.
        print(f'::warning::Could not look up earlier Mac checks, running them all: {error!r}')
        found = set()
    print(f"Already passed on these files: {', '.join(sorted(found)) or 'none'}")
    with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as output:
        for check in JOBS:
            output.write(f'{check}={str(check in found).lower()}\n')


if __name__ == '__main__':
    main()
