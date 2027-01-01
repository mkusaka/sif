#!/usr/bin/env python3
"""Summarize trace-event spans and decoded inputs without printing query text."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path


def phases(spans, start, end):
    work = Counter()
    intervals = defaultdict(list)
    for event in spans:
        lo = max(event['ts'], start)
        hi = min(event['ts'] + event['dur'], end)
        if hi > lo:
            work[event['name']] += hi - lo
            intervals[event['name']].append((lo, hi))
    wall = Counter()
    for name, ranges in intervals.items():
        last = start
        for lo, hi in sorted(ranges):
            wall[name] += max(0, hi - max(lo, last))
            last = max(last, hi)
    return work, wall


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('trace', type=Path)
    parser.add_argument('--require', action='append', default=[], help='fail if an event is absent')
    args = parser.parse_args()
    events = json.loads(args.trace.read_bytes())['traceEvents']
    names = {e['name'] for e in events}
    if missing := set(args.require) - names:
        parser.error(f'missing events: {", ".join(sorted(missing))}')
    events.sort(key=lambda e: e['ts'])
    spans = [e for e in events if e['ph'] == 'X']
    end = max((e['ts'] + e.get('dur', 0) for e in events), default=0)
    work, wall = phases(spans, 0, end)
    print(f'Trace duration: {end / 1000:.3f} ms')
    print(f'{"phase":30s} {"thread-ms":>10s} {"wall-ms":>10s}')
    for name, time in work.most_common():
        print(f'{name:30s} {time / 1000:10.3f} {wall[name] / 1000:10.3f}')
    counters = Counter()
    for event in events:
        if event['ph'] == 'C':
            counters[event['name']] += event['args']['delta']
    for name, delta in sorted(counters.items()):
        print(f'{name:30s} {delta:10d}')

    keys = [e['ts'] for e in events if e['name'] == 'key_decoded']
    for i, (start, stop) in enumerate(zip(keys, keys[1:] + [end]), 1):
        window = [e for e in events if start <= e['ts'] < stop]
        changed = any(e['name'] == 'query_change' for e in window)
        published = next((e['ts'] for e in window if e['name'] == 'result_final'), None)
        # Ignore prompt-only frames for search keys. For actions without a
        # query change the first flushed frame is an estimate, not a handshake.
        after = published if changed else start
        flushed = next((e['ts'] + e['dur'] for e in window
                        if e['name'] == 'flush' and after is not None and e['ts'] >= after), None)
        work, wall = phases(spans, start, flushed or stop)
        finish = f'{(flushed - start) / 1000:.3f} ms' if flushed is not None else 'no completed frame'
        detail = ', '.join(f'{name}={time / 1000:.3f}' for name, time in wall.most_common(8))
        print(f'key {i}: {finish} ({detail})')


if __name__ == '__main__':
    main()
