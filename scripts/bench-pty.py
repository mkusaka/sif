#!/usr/bin/env python3
"""Compare spawn-to-first-list, key-to-match redraw, and idle costs on a PTY."""

import argparse
import ctypes
import errno
import fcntl
import os
from pathlib import Path
import pty
import select
import statistics
import struct
import sys
import termios
import time


if sys.platform == 'darwin':
    class Rusage(ctypes.Structure):
        _fields_ = [('uuid', ctypes.c_ubyte * 16)] + [
            (name, ctypes.c_uint64) for name in (
                'user', 'system', 'idle', 'interrupt', 'pageins', 'wired',
                'resident', 'footprint', 'start', 'exit')]

    proc_rusage = ctypes.CDLL('/usr/lib/libSystem.B.dylib', use_errno=True).proc_pid_rusage
    proc_rusage.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.POINTER(Rusage)]
    proc_rusage.restype = ctypes.c_int

    def activity(pid):
        usage = Rusage()
        if proc_rusage(pid, 0, ctypes.byref(usage)) != 0:
            code = ctypes.get_errno()
            raise OSError(code, os.strerror(code))
        return (usage.idle, usage.interrupt, (usage.user + usage.system) / 1e6)

    activity_names = ('package-idle wakes/s', 'interrupt wakes/s', 'CPU ms/s')
elif sys.platform.startswith('linux'):
    def activity(pid):
        switches = 0
        ticks = 0
        for thread in Path(f'/proc/{pid}/task').iterdir():
            try:
                for line in (thread / 'status').read_text().splitlines():
                    if line.startswith(('voluntary_ctxt_switches:', 'nonvoluntary_ctxt_switches:')):
                        switches += int(line.split()[1])
                fields = (thread / 'stat').read_text().rsplit(')', 1)[1].split()
                ticks += int(fields[11]) + int(fields[12])
            except FileNotFoundError:
                pass  # A worker exited between listing and sampling.
        return (switches, ticks * 1000 / os.sysconf('SC_CLK_TCK'))

    activity_names = ('context switches/s (wake proxy)', 'CPU ms/s')
else:
    sys.exit('Idle activity sampling is supported on Linux and macOS only.')


class Screen:
    reports = ((b'\x1b[6n', b'\x1b[1;1R'), (b'\x1b[?2004$p', b'\x1b[?2004;2$y'))

    def __init__(self, fd):
        self.fd = fd
        self.tail = b''

    def read(self, timeout):
        if not select.select([self.fd], [], [], timeout)[0]:
            return b''
        data = os.read(self.fd, 65536)
        if not data:
            raise EOFError('finder exited before drawing the expected frame')
        for request, reply in self.reports:
            count = (self.tail + data).count(request) - self.tail.count(request)
            for _ in range(count):
                os.write(self.fd, reply)
        self.tail = (self.tail + data)[-8:]
        return data

    def until(self, marker, timeout=5):
        deadline = time.monotonic() + timeout
        tail = b''
        while (remaining := deadline - time.monotonic()) > 0:
            data = self.read(remaining)
            if marker in tail + data:
                return time.perf_counter()
            tail = (tail + data)[-(len(marker) - 1):]
        raise TimeoutError(f'finder did not draw {marker!r}')

    def drain_for(self, seconds):
        deadline = time.monotonic() + seconds
        while (remaining := deadline - time.monotonic()) > 0:
            self.read(remaining)


def sample(binary, idle_seconds, keys, services):
    source, writer = os.pipe()
    os.write(writer, b'alpha\nbeta\ngamma\nzebra\n')
    os.close(writer)
    start = time.perf_counter()
    pid, fd = pty.fork()
    if pid == 0:
        try:
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack('HHHH', 24, 80, 0, 0))
            os.dup2(source, 0)
            os.close(source)
            env = {k: v for k, v in os.environ.items() if not k.startswith('FZF_')}
            env.update(TERM='xterm-256color', LC_ALL='C.UTF-8', SHELL='/bin/sh')
            args = [binary, '--no-color']
            if services:
                args += ['--listen=0', '--preview=exec sleep 60']
            os.execve(binary, args, env)
        finally:
            os._exit(127)
    os.close(source)
    screen = Screen(fd)
    try:
        startup = (screen.until(b'4/4') - start) * 1000
        screen.drain_for(0.6)  # Exclude startup and preview loading deadlines.
        before = activity(pid)
        tick = time.perf_counter()
        screen.drain_for(idle_seconds)
        elapsed = time.perf_counter() - tick
        rates = [(b - a) / elapsed for a, b in zip(before, activity(pid))]
        redraws = []
        for _ in range(keys):
            tick = time.perf_counter()
            os.write(fd, b'z')
            redraws.append((screen.until(b'1/4') - tick) * 1000)
            os.write(fd, b'\x15')  # Ctrl-U
            screen.until(b'4/4')
        return startup, rates, redraws
    finally:
        try:
            os.write(fd, b'\x03')
        except OSError as error:
            if error.errno != errno.EIO:
                raise
        finally:
            os.close(fd)
        for _ in range(100):
            if os.waitpid(pid, os.WNOHANG)[0]:
                break
            time.sleep(0.01)
        else:
            os.kill(pid, 9)
            os.waitpid(pid, 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binaries', nargs='+')
    parser.add_argument('--runs', type=int, default=5)
    parser.add_argument('--keys', type=int, default=20)
    parser.add_argument('--idle-seconds', type=float, default=2)
    parser.add_argument('--services', action='store_true', help='enable HTTP and a silent preview')
    args = parser.parse_args()
    binaries = list(map(os.path.abspath, args.binaries))
    results = {binary: [] for binary in binaries}
    for _ in range(args.runs):
        for binary in binaries:
            results[binary].append(sample(binary, args.idle_seconds, args.keys, args.services))
    for binary, samples in results.items():
        starts, rates, redraws = zip(*samples)
        latency = sorted(x for run in redraws for x in run)
        p95 = latency[(len(latency) * 95 + 99) // 100 - 1]
        idle = ', '.join(f'{statistics.median(values):.2f} {label}'
                         for label, values in zip(activity_names, zip(*rates)))
        print(f'{binary}: startup median {statistics.median(starts):.2f} ms; '
              f'key median {statistics.median(latency):.2f} ms, p95 {p95:.2f} ms; {idle}')


if __name__ == '__main__':
    main()
