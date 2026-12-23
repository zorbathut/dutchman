"""check-release-line.py with pull requests given here: no network."""

import importlib.util
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
spec = importlib.util.spec_from_file_location("release_line", ROOT / "scripts" / "check-release-line.py")
release_line = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release_line)


def pull(base="main", state="open", merged_at=None):
    return {"base": {"ref": base}, "state": state, "merged_at": merged_at}


PULLS = {
    1: pull(state="closed", merged_at="2026-01-01T00:00:00Z"),
    2: pull(),
    3: pull(state="closed"),
    4: pull(base="release-0.6.x"),
    5: {"state": "open", "labels": [{"name": "0.7-blocker"}]},
    6: {"state": "closed", "labels": [{"name": "0.7-blocker"}]},
    7: {"state": "open", "labels": [{"name": "bug"}]},
}


def problems(body):
    return release_line.problems(body, PULLS.get)


class ReleaseLineDescriptions(unittest.TestCase):
    def test_a_merged_or_open_pull_request_into_main_passes(self):
        self.assertEqual(problems("Fixes a hole.\n\nOn main: #1"), [])
        self.assertEqual(problems("On main: #1 and #2\r\n"), [])

    def test_a_reason_passes_and_an_empty_one_does_not(self):
        self.assertEqual(problems("Not needed on main: this is the version bump"), [])
        self.assertEqual(len(problems("Not needed on main:")), 1)
        self.assertEqual(len(problems("Not needed on main:\nMore text")), 1)

    def test_a_missing_line_fails(self):
        for body in (None, "", "Also fixed on main: #1", "<!-- On main: #1 -->"):
            with self.subTest(body=body):
                self.assertEqual(len(problems(body)), 1)

    def test_a_counterpart_that_does_not_reach_main_fails(self):
        self.assertIn("closed without merging", problems("On main: #3")[0])
        self.assertIn("goes into release-0.6.x", problems("On main: #4")[0])
        self.assertIn("not a pull request", problems("On main: #9")[0])
        self.assertIn("names no pull request", problems("On main: yes, already there")[0])
        self.assertEqual(len(problems("On main: #1, #3")), 1)

    def test_only_an_open_blocker_issue_stands_in_for_a_pull_request(self):
        self.assertEqual(problems("On main: #5"), [])
        for number in (6, 7):
            with self.subTest(number=number):
                self.assertIn("is an issue", problems(f"On main: #{number}")[0])

    def test_ci_runs_it_for_release_branches_only(self):
        workflow = (ROOT / ".github" / "workflows" / "ci.yml").read_text()
        step = workflow.split("- name: Check that main has a release branch's fix", 1)[1].split("- run:", 1)[0]
        self.assertIn("startsWith(github.base_ref, 'release-')", step)
        self.assertIn("scripts/check-release-line.py --pull", step)


if __name__ == "__main__":
    unittest.main()
