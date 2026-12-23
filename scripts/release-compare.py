#!/usr/bin/env python3
"""Compare the CPU time and memory of two Dutchman programs on the same designs.

    python3 scripts/release-compare.py --old PUBLISHED/dutchman --new CANDIDATE/dutchman FILE...

Each design is converted by both programs in alternating order, and the best run of each counts.
CPU time is Dutchman's own: the SolidCraft processes it starts are counted apart, because their
checks have time limits, so the machine's load decides how far they get. Wall time is printed but
never judged, for the same reason. Memory is the largest Dutchman process's peak.

A design over the limit, or one that ended differently, is converted again before it counts. A
program that stopped for lack of memory is shown with what it held and what was free. Runs that
had different amounts of memory to work with are "not comparable": neither equal nor worse.

Prints one line per run, then a verdict per design and worker count. Exits 0 when every design is
within the limit, 1 when one is over it, ended differently, is missing, or could not be compared,
and 2 when the comparison could not start. Linux only. Designs are named by their file name, or by
the name a list gives them; names inside a design are never printed.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import threading
import time

SAMPLE_SECONDS = 0.5
# Two memory limits this close are the same: free memory moves a little between two runs.
SAME_MEMORY = 0.05
OK = 'ok'
OVER = 'OVER THE LIMIT'
DIFFERENT = 'ENDED DIFFERENTLY'
NOT_COMPARABLE = 'NOT COMPARABLE'
MISSING = 'MISSING'
NUMBER = r'(\d+(?:\.\d+)?)'
LOW_MEMORY = re.compile(NUMBER + r' GB left free while this conversion held ' + NUMBER + ' GB')
NEEDS_MORE = re.compile(NUMBER + r' GB are free \(the design already takes ' + NUMBER + r' GB\)')
OVER_LIMIT = re.compile(r'stopped when it held ' + NUMBER + r" MB, over Dutchman's limit of " + NUMBER + ' MB')


def read_text(path):
    try:
        return Path(path).read_text(errors='replace')
    except OSError:
        return ''


def read_number(path):
    text = read_text(path).strip()
    return int(text) if text.isdigit() else None


def free_gb():
    """Memory a program started now can use, as Dutchman measures it: free memory or what is
    left of the control group's limit, whichever is smaller."""
    free = None
    match = re.search(r'^MemAvailable:\s+(\d+)', read_text('/proc/meminfo'), re.M)
    if match:
        free = int(match[1]) * 1024
    match = re.search(r'^0::/?(.*)$', read_text('/proc/self/cgroup'), re.M)
    if match:
        root = Path('/sys/fs/cgroup')
        group = root / match[1]
        for folder in (group, *group.parents):
            limit, used = read_number(folder / 'memory.max'), read_number(folder / 'memory.current')
            if limit is not None and used is not None:
                cache = sum(int(size) for size in re.findall(
                    r'^(?:in)?active_file (\d+)$', read_text(folder / 'memory.stat'), re.M))
                left = max(limit - max(used - cache, 0), 0)
                free = left if free is None else min(free, left)
            if folder == root:
                break
    return None if free is None else free / 1e9


def processes(root):
    """The running processes from `root` down: {pid: (is SolidCraft, CPU seconds)}."""
    tick = os.sysconf('SC_CLK_TCK')
    found = {}
    for entry in os.listdir('/proc'):
        if not entry.isdigit():
            continue
        # The command name is in parentheses and may hold spaces and parentheses itself.
        head, _, tail = read_text(f'/proc/{entry}/stat').rpartition(')')
        fields = tail.split()
        if len(fields) > 12:
            name = head.partition('(')[2]
            found[int(entry)] = (int(fields[1]), 'solidcraft' in name.lower(),
                                 (int(fields[11]) + int(fields[12])) / tick)
    below = {}
    for pid, (_, _, cpu) in found.items():
        at, solidcraft, seen = pid, False, set()
        while at in found and at not in seen:
            seen.add(at)
            parent, named, _ = found[at]
            solidcraft = solidcraft or named
            if at == root:
                below[pid] = (solidcraft, cpu)
                break
            at = parent
    return below


def watch(root, samples, done):
    """Keep the last CPU time and the peak memory of every process from `root` down."""
    while True:
        for pid, (solidcraft, cpu) in processes(root).items():
            peak = re.search(r'^VmHWM:\s+(\d+)', read_text(f'/proc/{pid}/status'), re.M)
            before = samples.get(pid, (False, 0, 0))
            samples[pid] = (solidcraft, max(cpu, before[1]),
                            max(int(peak[1]) // 1024 if peak else 0, before[2]))
        if done.wait(SAMPLE_SECONDS):
            return


def memory_stop(report, code):
    """What a run that stopped for lack of memory held and had free, in GB; None for other runs.
    The numbers are None when the program was killed before it could say them."""
    error = report.get('error')
    error = error if isinstance(error, dict) else {}
    message = str(error.get('message') or '')
    for pattern in (LOW_MEMORY, NEEDS_MORE):
        match = pattern.search(message)
        if match:
            return {'held': float(match[2]), 'free': float(match[1])}
    match = OVER_LIMIT.search(message)
    if match:
        held, limit = (float(size) * 1048576 / 1e9 for size in match.groups())
        return {'held': round(held, 1), 'free': round(max(limit - held, 0), 1)}
    if error.get('kind') == 'out_of_memory' or error.get('code') == 'signal_9' or code == -9:
        return {'held': None, 'free': None}
    return None


def convert(program, design, threads):
    """Convert `design` once and measure it."""
    with tempfile.TemporaryDirectory() as folder:
        output, printed = Path(folder) / 'out.sc', Path(folder) / 'report.json'
        free, load, start = free_gb(), os.getloadavg()[0], time.monotonic()
        with printed.open('wb') as stream:
            process = subprocess.Popen(
                [str(program), 'convert', str(design), '-o', str(output), '--json', '--quiet',
                 '--yes', '--threads', str(threads)],
                stdin=subprocess.DEVNULL, stdout=stream, stderr=subprocess.DEVNULL)
            samples, done = {}, threading.Event()
            watcher = threading.Thread(target=watch, args=(process.pid, samples, done))
            watcher.start()
            try:
                _, status, usage = os.wait4(process.pid, 0)
                process.returncode = os.waitstatus_to_exitcode(status)
            finally:
                done.set()
                watcher.join()
        wall = time.monotonic() - start
        try:
            report = json.loads(printed.read_text(errors='replace'))
        except ValueError:
            report = {}
        report = report if isinstance(report, dict) else {}
        wrote = output.exists()
    history, error = report.get('history'), report.get('error')
    solidcraft = [sample for sample in samples.values() if sample[0]]
    solidcraft_cpu = sum(cpu for _, cpu, _ in solidcraft)
    peak = usage.ru_maxrss // 1024
    if solidcraft:
        # The system's own figure is the largest process of all, which can be SolidCraft.
        peak = max((mb for is_solidcraft, _, mb in samples.values() if not is_solidcraft), default=0) or peak
    # Below zero when Dutchman ended without waiting for a SolidCraft it started, as a run stopped
    # with exit 2 can: the system's figure then lacks that process, so Dutchman's own is unknown.
    own_cpu = usage.ru_utime + usage.ru_stime - solidcraft_cpu
    return {
        'cpu': round(own_cpu, 2) if own_cpu >= 0 else None,
        'peak_mb': peak,
        'solidcraft_cpu': round(solidcraft_cpu, 2),
        'solidcraft_peak_mb': max((mb for _, _, mb in solidcraft), default=0),
        'solidcraft_starts': len(solidcraft),
        'wall': round(wall, 1),
        'load': round(load),
        'free_gb': None if free is None else round(free, 1),
        'exit': process.returncode,
        'wrote': wrote,
        'mode': report.get('mode'),
        'rebuilt': history.get('rebuilt') if isinstance(history, dict) else None,
        'threads': report.get('threads'),
        'error': error.get('kind') if isinstance(error, dict) else None,
        'memory_stop': memory_stop(report, process.returncode),
    }


def room(run):
    """The memory a run had to work with, in GB, when known."""
    stop = run['memory_stop']
    if stop is None:
        return run['free_gb']
    return None if stop['held'] is None else stop['held'] + stop['free']


def same_room(one, other):
    one, other = room(one), room(other)
    return one is not None and other is not None and abs(one - other) <= SAME_MEMORY * max(one, other)


def ending(run):
    """How a run ended, as far as two programs should agree on it."""
    if run['memory_stop']:
        return 'stopped for lack of memory'
    wrote = 'wrote a design' if run['wrote'] else 'wrote no design'
    text = f'exit {run["exit"]}, {wrote}'
    if run['mode'] is not None:
        text += f', {run["mode"]}'
    if run['rebuilt'] is not None:
        text += f', {run["rebuilt"]} features rebuilt'
    return text


def describe_stop(run):
    stop = run['memory_stop']
    if stop['held'] is None:
        return 'stopped for lack of memory without saying how much it had'
    return (f'stopped for lack of memory: held {stop["held"]:.1f} GB + free {stop["free"]:.1f} GB'
            f' = {room(run):.1f} GB')


def judge(old, new, limit, cpu_slack, memory_slack):
    """The verdict on the runs of two programs, and the sentences that explain it."""
    old_done = [run for run in old if not run['memory_stop']]
    new_done = [run for run in new if not run['memory_stop']]
    notes = []
    for which, runs in (('old', old), ('new', new)):
        finished = any(not run['memory_stop'] for run in runs)
        for text in dict.fromkeys(describe_stop(run) for run in runs if run['memory_stop']):
            apart = '; not compared, only the finished runs of this program are' if finished else ''
            notes.append(f'{which} {text}{apart}')
    if old_done and new_done:
        old, new = old_done, new_done
    else:
        pairs = [(one, other) for one in (old_done or old) for other in (new_done or new)
                 if same_room(one, other)]
        if not pairs:
            for which, runs in (('old', old_done), ('new', new_done)):
                rooms = [room(run) for run in runs if room(run) is not None]
                if rooms:
                    notes.append(f'{which} finished with {max(rooms):.1f} GB free at the start')
            return NOT_COMPARABLE, notes + ['the runs had different amounts of memory; repeat with the same amount']
        if old_done:
            return OVER, notes + ['old finished with the same amount of memory']
        if new_done:
            return DIFFERENT, notes + ['new finished with the same amount of memory']
        old, new = [one for one, _ in pairs], [other for _, other in pairs]

    # A new failure counts even when another run went well.
    failures = {run['exit'] for run in new if not run['wrote']} - {run['exit'] for run in old if not run['wrote']}
    shared = {ending(run) for run in old} & {ending(run) for run in new}
    if failures or not shared:
        for which, runs in (('old', old), ('new', new)):
            notes.append(f'{which}: ' + '; '.join(sorted({ending(run) for run in runs})))
        return DIFFERENT, notes
    verdict = OK
    for label, key, unit, slack in (('CPU', 'cpu', 's', cpu_slack), ('memory', 'peak_mb', 'MB', memory_slack)):
        before, after = (min((run[key] for run in runs if ending(run) in shared and run[key] is not None),
                             default=None) for runs in (old, new))
        if before is None or after is None:
            notes.append(f'{label} not judged: no run could be counted')
            continue
        ratio = f'{after / before:.2f} times' if before else 'no ratio'
        over = after > limit * before and after - before > slack
        notes.append(f'{label} {before} {unit} to {after} {unit}, {ratio}' + (' (over)' if over else ''))
        if over:
            verdict = OVER
    before, after = (min(run['solidcraft_cpu'] for run in runs) for runs in (old, new))
    notes.append(f'SolidCraft CPU, not judged: {before} s to {after} s')
    return verdict, notes


def designs(arguments):
    """The (name, path) of each design; `@LIST` reads "name<tab>path" lines."""
    for argument in arguments:
        if not argument.startswith('@'):
            yield Path(argument).stem, Path(argument)
            continue
        for number, line in enumerate(Path(argument[1:]).read_text().splitlines(), 1):
            if line.strip():
                name, tab, path = line.partition('\t')
                if not tab or not path.strip():
                    raise ValueError(f'line {number} of the list needs a name, a tab, and a path')
                yield name.strip(), Path(path.strip())


def positive(text):
    number = int(text)
    if number < 1:
        raise argparse.ArgumentTypeError('must be 1 or more')
    return number


def worker_counts(text):
    return [positive(part) for part in text.split(',')]


def arguments(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--old', required=True, type=Path, help="the last release's published program")
    parser.add_argument('--new', required=True, type=Path, help='the program to release')
    parser.add_argument('--rounds', type=positive, default=2, help='runs of each program per design (default 2)')
    parser.add_argument('--repeats', type=int, default=2, help='more runs of each before a design counts as over (default 2)')
    parser.add_argument('--threads', type=worker_counts, default=[1, 4], help='worker counts to compare with (default 1,4)')
    parser.add_argument('--limit', type=float, default=1.2, help='largest allowed new/old ratio (default 1.2)')
    parser.add_argument('--cpu-slack', type=float, default=5, help='ignore a CPU difference up to this many seconds (default 5)')
    parser.add_argument('--memory-slack', type=float, default=200, help='ignore a memory difference up to this many MB (default 200)')
    parser.add_argument('files', nargs='+', help='designs, or @LIST with one "name<tab>path" per line')
    options = parser.parse_args(argv)
    if not Path('/proc/self/stat').exists():
        parser.error('this comparison reads /proc, so it runs on Linux only')
    for which in ('old', 'new'):
        program = getattr(options, which)
        if not os.access(program, os.X_OK) or not program.is_file():
            parser.error(f'the --{which} program is missing or cannot be run: {program}')
        setattr(options, which, program.resolve())
    try:
        options.files = list(designs(options.files))
    except (OSError, ValueError) as error:
        parser.error(str(error))
    if not options.files:
        parser.error('the list names no designs')
    return options


def compare(options, name, design, threads):
    runs = {'old': [], 'new': []}

    def measure(order, label):
        for which in order:
            result = convert(getattr(options, which), design, threads)
            runs[which].append(result)
            print(f'{label} {name}, threads {threads}, {which}: {json.dumps(result)}', flush=True)

    def verdict():
        return judge(runs['old'], runs['new'], options.limit, options.cpu_slack, options.memory_slack)

    for number in range(options.rounds):
        measure(('old', 'new') if number % 2 == 0 else ('new', 'old'), 'RUN')
    result, notes = verdict()
    for number in range(options.repeats):
        if result == OK:
            break
        # One slow run proves nothing: repeat before saying the program is slower.
        measure(('new', 'old') if number % 2 == 0 else ('old', 'new'), 'AGAIN')
        result, notes = verdict()
    print(f'VERDICT {name}, threads {threads}: {result}. ' + '. '.join(notes), flush=True)
    return result


def main(argv=None):
    options = arguments(argv)
    counts = dict.fromkeys((OK, OVER, DIFFERENT, NOT_COMPARABLE, MISSING), 0)
    for name, design in options.files:
        if not design.is_file():
            print(f'VERDICT {name}: {MISSING}. There is no file at the given path', flush=True)
            counts[MISSING] += 1
            continue
        for threads in options.threads:
            counts[compare(options, name, design, threads)] += 1
    print('Total: ' + ', '.join(f'{count} {result}' for result, count in counts.items()))
    return int(any(count for result, count in counts.items() if result != OK))


if __name__ == '__main__':
    sys.exit(main())
