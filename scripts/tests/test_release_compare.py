"""The release comparison, run with two made-up programs; no design files are used."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

SPEC = importlib.util.spec_from_file_location('release_compare', Path(__file__).resolve().parents[1] / 'release-compare.py')
COMPARE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(COMPARE)

# Stands in for Dutchman. Each run takes the next entry of PLAN, and the last one from then on.
PROGRAM = '''#!{python}
import json, os, pathlib, subprocess, sys, time
plan = json.loads({plan!r})
count = pathlib.Path({count!r})
number = int(count.read_text()) if count.exists() else 0
count.write_text(str(number + 1))
step = plan[min(number, len(plan) - 1)]
held = b'x' * (step.get('mb', 0) << 20)
if step.get('solidcraft'):
    subprocess.run([{solidcraft!r}, 'run'], check=True)
while time.process_time() < step.get('cpu', 0):
    pass
if step.get('crash'):
    os.abort()
if 'error' in step:
    print(json.dumps({{'ok': False, 'error': step['error']}}))
    sys.exit(2)
if step.get('write', True):
    pathlib.Path(sys.argv[sys.argv.index('-o') + 1]).write_text('design')
print(json.dumps({{'ok': True, 'mode': 'history', 'history': {{'rebuilt': step.get('rebuilt', 3)}}}}))
'''
# Burns CPU, then waits long enough to be sampled once more.
SOLIDCRAFT = '''#!{python}
import time
held = b'x' * (120 << 20)
while time.process_time() < 0.8:
    pass
time.sleep(0.3)
'''


def low_memory(held, free):
    return {'error': {'kind': 'out_of_memory', 'message': (
        f'stopped before this computer ran out of memory: {free:.1f} GB left free while this conversion '
        f'held {held:.1f} GB. Close other programs and try again, or use --preset fast, while at the write stage')}}


@unittest.skipUnless(sys.platform == 'linux', 'the comparison reads /proc')
class ReleaseCompareTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        self.design = self.folder / 'plate.step'
        self.design.write_text('made up')
        self.solidcraft = self.script('solidcraft-cli', SOLIDCRAFT.format(python=sys.executable))
        sampling = mock.patch.object(COMPARE, 'SAMPLE_SECONDS', 0.05)
        sampling.start()
        self.addCleanup(sampling.stop)

    def script(self, name, text):
        path = self.folder / name
        path.write_text(text)
        path.chmod(0o755)
        return path

    def program(self, name, plan):
        return self.script(name, PROGRAM.format(
            python=sys.executable, plan=json.dumps(plan), count=str(self.folder / f'{name}.count'),
            solidcraft=str(self.solidcraft)))

    def compare(self, old, new, design=None):
        programs = [str(self.program(name, plan)) for name, plan in (('old', old), ('new', new))]
        printed = io.StringIO()
        with contextlib.redirect_stdout(printed):
            code = COMPARE.main(['--old', programs[0], '--new', programs[1], '--rounds', '1', '--repeats', '1',
                                 '--threads', '1', '--cpu-slack', '0.3', '--memory-slack', '30',
                                 str(design or self.design)])
        return code, printed.getvalue()

    def runs(self):
        return int((self.folder / 'new.count').read_text())

    def test_equal_passes_without_a_repeat(self):
        code, printed = self.compare([{}], [{}])
        self.assertEqual(code, 0, printed)
        self.assertIn('VERDICT plate, threads 1: ok.', printed)
        self.assertEqual(self.runs(), 1)

    def test_slower_than_allowed_fails_after_a_repeat(self):
        code, printed = self.compare([{'cpu': 0.1}], [{'cpu': 0.9}])
        self.assertEqual(code, 1, printed)
        self.assertRegex(printed, r'OVER THE LIMIT\. CPU .* \(over\)')
        self.assertEqual(self.runs(), 2)

    def test_slower_once_passes(self):
        code, printed = self.compare([{'cpu': 0.1}], [{'cpu': 0.9}, {'cpu': 0.1}])
        self.assertEqual(code, 0, printed)
        self.assertIn('AGAIN plate', printed)

    def test_more_memory_fails(self):
        code, printed = self.compare([{}], [{'mb': 100}])
        self.assertEqual(code, 1, printed)
        self.assertRegex(printed, r'OVER THE LIMIT\..* memory .* \(over\)')

    def test_solidcraft_is_counted_apart(self):
        code, printed = self.compare([{}], [{'solidcraft': True}])
        self.assertEqual(code, 0, printed)
        self.assertIn('"solidcraft_starts": 1', printed)

    def test_unequal_memory_limits_are_not_comparable(self):
        code, printed = self.compare([low_memory(20, 1)], [low_memory(9.5, 0.5)])
        self.assertEqual(code, 1, printed)
        self.assertIn('NOT COMPARABLE. old stopped for lack of memory: held 20.0 GB + free 1.0 GB = 21.0 GB', printed)
        self.assertIn('new stopped for lack of memory: held 9.5 GB + free 0.5 GB = 10.0 GB', printed)
        self.assertIn('0 ok, 0 OVER THE LIMIT, 0 ENDED DIFFERENTLY, 1 NOT COMPARABLE', printed)

    def test_equal_memory_limits_are_compared(self):
        code, printed = self.compare([low_memory(20, 1)], [low_memory(20.1, 0.9)])
        self.assertEqual(code, 0, printed)
        self.assertIn('held 20.1 GB + free 0.9 GB = 21.0 GB', printed)

    def test_a_stop_is_worse_only_with_the_memory_the_other_had(self):
        for free, verdict in ((21.0, 'OVER THE LIMIT'), (40.0, 'NOT COMPARABLE')):
            with self.subTest(free=free), mock.patch.object(COMPARE, 'free_gb', return_value=free):
                code, printed = self.compare([{}], [low_memory(20, 1)])
                self.assertEqual(code, 1, printed)
                self.assertIn(f'VERDICT plate, threads 1: {verdict}.', printed)

    def test_a_crash_fails_even_when_the_repeat_does_not(self):
        code, printed = self.compare([{}], [{'crash': True}, {}])
        self.assertEqual(code, 1, printed)
        self.assertIn('ENDED DIFFERENTLY', printed)
        self.assertIn('exit -6, wrote no design', printed)

    def test_a_design_only_one_program_wrote_fails(self):
        code, printed = self.compare([{}], [{'write': False}])
        self.assertEqual(code, 1, printed)
        self.assertIn('ENDED DIFFERENTLY', printed)
        self.assertIn('new: exit 0, wrote no design', printed)

    def test_a_missing_input_fails(self):
        code, printed = self.compare([{}], [{}], design=self.folder / 'gone.step')
        self.assertEqual(code, 1, printed)
        self.assertIn('VERDICT gone: MISSING', printed)

    def test_a_missing_program_stops_before_any_run(self):
        old = self.program('old', [{}])
        errors = io.StringIO()
        with contextlib.redirect_stderr(errors), self.assertRaises(SystemExit) as stopped:
            COMPARE.main(['--old', str(old), '--new', str(self.folder / 'gone'), str(self.design)])
        self.assertEqual(stopped.exception.code, 2)
        self.assertIn('the --new program is missing', errors.getvalue())
        self.assertFalse((self.folder / 'old.count').exists())

    def test_own_cpu_below_zero_is_not_counted(self):
        def unwaited(root, samples, done):
            # A SolidCraft that was sampled, but whose time the system never added to Dutchman's.
            samples[-1] = (True, 500.0, 10)
            done.wait()

        program = self.program('new', [{'error': {'message': 'not supported yet'}}])
        with mock.patch.object(COMPARE, 'watch', unwaited):
            run = COMPARE.convert(program, self.design, 1)
        self.assertEqual(run['exit'], 2)
        self.assertIsNone(run['cpu'])

    def test_a_run_without_its_own_cpu_is_not_judged_on_cpu(self):
        def run(cpu):
            return {'cpu': cpu, 'peak_mb': 100, 'solidcraft_cpu': 0, 'exit': 2, 'wrote': False,
                    'mode': None, 'rebuilt': None, 'memory_stop': None}

        for old, new in ((None, 60), (60, None)):
            with self.subTest(old=old, new=new):
                verdict, notes = COMPARE.judge([run(old)], [run(new)], 1.2, 5, 200)
                self.assertEqual(verdict, COMPARE.OK)
                self.assertIn('CPU not judged: no run could be counted', notes)

    def test_a_stopped_run_beside_a_finished_one_is_said_to_be_left_out(self):
        run = {'cpu': 1, 'peak_mb': 100, 'solidcraft_cpu': 0, 'exit': 0, 'wrote': True,
               'mode': None, 'rebuilt': None, 'memory_stop': None, 'free_gb': 21.0}
        stopped = dict(run, exit=2, wrote=False, memory_stop={'held': 20.0, 'free': 1.0})
        verdict, notes = COMPARE.judge([run], [stopped, run], 1.2, 5, 200)
        self.assertEqual(verdict, COMPARE.OK)
        self.assertIn('new stopped for lack of memory: held 20.0 GB + free 1.0 GB = 21.0 GB; '
                      'not compared, only the finished runs of this program are', notes)

    def test_every_memory_message_is_read(self):
        for message, held, free in (
            (low_memory(20, 1)['error']['message'], 20.0, 1.0),
            ('this conversion needs about 3.0 GB more memory and 2.0 GB are free (the design already takes 20.0 GB)', 20.0, 2.0),
            ("stopped when it held 2000 MB, over Dutchman's limit of 1907 MB for one file, while at the write stage", 2.1, 0.0),
        ):
            with self.subTest(message=message):
                self.assertEqual(COMPARE.memory_stop({'error': {'message': message}}, 2), {'held': held, 'free': free})
        self.assertEqual(COMPARE.memory_stop({}, -9), {'held': None, 'free': None})
        self.assertIsNone(COMPARE.memory_stop({'error': {'message': 'not supported yet'}}, 2))


if __name__ == '__main__':
    unittest.main()
