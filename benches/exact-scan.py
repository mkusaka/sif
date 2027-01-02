#!/usr/bin/env python3
"""Interleave exact-filter instruction counts on macOS (one matcher thread)."""

import argparse
import os
from pathlib import Path
import re
from statistics import median
import subprocess
from tempfile import TemporaryDirectory

from filter import generate


COMMON = ("'e", "'ea", "'src", "'/main", "'aaab", '!e', "'main")
QUERIES = {
    'paths': COMMON + ("'fzf", "'nomatch", "'MAIN"),
    'mixed': ("'main", "'cafe", "'カナ", "'日本", "'nomatch"),
    'cjk': COMMON + ("'日本", "'東京", "'京語", "'界界"),
    'long': COMMON + ("'needle", "'nomatch", "'MAIN"),
    'decoded-long': COMMON + ("'日本", "'京語", "'界界"),
    'dense-cjk': ("'漢", "'漢字", '!漢', "'字字字郎"),
    'dense': ("'e", "'ea", '!e', "'aaab"),
    'dense-short': ("'e", "'ea", '!e', "'aaab"),
    'dense-offset': ("'e", "'ea", '!e', "'aaab"),
}


def fixture(path, corpus):
    if corpus in ('paths', 'mixed', 'cjk'):
        generate(path, corpus, 200_000)
        if corpus == 'mixed':
            lines = path.read_text(encoding='utf-8').splitlines()
            with path.open('w', encoding='utf-8') as out:
                for i, line in enumerate(lines):
                    out.write(('カナ/café/' if i % 11 == 0 else '') + line + '\n')
        return

    with path.open('w', encoding='utf-8') as out:
        for i in range(200_000 if corpus == 'dense-short' else 50_000):
            prefix = 'x' * 40 if corpus == 'dense-offset' else ''
            if corpus == 'decoded-long':
                unit, suffix = '漢a', ' 日本語 main' if i % 3 == 0 else ''
            elif corpus == 'dense-cjk':
                prefix = '文' * 40
                unit, suffix = ('漢', '漢字', '漢世界語', '字')[i % 4], ' 文郎' + '山' * 40
            elif corpus == 'long':
                unit, suffix = 'a', ' src/MAIN main' if i % 3 == 0 else ''
                suffix += ' needle' if i % 997 == 0 else ''
            else:
                # Internal hits with no boundary bonus, separated by 0, 1 or 3 misses.
                unit, suffix = ('e', 'ex', 'exxx', 'a')[i % 4], ' axb'
            suffix += f' {i:05d}'
            width = 48 if corpus == 'dense-short' else 800
            n = width - len(prefix) - len(suffix)
            out.write(prefix + (unit * ((n + len(unit) - 1) // len(unit)))[:n] + suffix + '\n')


def instruction_runs(binary, source, query, backwards, env):
    direction = ['--tiebreak=end'] if backwards else []
    with source.open('rb') as data:
        result = subprocess.run(
            ['/usr/bin/time', '-l', binary, '--threads=1', *direction, '-f', query],
            stdin=data, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
            text=True, env=env, timeout=25,
        )
    stat = re.search(r'(\d+)\s+instructions retired', result.stderr)
    if result.returncode not in (0, 1) or stat is None:
        raise RuntimeError(f'{binary} on {source.name} / {query!r}: {result.stderr}')
    return int(stat[1]), result.returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binaries', nargs='+', type=Path, help='baseline followed by candidates')
    parser.add_argument('--corpus', choices=QUERIES, action='append')
    parser.add_argument('--query', action='append', help='replace the selected corpora’s queries')
    parser.add_argument('--direction', choices=('both', 'forward', 'backward'), default='both')
    parser.add_argument('--rounds', type=int, default=5)
    args = parser.parse_args()
    if len(args.binaries) < 2 or args.rounds < 1:
        parser.error('need at least two binaries and one round')
    bins = [p.resolve(strict=True) for p in args.binaries]
    env = {k: v for k, v in os.environ.items() if not k.startswith(('FZF_', 'SIF_'))}
    target = Path(__file__).resolve().parent.parent / 'target'
    target.mkdir(exist_ok=True)
    header = ['Corpus / query / direction', bins[0].name, *(b.name for b in bins[1:])]
    print('| ' + ' | '.join(header) + ' |')
    print('| --- ' + '| ---: ' * len(bins) + '|')
    with TemporaryDirectory(prefix='exact-scan-', dir=target) as directory:
        for corpus in args.corpus or QUERIES:
            source = Path(directory) / corpus
            fixture(source, corpus)
            for query in args.query or QUERIES[corpus]:
                for backwards in (False, True):
                    label = 'backward' if backwards else 'forward'
                    if args.direction not in ('both', label):
                        continue
                    samples = [[] for _ in bins]
                    statuses = set()
                    for trial in range(args.rounds):
                        for offset in range(len(bins)):
                            i = (trial + offset) % len(bins)
                            count, status = instruction_runs(bins[i], source, query, backwards, env)
                            samples[i].append(count)
                            statuses.add(status)
                    if len(statuses) != 1:
                        raise RuntimeError(f'{corpus} / {query!r}: exit status mismatch')
                    before, *after = map(median, samples)
                    cells = [f'{corpus} / `{query}` / {label}', f'{before:,.0f}']
                    cells.extend(f'{n:,.0f} ({(n / before - 1) * 100:+.2f}%)' for n in after)
                    print('| ' + ' | '.join(cells) + ' |', flush=True)
            source.unlink()


if __name__ == '__main__':
    main()
