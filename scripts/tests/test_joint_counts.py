import contextlib
import importlib.util
import io
import json
import os
import tempfile
import unittest

SPEC = importlib.util.spec_from_file_location(
    "joint_counts", os.path.join(os.path.dirname(__file__), "..", "joint-counts.py"))
joint_counts = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(joint_counts)


class JointCounts(unittest.TestCase):
    REPORT = {"joints": {"rigid": 3, "revolute": 1}, "losses": [
        {"subject": "joints", "message": "joint 5: the design does not say which part this member is"},
        {"subject": "joints", "message": "joint 6: cylindrical joints are not converted yet"},
        {"subject": "joints", "message": "joint 2: its parts are placed by other joints; it is kept suppressed, so they stay"},
        {"subject": "joints", "message": "joint 3: it is written, but its limits are not carried over, so it can move further than in the original"},
        {"subject": "joints", "message": "joint 1: it is written, but it holds the whole component around its part, because the part isn't written"},
        {"subject": "joints", "message": "a joint is mentioned here"},
    ]}

    def run_check(self, written, accounted, report=None):
        with tempfile.TemporaryDirectory() as folder:
            path = os.path.join(folder, "report.json")
            with open(path, "w", encoding="utf-8") as f:
                json.dump(report or self.REPORT, f)
            with contextlib.redirect_stdout(io.StringIO()):
                return joint_counts.main([path, "--written", str(written), "--accounted", str(accounted)])

    def test_counts_written_joints_and_the_ones_the_report_names(self):
        self.assertEqual(joint_counts.counts(self.REPORT), (4, 2))

    def test_passes_only_when_every_joint_is_accounted_for(self):
        self.assertEqual(self.run_check(4, 6), 0)
        self.assertEqual(self.run_check(5, 6), 1)
        self.assertEqual(self.run_check(4, 7), 1)

    def test_a_report_without_joints_fails(self):
        self.assertEqual(self.run_check(1, 1, {"losses": []}), 1)


if __name__ == "__main__":
    unittest.main()
