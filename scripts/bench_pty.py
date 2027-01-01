"""Minimal PTY terminal replies and timestamped frame detection."""

import ctypes
import os
import select
import time


def mach_milliseconds_per_tick(lib):
    """proc_pidinfo/proc_pid_rusage CPU fields use Mach ticks on macOS."""
    timebase = (ctypes.c_uint32 * 2)()
    if lib.mach_timebase_info(ctypes.byref(timebase)) != 0 or not timebase[1]:
        raise RuntimeError('could not read Mach timebase')
    return timebase[0] / timebase[1] / 1e6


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


