"""Read-only rollout check for GitHub settings outside the workflow files."""
import json
import subprocess
import sys

RELEASE_SECRETS = {"OPERALIBRE_RELEASE_SIGNING_KEY", "ANTHROPIC_API_KEY"}


def api(path, collection=None):
    command = ["gh", "api", "repos/{owner}/{repo}/" + path]
    if collection:
        command.extend(["--paginate", "--slurp"])
    data = json.loads(subprocess.check_output(command))
    if collection:
        return [item for page in data for item in page[collection]]
    return data


def check_settings(get=api):
    errors = []
    if not get("actions/permissions")["sha_pinning_required"]:
        errors.append("Require full commit SHAs for actions.")
    token = get("actions/permissions/workflow")
    if token["default_workflow_permissions"] != "read" or token["can_approve_pull_request_reviews"]:
        errors.append("Use read-only default workflow permissions and disable PR approval.")
    if get("actions/secrets", "secrets"):
        errors.append("Repository secrets remain accessible to branch workflows.")

    release = next((env for env in get("environments", "environments") if env["name"] == "release"), None)
    if not release:
        return errors + ["Missing release environment."]
    policy = release["deployment_branch_policy"]
    if not policy or not policy["custom_branch_policies"] or policy["protected_branches"]:
        errors.append("Configure selected deployment branches for release.")
    else:
        rules = get("environments/release/deployment-branch-policies", "branch_policies")
        if [(rule["type"], rule["name"]) for rule in rules] != [("branch", "main")]:
            errors.append("Allow only the main branch and no tags for release.")
    names = {item["name"] for item in get("environments/release/secrets", "secrets")}
    for missing in sorted(RELEASE_SECRETS - names):
        errors.append(f"Missing release environment secret {missing}.")
    return errors


if __name__ == "__main__":
    try:
        problems = check_settings()
    except (OSError, subprocess.CalledProcessError, ValueError, KeyError) as error:
        sys.exit(f"Could not verify Actions settings: {error}")
    if problems:
        sys.exit("\n".join(problems))
    print("Actions settings and release secret locations passed. Secret values were not tested.")
