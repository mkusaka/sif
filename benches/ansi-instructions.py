#!/usr/bin/env python3
"""Compare one-thread ANSI record building by retired instructions on macOS."""
import argparse
import os
from pathlib import Path
import re
import statistics
import subprocess


WORKLOADS = {
    'paths': ('main', "'rareq", 'zzzz'),
    'mixed': ('かな', "'rareq", 'zzzz'),
    'cjk': ('日本', "'rareq", 'zzzz'),
    'long': ('main', "'rareq", 'zzzz'),
    'adversarial': ('aaab',),
    'dense-escapes': ('zzzz',),
    'dense-resets': ('zzzz',),
    'shift-controls': ('zzzz',),
    'tiny-ansi': ('zzzz',),
    'tsv': ('zzzz',),
    'tab-only': ('zzzz',),
    'tab-heavy': ('zzzz',),
    'plain-ansi': ('zzzz',),
    'plain': ('zzzz',),
}


def record(kind, i):
    if kind == 'adversarial':
        return '\x1b[31m' + 'a' * 800 + '\x1b[m'
    if kind == 'dense-escapes':
        return '\x1b[31mx\x1b[my' * 8 + str(i)
    if kind == 'dense-resets':
        return '\x1b[m' * 12
    if kind == 'shift-controls':
        return '\x0e\x0f' * 12
    if kind == 'tiny-ansi':
        return 'x'
    if kind == 'tsv':
        return '\x1b[35mx\x1b[m\tpath\tto\tsrc/component\tmain.rs'
    if kind == 'tab-only':
        return '\t' * 40
    if kind == 'tab-heavy':
        return 'x\t' * 20
    left, right = {
        'mixed': (f'src/módulo{i % 97}/かな/コンポーネント', '/main.rs'),
        'cjk': ('東京都港区/日本語の文書/検索対象のファイル', '/読み方'),
        'long': (('component/path/' * 53)[:784], '/main.rs'),
    }.get(kind, (f'src/module{i % 97}/component', '/main.rs'))
    suffix = (f'{i:08}' if kind == 'long' else str(i)) + right
    if i % 101 == 0:
        suffix = suffix[:-5] + 'rareq' if kind == 'long' else suffix + '/rareq'
    if kind in ('plain-ansi', 'plain'):
        return left + suffix
    return f'\x1b[3{i % 8}m{left}\x1b[m{suffix}'


def measure(binary, source, options, query, env):
    with source.open('rb') as stdin:
        proc = subprocess.run(
            ['/usr/bin/time', '-l', binary, '--threads=1', *options, '-f', query],
            stdin=stdin, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
            env=env, timeout=30, text=True,
        )
    m = re.search(r'(\d+)\s+instructions retired', proc.stderr)
    if proc.returncode not in (0, 1) or not m:
        raise RuntimeError(proc.stderr)
    return int(m[1]), proc.returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('before')
    parser.add_argument('after')
    parser.add_argument('fixtures', type=Path)
    parser.add_argument('--rows', type=int, default=100_000)
    parser.add_argument('--rounds', type=int, default=5)
    parser.add_argument('--corpus', action='append', choices=WORKLOADS)
    args = parser.parse_args()
    if args.rows < 1 or args.rounds < 1:
        parser.error('--rows and --rounds must be positive')
    args.fixtures.mkdir(parents=True, exist_ok=True)
    paths = [str(Path(binary).resolve()) for binary in (args.before, args.after)]
    env = {k: v for k, v in os.environ.items() if not k.startswith('FZF_')}
    print('corpus\tquery\tbefore\tafter\tratio', flush=True)
    for kind in args.corpus or WORKLOADS:
        source = args.fixtures / kind
        with source.open('w', encoding='utf-8', newline='\n') as out:
            for i in range(args.rows):
                out.write(record(kind, i) + '\n')
        options = [] if kind == 'plain' else ['--ansi']
        for query in WORKLOADS[kind]:
            counts = [[], []]
            for run in range(args.rounds):
                statuses = set()
                for i in (run % 2, 1 - run % 2):
                    count, status = measure(paths[i], source, options, query, env)
                    counts[i].append(count)
                    statuses.add(status)
                if len(statuses) != 1:
                    raise RuntimeError(f'{kind}, {query}: different exit statuses')
            before, after = map(statistics.median, counts)
            print(f'{kind}\t{query}\t{before:.0f}\t{after:.0f}\t{after/before:.4f}', flush=True)


if __name__ == '__main__':
    main()
