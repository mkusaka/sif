#!/usr/bin/env python3
"""Compare first rendered input, fully loaded screen, and peak RSS in a PTY."""

import argparse
import errno
import fcntl
import os
import pty
import re
import select
import signal
import statistics
import struct
import sys
import termios
import time


COUNT = re.compile(rb"(?<![\d/])([\d,]+)/([\d,]+)(?![\d/])")
RUBOUT = b"\x03"


def measure(command, corpus, expected, flags):
    with open(corpus, "rb") as source:
        started = time.monotonic()
        pid, terminal = pty.fork()
        if pid == 0:
            try:
                # Set the window size before the child opens /dev/tty.
                fcntl.ioctl(1, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
                os.dup2(source.fileno(), 0)
                for key in tuple(os.environ):
                    if key.startswith("FZF_"):
                        del os.environ[key]
                os.environ.update(TERM="xterm-256color", LC_ALL="C.UTF-8", SHELL="/bin/sh")
                os.execvp(command[0], [*command, "--no-color", *flags])
            finally:
                os._exit(127)
    first = loaded = None
    pending = b""
    diagnostic = b""
    sent = ended = False
    report_tail = b""
    try:
        while (remaining := started + 15 - time.monotonic()) > 0:
            if not select.select([terminal], [], [], remaining)[0]:
                break
            try:
                data = os.read(terminal, 65536)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                ended = True
                break
            if not data:
                ended = True
                break
            now = time.monotonic() - started
            diagnostic = (diagnostic + data)[-1024:]
            if not sent:
                for request, reply in [(b"\x1b[6n", b"\x1b[1;1R"), (b"\x1b[?2004$p", b"\x1b[?2004;2$y")]:
                    count = (report_tail + data).count(request) - report_tail.count(request)
                    if count:
                        os.write(terminal, reply * count)
                report_tail = (report_tail + data)[-8:]
                pending += data
                for match in COUNT.finditer(pending):
                    found, total = (int(n.replace(b",", b"")) for n in match.groups())
                    if found > 0 and total <= expected:
                        first = first or now
                    if total == expected and found > 0:
                        loaded = now
                        os.write(terminal, RUBOUT)
                        sent = True
                        break
                pending = pending[-32:]
    finally:
        if not ended:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        os.close(terminal)
        _, status, usage = os.wait4(pid, 0)
    if loaded is None or os.waitstatus_to_exitcode(status) not in (0, 130):
        raise RuntimeError(f"{command}: no successful screen/exit ({status}): {diagnostic!r}")
    rss = usage.ru_maxrss / (1024**2 if sys.platform == "darwin" else 1024)
    return first * 1000, loaded * 1000, rss


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", help="file with one input record per line")
    parser.add_argument("lines", type=int, help="number of lines in the corpus")
    parser.add_argument("binaries", nargs="+")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--flag", action="append", default=[], help="option passed to both programs")
    args = parser.parse_args()
    results = {binary: [] for binary in args.binaries}
    for round_number in range(args.rounds):
        order = args.binaries if round_number % 2 == 0 else reversed(args.binaries)
        for binary in order:
            results[binary].append(measure([binary], args.corpus, args.lines, args.flag))
    print("Median / minimum: first list (ms), full list (ms), peak RSS (MiB)")
    for binary, rows in results.items():
        summary = [f"{statistics.median(col):.1f} / {min(col):.1f}" for col in zip(*rows)]
        print(f"{binary}: {'; '.join(summary)}")


if __name__ == "__main__":
    main()
