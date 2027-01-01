#!/usr/bin/env python3
"""Measure finder latency on a real PTY, interleaving binaries per workload."""

import argparse
import ctypes
import errno
import fcntl
import json
import math
import os
from pathlib import Path
import pty
import re
import select
import shlex
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import termios
import time

from bench_pty import Screen, mach_milliseconds_per_tick

CSI = re.compile(rb'\x1b\[[0-?]*[ -/]*[@-~]')
FRAME_END = b'\x1b[?2026l'
ROW = re.compile(rb'r[0-9]{8}')
PTY_OPTS = ['--no-color', '--no-mouse', '--no-unicode', '--layout=reverse']
LOAD = {
    'plain': [], 'ansi': ['--ansi'], 'with-nth': ['--with-nth=2,1'],
    'nth': ['--nth=2'], 'read0': ['--read0'], 'tail': [],
    'header-lines': [], 'tac': ['--tac'], 'command': [], 'walker': [],
}
SEARCH = {
    'fuzzy': [], 'exact': ['--exact'], 'multi': [],
    'path': ['--scheme=path'], 'history': ['--scheme=history'],
    'no-sort': ['--no-sort'], 'backspace': [], 'paste': [], 'switch': [], 'loading': [],
}
INTERFACE = ('scroll', 'page', 'resize', 'toggle-all', 'preview', 'wrap',
             'reload', 'change-with-nth', 'accept-many')
CLOCK = time.perf_counter


def environment():
    env = {k: v for k, v in os.environ.items() if not k.startswith('FZF_')}
    return dict(env, TERM='xterm-256color', LC_ALL='C.UTF-8', SHELL='/bin/sh')


if sys.platform == 'darwin':
    LIB = ctypes.CDLL('/usr/lib/libSystem.B.dylib', use_errno=True)
    LIB.proc_pidinfo.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_uint64,
                                ctypes.c_void_p, ctypes.c_int]
    LIB.proc_pid_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_void_p]
    CPU_MS_PER_TICK = mach_milliseconds_per_tick(LIB)

    def usage(pid):
        # PROC_PIDTASKINFO gives current resident bytes; RUSAGE_INFO_V0 includes
        # self CPU time for both live and exited threads, in Mach ticks.
        task = ctypes.create_string_buffer(96)
        times = ctypes.create_string_buffer(96)
        if (LIB.proc_pidinfo(pid, 4, 0, task, len(task)) < 16
                or LIB.proc_pid_rusage(pid, 0, times) != 0):
            return None
        rss = struct.unpack_from('=Q', task, 8)[0]
        user, system = struct.unpack_from('=QQ', times, 16)
        return rss, (user + system) * CPU_MS_PER_TICK
else:
    def usage(pid):
        base = Path(f'/proc/{pid}')
        try:
            stat = (base / 'stat').read_text().rsplit(')', 1)[1].split()
            rss = re.search(r'^VmHWM:\s+(\d+) kB', (base / 'status').read_text(), re.M)
        except ProcessLookupError:
            return None
        except FileNotFoundError:
            return None
        if rss is None:
            return None
        return int(rss[1]) * 1024, (int(stat[11]) + int(stat[12])) * 1000 / os.sysconf('SC_CLK_TCK')


def elapsed(start, finish=None):
    return 1000 * ((CLOCK() if finish is None else finish) - start)


def count_marker(matches, total, final=True):
    # Default info line has a one-cell spinner and a space. A final frame has
    # two spaces and no match-progress percentage. Corpus lines lack this form.
    prefix = rb'  ' if final else rb'[^0-9] '
    return re.compile(prefix + f'{matches}/{total}'.encode() + rb'(?![0-9]| \([0-9]+%\))')


class Finder:
    def __init__(self, command, source, output, env, timeout, attach=None,
                 attach_delay=0, launcher=False, with_children=False):
        self.timeout = timeout
        self.with_children = with_children
        self.attach_delay = attach_delay
        self.launcher = launcher
        self.start = CLOCK()
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            try:
                self.resize(24, 100, fd=0)
                if source is not None:
                    os.dup2(source.fileno(), 0)
                os.dup2(output.fileno(), 1)
                os.execvpe(command[0], command, env)
            except Exception as error:
                print(error, file=sys.stderr, flush=True)
            finally:
                os._exit(127)
        self.screen = Screen(self.fd)
        self.attach = attach
        self.profiler = None
        self.next_sample = 0
        self.usage = None
        self.status = None
        self.log = b''
        self.pending = b''

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.status is None:
            try:
                os.write(self.fd, b'\x03')
                self.wait(15 if self.launcher else 1, allowed=(0, 1, 130, -signal.SIGHUP))
            except (OSError, EOFError, TimeoutError, ValueError):
                try:
                    os.kill(self.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                if self.status is None:
                    os.waitpid(self.pid, 0)
        os.close(self.fd)
        if self.profiler:
            try:
                status = self.profiler.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.profiler.terminate()
                status = self.profiler.wait(timeout=5)
            if status:
                raise RuntimeError(f'profile attachment exited with status {status}')

    def resize(self, rows, cols, fd=None):
        fcntl.ioctl(self.fd if fd is None else fd, termios.TIOCSWINSZ,
                    struct.pack('HHHH', rows, cols, 0, 0))

    def sample(self, force=False):
        if not self.with_children:
            return
        now = CLOCK()
        if force or now >= self.next_sample:
            if (sample := usage(self.pid)) is not None:
                previous = self.usage or sample
                self.usage = tuple(max(a, b) for a, b in zip(previous, sample))
            self.next_sample = now + .01

    def until(self, marker, frame=True):
        return self.until_all(marker, frame=frame)[0]

    def until_all(self, *markers, frame=True):
        deadline = CLOCK() + self.timeout
        patterns = [re.compile(re.escape(m)) if isinstance(m, bytes) else m for m in markers]
        seen = [None] * len(patterns)
        while True:
            end = self.pending.rfind(FRAME_END) if frame else len(self.pending)
            if end >= 0:
                plain = CSI.sub(b'', self.pending[:end])
                observed = CLOCK()
                for i, pattern in enumerate(patterns):
                    if seen[i] is None and pattern.search(plain):
                        seen[i] = observed
                if None not in seen:
                    return seen
                if frame:
                    self.pending = self.pending[end + len(FRAME_END):]
            remaining = deadline - CLOCK()
            if remaining <= 0:
                missing = [p.pattern for p, t in zip(patterns, seen) if t is None]
                raise TimeoutError(f'missing {missing!r}; tty tail: {self.log[-500:]!r}')
            try:
                data = self.screen.read(min(remaining, .01) if self.with_children else remaining)
            except (OSError, EOFError) as error:
                raise EOFError(f'finder exited; tty tail: {self.log[-500:]!r}') from error
            self.log = (self.log + data)[-4096:]
            self.pending = self.pending + data
            self.sample()

    def key(self, keys, marker, frame=True):
        self.pending = b''
        start = CLOCK()
        os.write(self.fd, keys)
        return elapsed(start, self.until(marker, frame))

    def profile_ready(self):
        if not self.attach:
            return
        ready = f'org.sif.performance.{os.getpid()}.{self.pid}'
        command = [part.replace('{pid}', str(self.pid)).replace('{ready}', ready)
                   for part in shlex.split(self.attach)]
        if '{ready}' not in self.attach:
            self.profiler = subprocess.Popen(command)
            self.screen.drain_for(self.attach_delay)
            if self.profiler.poll() not in (None, 0):
                raise RuntimeError(f'could not attach profiler (status {self.profiler.returncode})')
            return
        if sys.platform != 'darwin':
            raise ValueError('Darwin profiler notifications are supported only on macOS')
        token, changed = ctypes.c_int(), ctypes.c_int()
        if LIB.notify_register_check(ready.encode(), ctypes.byref(token)) != 0:
            raise RuntimeError('could not register profiler notification')
        try:
            LIB.notify_check(token, ctypes.byref(changed))  # Clear the initial state.
            self.profiler = subprocess.Popen(command)
            deadline = CLOCK() + self.timeout
            while CLOCK() < deadline and self.profiler.poll() is None:
                self.screen.read(.01)
                if LIB.notify_check(token, ctypes.byref(changed)) == 0 and changed.value:
                    return
            raise RuntimeError('profiler did not signal readiness')
        finally:
            LIB.notify_cancel(token)

    def wait(self, timeout=None, allowed=(0,)):
        deadline = CLOCK() + (self.timeout if timeout is None else timeout)
        while self.status is None:
            self.sample()
            if (result := os.wait4(self.pid, os.WNOHANG))[0]:
                self.status = os.waitstatus_to_exitcode(result[1])
                if not self.with_children and not self.launcher:
                    info = result[2]
                    rss = info.ru_maxrss * (1 if sys.platform == 'darwin' else 1024)
                    self.usage = rss, 1000 * (info.ru_utime + info.ru_stime)
                break
            if CLOCK() >= deadline:
                raise TimeoutError('finder did not exit')
            try:
                self.screen.read(.001)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                time.sleep(.001)
            except EOFError:
                time.sleep(.001)
        if self.status not in allowed:
            raise ValueError(f'finder exited {self.status}; tty tail: {self.log[-500:]!r}')
        return CLOCK()


def records(n, variant):
    sep = '\0' if variant == 'read0' else '\n'
    for i in range(n):
        a = 'zxq' if i % 8 == 0 else 'zx' if i % 4 == 0 else 'z' if i % 2 == 0 else '-'
        b = 'vyk' if i % 27 == 0 else 'vy' if i % 9 == 0 else 'v' if i % 3 == 0 else '-'
        path = f'root/dir{i % 1000:03d}/{a}/{b}/main.rs'
        if variant == 'wrap':
            path += ' 東京🌈👩\u200d💻 e\u0301 wide ' * 16
        row = f'r{i:08d} {path}'
        if variant == 'ansi':
            row = f'\x1b[31m{row}\x1b[0m'
        yield (row + sep).encode()


def count(n, divisor):
    return (n + divisor - 1) // divisor


def fixture(directory, variant, n, walker_shape='sharded'):
    if variant == 'walker':
        label = variant if walker_shape == 'sharded' else f'{variant}-{walker_shape}'
        path = directory / f'{label}-{n}'
        files_per_dir = {'sharded': 1000, 'wide': 10, 'deep': 1000, 'flat': n}[walker_shape]
        for start in range(0, n, files_per_dir):
            sub = path if walker_shape == 'flat' else path / str(start // files_per_dir)
            if walker_shape == 'deep':
                sub = sub.joinpath(*(f'd{level:02d}' for level in range(32)))
            sub.mkdir(parents=True, exist_ok=True)
            for i in range(start, min(start + files_per_dir, n)):
                (sub / f'r{i:08d}').touch(exist_ok=True)
        return path
    path = directory / f'{variant}-{n}'
    if not path.exists():
        with path.open('wb', buffering=1024 * 1024) as out:
            out.writelines(records(n, variant))
    return path


def interactive(command, scenario, n, path, directory, args):
    group, _, name = scenario.partition('/')
    env = environment()
    options = PTY_OPTS[:]
    total = n
    source = path.open('rb') if name not in ('command', 'walker', 'loading') else None
    pipe_writer = None
    if group == 'load':
        options += LOAD[name]
        if name == 'tail':
            total = max(1, n // 4)
            options += [f'--tail={total}']
        elif name == 'header-lines':
            header = min(4, n // 2)
            total -= header
            options += [f'--header-lines={header}']
        elif name == 'command':
            env['FZF_DEFAULT_COMMAND'] = f'cat {shlex.quote(str(path))}'
        elif name == 'walker':
            options += [f'--walker-root={os.path.relpath(path)}', '--walker=file']
            if args.walker_shape == 'deep':
                # The list witness is the filename, not its (clipped) ancestors.
                options.append('--keep-right')
    elif group == 'search':
        options += SEARCH[name]
        if name == 'loading':
            read_fd, pipe_writer = os.pipe()
            source = os.fdopen(read_fd, 'rb')
            initial = min(n // 2, 128)
            os.write(pipe_writer, b''.join(records(initial, 'plain')))
    elif group == 'ui':
        options += {
            'toggle-all': ['--multi', '--bind=ctrl-t:toggle-all'],
            'accept-many': ['--multi', '--bind=ctrl-t:select-all'],
            'preview': ['--bind=ctrl-p:toggle-preview,alt-down:preview-page-down',
                        '--preview-window=right:50%:hidden', '--preview=seq -f pv%03g 100'],
            'wrap': ['--wrap'],
            'reload': [f'--bind=ctrl-r:reload(head -n {n // 2} {shlex.quote(str(path))})'],
            'change-with-nth': ['--with-nth=1', '--bind=ctrl-t:change-with-nth(2)'],
        }.get(name, [])
    metrics = {}
    with tempfile.TemporaryFile(dir=directory) as out:
        try:
            with Finder([*command, *options], source, out, env, args.timeout,
                        args.attach, args.attach_delay, bool(args.launcher),
                        name in ('command', 'preview', 'reload')) as f:
                if source is not None:
                    source.close()
                if group == 'startup':
                    metrics['prompt_ms'] = elapsed(f.start, f.until(b'> '))
                    return metrics
                if name == 'loading':
                    metrics['first_list_ms'] = elapsed(f.start, f.until(ROW))
                    f.profile_ready()
                    f.pending = b''
                    start = CLOCK()
                    os.write(f.fd, b'z')
                    metrics['partial_key_ms'] = elapsed(start, f.until(count_marker(count(initial, 2), initial, False)))
                    # Release the remainder only after the partial query has rendered.
                    feeder = subprocess.Popen(['tail', '-n', f'+{initial + 1}', path], stdout=pipe_writer)
                    os.close(pipe_writer)
                    pipe_writer = None
                    try:
                        metrics['final_key_ms'] = elapsed(start, f.until(count_marker(count(n, 2), n)))
                    finally:
                        if feeder.poll() is None:
                            feeder.terminate()
                        feeder.wait()
                else:
                    # The list and info line can be flushed separately, in
                    # either order. Keep both witnesses until both have drawn.
                    first, counted = f.until_all(ROW, count_marker(total, total))
                    metrics['first_list_ms'] = elapsed(f.start, first)
                    metrics['full_count_ms'] = elapsed(f.start, max(first, counted))
                f.sample()
                if name != 'loading':
                    f.profile_ready()
                if group == 'search' and name != 'loading':
                    if name == 'paste':
                        steps = [('paste', b'\x1b[200~zxq\x1b[201~', 8)]
                    elif name == 'multi':
                        steps = [('z', b'z', 2), ('x', b' x', 4), ('q', b' q', 8)]
                    else:
                        steps = [(letter, letter.encode(), divisor)
                                 for letter, divisor in zip('zxq', (2, 4, 8))]
                    if name == 'backspace':
                        steps += [('erase-q', b'\x7f', 4), ('erase-x', b'\x7f', 2), ('erase-z', b'\x7f', 1)]
                    if name == 'switch':
                        steps += [('to-vyk', b'\x15\x1b[200~vyk\x1b[201~', 27),
                                  ('to-zx', b'\x15\x1b[200~zx\x1b[201~', 4)]
                    for label, key, divisor in steps:
                        metrics[f'{label}_ms'] = f.key(key, count_marker(count(n, divisor), n))
                elif group == 'ui':
                    if name in ('scroll', 'wrap'):
                        if name == 'wrap':
                            f.pending = b''
                            start = CLOCK()
                            # Narrower columns force rewrapping. Extra height
                            # exposes a record that cannot be on the old frame.
                            f.resize(72, 60)
                            metrics['rewrap_ms'] = elapsed(start, f.until(b'r00000008'))
                        else:
                            metrics['down_ms'] = f.key(b'\x1b[B', rb_pointer(1))
                    elif name == 'page':
                        metrics['down_ms'] = f.key(b'\x1b[6~', rb_pointer(21, 23))
                        metrics['up_ms'] = f.key(b'\x1b[5~', rb_pointer(0, 2))
                    elif name == 'resize':
                        f.pending = b''
                        start = CLOCK()
                        f.resize(36, 100)
                        metrics['resize_ms'] = elapsed(start, f.until(b'r00000030'))
                    elif name == 'toggle-all':
                        metrics['toggle_ms'] = f.key(b'\x14', re.compile(rb'\(' + str(n).encode() + rb'\)'))
                    elif name == 'preview':
                        metrics['start_ms'] = f.key(b'\x10', b'pv001')
                        metrics['page_ms'] = f.key(b'\x1b\x1b[B', b'pv030')
                    elif name == 'reload':
                        metrics['reload_ms'] = f.key(b'\x12', count_marker(n // 2, n // 2))
                    elif name == 'change-with-nth':
                        metrics['change_ms'] = f.key(b'\x14', b'root/dir000/zxq/vyk/main.rs')
                    elif name == 'accept-many':
                        f.key(b'\x14', re.compile(rb'\(' + str(n).encode() + rb'\)'))
                        start = CLOCK()
                        os.write(f.fd, b'\r')
                        metrics['accept_ms'] = elapsed(start, f.wait())
                        out.seek(0)
                        if sum(1 for _ in out) != n:
                            raise ValueError('accept did not output every selected record')
                f.sample(force=True)
            if f.usage and not args.launcher:
                metrics['rss_mib'] = f.usage[0] / (1024 * 1024)
                metrics['cpu_ms'] = f.usage[1]
        finally:
            if source is not None:
                source.close()
            if pipe_writer is not None:
                os.close(pipe_writer)
    return metrics


def rb_pointer(first, last=None):
    return re.compile(rb'> *r(?:' + b'|'.join(f'{i:08d}'.encode()
                                            for i in range(first, (last or first) + 1)) + rb')')


def streaming(command, n, path, timeout):
    with path.open('rb') as source:
        start = CLOCK()
        proc = subprocess.Popen([*command, '--filter=zxq', '--no-sort'], stdin=source,
                                stdout=subprocess.PIPE, env=environment())
        with proc:
            deadline = start + timeout
            lines, first = 0, None
            try:
                while (remaining := deadline - CLOCK()) > 0:
                    if not select.select([proc.stdout], [], [], remaining)[0]:
                        break
                    data = os.read(proc.stdout.fileno(), 65536)
                    if not data:
                        break
                    if first is None and b'\n' in data:
                        first = CLOCK()
                    lines += data.count(b'\n')
                if remaining <= 0 or proc.wait(timeout=max(.001, deadline - CLOCK())) != 0:
                    raise RuntimeError('streaming filter did not exit successfully')
            finally:
                if proc.poll() is None:
                    proc.kill()
            if lines != count(n, 8) or first is None:
                raise ValueError(f'expected {count(n, 8)} output rows, got {lines}')
            return {'first_output_ms': elapsed(start, first), 'drain_ms': elapsed(start)}


def calibrate(directory, args):
    # A trivial raw-mode echo server bounds the cost of write/select/read and
    # marker detection without finder work or interpreter startup in the loop.
    code = ("import os, tty; fd=os.open('/dev/tty', os.O_RDWR); tty.setraw(fd);"
            "frame=(b'\\x1b[1B' + b'.'*96)*24 + b'FRAME\\x1b[?2026l';"
            "os.write(fd,b'READY'); exec('while data := os.read(fd,1):\\n"
            " if data == bytes([3]): break\\n os.write(fd, frame if data == b\"F\" else data)')")
    with tempfile.TemporaryFile(dir=directory) as out:
        with Finder([sys.executable, '-c', code], None, out, environment(), args.timeout) as f:
            f.until(b'READY', frame=False)
            return [dict(echo_ms=f.key(b'X', b'X', frame=False),
                         frame_ms=f.key(b'F', b'FRAME')) for _ in range(100)]


def cases(args):
    scenarios = ['startup', *(f'load/{x}' for x in LOAD), *(f'search/{x}' for x in SEARCH),
                 *(f'ui/{x}' for x in INTERFACE), 'filter/stream']
    if args.list:
        print('\n'.join(scenarios))
        return []
    chosen = args.scenario or ['all']
    unknown = set(chosen) - {'all', 'load', 'search', 'ui', 'filter', *scenarios}
    if unknown:
        raise ValueError(f'unknown scenarios: {sorted(unknown)}')
    for scenario in scenarios:
        group, _, name = scenario.partition('/')
        if not {'all', group, scenario}.intersection(chosen):
            continue
        if group == 'startup':
            sizes = [0]
        elif name == 'walker':
            sizes = [args.walker_size]
        elif group == 'load' or name == 'stream':
            sizes = args.size or [100_000, 1_000_000] + ([10_000_000] if args.large else [])
        else:
            sizes = args.size or [1_000_000 if name in ('toggle-all', 'accept-many') else 100_000]
        for n in sizes:
            yield scenario, n


def percentile(values, p):
    return sorted(values)[math.ceil(len(values) * p) - 1]


def report(results, binaries):
    print(f'{"scenario / size / metric":49} {"bin":>3} {"median":>10} {"p95":>10} {"min":>10} {"ratio":>8}')
    for (scenario, size, metric), values in results.items():
        baseline = statistics.median(values[binaries[0]])
        for i, binary in enumerate(binaries):
            data = values[binary]
            median = statistics.median(data)
            ratio = f'{median / baseline:.2f}x' if baseline else '-'
            label = f'{scenario} / {size:,} / {metric}'
            print(f'{label:49} {i + 1:3d} {median:10.3f} {percentile(data, .95):10.3f} {min(data):10.3f} {ratio:>8}')
    for i, binary in enumerate(binaries):
        print(f'{i + 1}: {binary}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binaries', nargs='*')
    parser.add_argument('--scenario', action='append', help='group or name (repeatable; default: all)')
    parser.add_argument('--list', action='store_true')
    parser.add_argument('--runs', type=int, default=5)
    parser.add_argument('--threads', type=int, help='set the same matcher worker limit in both binaries')
    parser.add_argument('--size', type=int, action='append', help='override corpus sizes; >=128')
    parser.add_argument('--walker-size', type=int, default=100_000)
    parser.add_argument('--walker-shape', choices=['sharded', 'wide', 'deep', 'flat'],
                        default='sharded', help='walker tree layout (default: 1000 files per shard)')
    parser.add_argument('--large', action='store_true', help='also load/stream 10M records')
    parser.add_argument('--timeout', type=float, default=30)
    parser.add_argument('--jsonl', type=Path, help='one JSON object per trial; use - for stdout')
    parser.add_argument('--calibrate', action='store_true', help='run a raw-mode PTY echo baseline')
    parser.add_argument('--work-dir', type=Path, default=Path('target/performance'))
    parser.add_argument('--attach', help='attach command with {pid}, after load and before interaction')
    parser.add_argument('--attach-delay', type=float, default=2, help='seconds to let the profiler attach')
    parser.add_argument('--launcher', help='command prefix that execs or supervises the finder')
    args = parser.parse_args()
    plan = list(cases(args))
    if args.list:
        return
    if not args.binaries and not args.calibrate:
        parser.error('provide at least one finder executable or --calibrate')
    if args.runs < 1 or args.walker_size < 128 or any(n < 128 for n in args.size or []):
        parser.error('need positive runs and at least 128 records')
    if args.threads is not None and args.threads < 1:
        parser.error('thread count must be positive')
    binaries = [str(Path(x).resolve()) for x in args.binaries]
    if len(set(binaries)) != len(binaries):
        parser.error('executable paths must be distinct')
    work = args.work_dir.resolve()
    work.mkdir(parents=True, exist_ok=True)
    json_out = (sys.stdout if str(args.jsonl) == '-' else args.jsonl.open('w')) if args.jsonl else None
    results = {}
    try:
        with tempfile.TemporaryDirectory(dir=work) as tmp:
            directory = Path(tmp)
            if args.calibrate:
                samples = calibrate(directory, args)
                for metric in ('echo_ms', 'frame_ms'):
                    values = [sample[metric] for sample in samples]
                    print(f'PTY {metric}: median {statistics.median(values):.3f} ms, '
                          f'p95 {percentile(values, .95):.3f} ms, min {min(values):.3f} ms', file=sys.stderr)
                if json_out:
                    for trial, sample in enumerate(samples):
                        print(json.dumps(dict(scenario='calibrate', trial=trial, metrics=sample)),
                              file=json_out, flush=True)
            for scenario, n in plan if binaries else []:
                name = scenario.split('/')[-1]
                variant = name if name in ('ansi', 'read0', 'wrap', 'walker') else 'plain'
                path = fixture(directory, variant, n, args.walker_shape)
                for run in range(args.runs):
                    for binary in binaries[::1 if run % 2 == 0 else -1]:
                        command = [*shlex.split(args.launcher or ''), binary]
                        if args.threads is not None:
                            command.append(f'--threads={args.threads}')
                        try:
                            if name == 'stream':
                                metrics = streaming(command, n, path, args.timeout)
                            else:
                                metrics = interactive(command, scenario, n, path, directory, args)
                        except (TimeoutError, EOFError, ValueError) as error:
                            raise SystemExit(f'{binary} {scenario}, n={n}, trial={run}: {error}') from error
                        if json_out:
                            trial = dict(binary=binary, scenario=scenario, size=n, trial=run, metrics=metrics)
                            if name == 'walker':
                                trial['walker_shape'] = args.walker_shape
                            print(json.dumps(trial), file=json_out, flush=True)
                        for metric, value in metrics.items():
                            results.setdefault((scenario, n, metric), {}).setdefault(binary, []).append(value)
        if json_out is not sys.stdout:
            report(results, binaries)
    finally:
        if json_out is not None and json_out is not sys.stdout:
            json_out.close()


if __name__ == '__main__':
    main()
