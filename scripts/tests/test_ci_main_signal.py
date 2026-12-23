"""Exercise main failure reporting without creating GitHub issues."""
import importlib.util
import json
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("main_signal", ROOT / "scripts/ci-main-signal.py")
signal = importlib.util.module_from_spec(spec)
spec.loader.exec_module(signal)


class MainSignalTests(unittest.TestCase):
    def report(self, failed=False, issue=None, sha="abc", main="abc", run="100",
               arm_retry=False, arm_result="failure", completed=(), completed_pages=None, docker=None):
        calls = []
        def api(path, payload=None, paginate=False):
            calls.append((path, payload))
            if path.endswith("/commits/main"):
                return {"sha": main}
            if "/actions/workflows/" in path:
                self.assertEqual(
                    path,
                    "repos/owner/repo/actions/workflows/ci.yml/runs?branch=main&event=push&status=completed",
                )
                self.assertTrue(paginate)
                return [{"workflow_runs": [run if isinstance(run, dict) else {"id": run} for run in page]}
                        for page in (completed_pages if completed_pages is not None else [completed])]
            if path.endswith("/jobs?per_page=100"):
                return [{"jobs": []}]
            if paginate:
                return [[issue] if issue else []]
            return {}
        results = {job: {"result": "success"} for job in ("test", "test-arm", "test-macos")}
        results["test-arm-again"] = {"result": "skipped"}
        if failed:
            results["test-macos"]["result"] = "failure"
        if docker:
            results["docker"] = {"result": docker}
        if arm_retry:
            results["test-arm"]["result"] = arm_result
            results["test-arm-again"]["result"] = "success"
        signal.update(results, "owner/repo", sha, run, request=api)
        return [(path, payload) for path, payload in calls if payload is not None]

    def issue(self, state="open", run="90"):
        return {"number": 42, "state": state, "title": "main CI: test-macos failing since first",
                "body": signal.MARKER + f"\n<!-- run-id: {run} -->"}

    def test_failure_names_the_system_and_the_merged_pull_requests(self):
        jobs = [{"name": "test (windows-latest)", "conclusion": "failure"},
                {"name": "test (ubuntu-latest)", "conclusion": "success"},
                {"name": "clippy", "conclusion": "failure"}]
        runs = [{"id": 8, "conclusion": "success", "head_sha": "old"},
                {"id": 9, "conclusion": "success", "head_sha": "good"},
                {"id": 10, "conclusion": "failure", "head_sha": "bad"}]
        def api(path, payload=None, paginate=False):
            if "/jobs" in path:
                return [{"jobs": jobs}]
            self.assertEqual(path, "repos/owner/repo/compare/good...abc")
            return {"commits": [{"commit": {"message": title}} for title in (
                "Fix a (#1)\n\nMentions (#99)", "A commit without a number", "Fix b (#2)")]}
        text = signal.details("owner/repo", "abc", "100", runs, api)
        self.assertIn("Failed test runs: test (windows-latest)", text)
        self.assertNotIn("ubuntu", text)
        self.assertIn("Merged since the last passing commit: #2, #1", text)
        self.assertNotIn("#99", text)

    def test_unreadable_details_do_not_stop_the_report(self):
        def api(path, payload=None, paginate=False):
            raise signal.subprocess.CalledProcessError(1, "gh")
        self.assertEqual(signal.details("owner/repo", "abc", "100", [], api), "")

    def test_creates_single_issue_on_failure(self):
        calls = self.report(failed=True)
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0][1]["title"], "main CI: test-macos failing since abc")

    def test_updates_issue_preserving_first_failure(self):
        calls = self.report(failed=True, issue=self.issue())
        self.assertEqual(calls[0][0], "repos/owner/repo/issues/42")
        self.assertIn("since first", calls[0][1]["title"])

    def test_closes_on_green_and_reopens_on_new_failure(self):
        self.assertEqual(self.report(issue=self.issue())[0][1]["state"], "closed")
        reopened = self.report(failed=True, issue=self.issue(state="closed"))[0][1]
        self.assertEqual(reopened["state"], "open")
        self.assertIn("since abc", reopened["title"])

    def test_green_without_issue_does_nothing(self):
        self.assertEqual(self.report(), [])

    def test_skipped_image_build_is_green(self):
        # A main push that does not touch the image's inputs skips the image build.
        self.assertEqual(self.report(docker="skipped"), [])
        self.assertEqual(len(self.report(docker="failure")), 1)

    def workflow_needs(self, job):
        text = (ROOT / ".github/workflows/ci.yml").read_text()
        block = re.search(rf"(?ms)^  {job}:$(.+?)(?=^  [a-z][a-z-]*:$|\Z)", text)[1]
        return {name.strip() for name in re.search(r"(?m)^    needs: \[(.+)\]$", block)[1].split(",")}

    def test_watches_every_job_that_can_turn_main_red(self):
        # These two never run on a push to main.
        self.assertEqual(self.workflow_needs("ci-result") - self.workflow_needs("main-ci-signal"),
                         {"pin-corpus", "release-build"})

    def test_a_failed_plugin_build_is_reported_and_a_skipped_one_is_not(self):
        for result, reported in (("failure", True), ("cancelled", True), ("skipped", False)):
            calls = []
            def api(path, payload=None, paginate=False):
                calls.append(payload)
                return [] if paginate else {}
            signal.update({"test": {"result": "success"}, "plugin-host": {"result": result}},
                          "owner/repo", "abc", "100", request=api)
            sent = [payload for payload in calls if payload is not None]
            self.assertEqual(bool(sent), reported, result)
            if reported:
                self.assertIn("Failing checks: plugin-host", sent[0]["body"])

    def test_successful_arm_retry_is_green(self):
        for arm_result in ("failure", "cancelled"):
            self.assertEqual(self.report(arm_retry=True, arm_result=arm_result), [])

    def test_moved_head_without_newer_completed_run_reports_failure(self):
        for issue in (None, self.issue()):
            with self.subTest(issue=issue):
                calls = self.report(failed=True, main="new", issue=issue, completed=(90, 100))
                self.assertEqual(len(calls), 1)
                self.assertIn("Commit: `abc`", calls[0][1]["body"])
                self.assertIn("<!-- run-id: 100 -->", calls[0][1]["body"])

    def test_newer_completed_run_skips_reporting(self):
        for failed in (False, True):
            with self.subTest(failed=failed):
                self.assertEqual(
                    self.report(failed=failed, issue=self.issue(), completed=(101, 100)), [],
                )

    def test_a_replaced_newer_run_does_not_silence_this_one(self):
        self.assertTrue(self.report(failed=True, completed=({"id": 101, "conclusion": "cancelled"},)))
        self.assertFalse(self.report(failed=True, completed=({"id": 101, "conclusion": "failure"},)))

    def test_jobs_the_queue_passed_are_not_failures(self):
        for passed, failing in ((["solidcraft-roundtrip"], False), ([], True)):
            posts = []

            def api(path, payload=None, paginate=False):
                if payload is not None:
                    posts.append(payload)
                return [{"workflow_runs": [], "jobs": []}] if "/actions/" in path else [[]] if paginate else {}
            results = {"changes": {"result": "success", "outputs": {"queue_passed": json.dumps(passed)}},
                       "test": {"result": "success"}, "solidcraft-roundtrip": {"result": "skipped"}}
            signal.update(results, "owner/repo", "abc", "100", request=api)
            self.assertEqual(bool(posts), failing)

    def test_older_run_cannot_overwrite_newer_issue_result(self):
        for failed in (False, True):
            with self.subTest(failed=failed):
                self.assertEqual(self.report(failed=failed, issue=self.issue(run="101")), [])

    def test_newer_completed_run_on_later_page_skips_reporting(self):
        self.assertEqual(
            self.report(failed=True, completed_pages=[(90, 100), (101,)]), [],
        )
