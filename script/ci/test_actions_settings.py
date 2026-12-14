import unittest

from check_actions_settings import check_settings


class ActionsSettingsTests(unittest.TestCase):
    def setUp(self):
        self.settings = {
            "actions/permissions": {"sha_pinning_required": True},
            "actions/permissions/workflow": {
                "default_workflow_permissions": "read", "can_approve_pull_request_reviews": False,
            },
            "actions/secrets": [],
            "environments": [{"name": "release", "deployment_branch_policy": {
                "custom_branch_policies": True, "protected_branches": False,
            }}],
            "environments/release/deployment-branch-policies": [{"type": "branch", "name": "main"}],
            "environments/release/secrets": [
                {"name": "OPERALIBRE_RELEASE_SIGNING_KEY"}, {"name": "ANTHROPIC_API_KEY"},
            ],
        }

    def check(self):
        return check_settings(lambda path, collection=None: self.settings[path])

    def test_ready(self):
        self.assertEqual(self.check(), [])

    def test_repository_copy_is_unsafe_even_with_environment_copy(self):
        self.settings["actions/secrets"] = [{"name": "OPERALIBRE_RELEASE_SIGNING_KEY"}]
        self.assertTrue(self.check())

    def test_branch_policy_is_exclusive_and_typed(self):
        for rules in [[], [{"type": "tag", "name": "main"}],
                      [{"type": "branch", "name": "main"}, {"type": "tag", "name": "*"}]]:
            self.settings["environments/release/deployment-branch-policies"] = rules
            self.assertTrue(self.check())
        self.settings["environments"][0]["deployment_branch_policy"] = None
        self.assertTrue(self.check())

    def test_missing_release_credentials(self):
        self.settings["environments/release/secrets"] = []
        self.assertEqual(len(self.check()), 2)
        self.settings["environments"] = []
        self.assertTrue(self.check())
