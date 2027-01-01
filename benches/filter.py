#!/usr/bin/env python3
"""Generate deterministic corpora and interleave the two binaries' filter benchmarks."""

import argparse
import os
from pathlib import Path
import random
import re
from statistics import median
import subprocess
from tempfile import TemporaryDirectory


QUERIES = {
    'paths': ('fzm', 'zzzz', 'a', "src 'main !lib", 'p'),
    'mixed': ('fzm', 'zzzz', 'a', "src 'main !lib"),
    'prose': ('qbf', 'zzzz', 'a'),
    'cjk': ('東京', '漢語文', 'fzm'),
    'long': ('fzm', 'zzzz', 'a'),
}


def generate(path, corpus, rows):
    rng = random.Random(413)
    projects = ('sif', 'fzf', 'zeta', 'maze', 'fizz', 'zzzz', 'quartz', 'alpha', 'fuzzy', 'core')
    parts = ('main', 'lib', 'algo', 'result', 'chunk', 'token', 'theme', 'finder')
    sentences = (
        'the quick brown fox jumps over the lazy dog',
        'a small collection of observations and notes',
        'Reading is a conversation with another mind',
        'Watch how the light changes throughout the day',
        'Pack my box with five dozen liquor jugs',
        'Clouds wander above a still and empty road',
    )
    mixed = ('src', 'finder', 'fuzzy', 'main', 'lib', 'test', 'config', 'README', 'index',
             'matcher', 'node_modules', 'pattern', 'api', 'Terminal', 'Handler', 'utils', '日本語', 'café')
    cjk = ('東京の新しい図書館', '中文語言學習與練習', '漢字の文章を書きます',
           '서울의 대중 교통과 도서관', '廣州和深圳之間的火車')
    with path.open('w', encoding='utf-8', newline='\n') as out:
        for i in range(rows):
            if corpus == 'paths':
                # Rare successful matches and a mix of lower and uppercase paths.
                project = rng.choice(projects if i % 97 == 0 else projects[:5] + projects[6:])
                part = rng.choice(parts)
                case = (str.upper if i % 17 == 0 else str.capitalize if i % 7 == 0 else str)
                line = f'work/{case(project)}/crates/{rng.choice(parts)}/src/{case(part)}_{i:x}.rs'
            elif corpus == 'mixed':
                line = '/'.join(rng.choices(mixed, k=rng.randrange(2, 8))) + f'{i}.rs'
            elif corpus == 'prose':
                line = '. '.join(rng.choices(sentences, k=2)) + f' ({i})'
            elif corpus == 'cjk':
                line = '／'.join(rng.choices(cjk, k=3)) + f'／{i:x}'
            else:
                line = ' '.join(rng.choices(sentences, k=24)) + f' ({i})'
            out.write(line + '\n')


def run(binary, source, query, duration, threads):
    env = {key: value for key, value in os.environ.items() if not key.startswith('FZF_')}
    with source.open('rb') as data:
        output = subprocess.check_output(
            [binary, f'--threads={threads}', f'--bench={duration}', '--filter', query],
            stdin=data, env=env, text=True, timeout=60,
        )
    metrics = tuple(float(re.search(rf'{metric}: ([\d.]+)ms', output)[1])
                    for metric in ('avg', 'min', 'ingestion'))
    counts = tuple(int(re.search(rf'{metric}: (\d+)', output)[1])
                   for metric in ('items', 'matches'))
    return metrics, counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('binaries', nargs='*', help='two executables (reference/baseline first)')
    parser.add_argument('--corpus', choices=[*QUERIES, 'all'], default='paths')
    parser.add_argument('--rows', type=int, help='default: 1M path records, 100K prose/CJK, 20K long')
    parser.add_argument('--query', action='append', help='override the default queries')
    parser.add_argument('--duration', default='350ms', help='duration of each --bench invocation')
    parser.add_argument('--rounds', type=int, default=4)
    parser.add_argument('--threads', type=int, default=2)
    source_args = parser.add_mutually_exclusive_group()
    source_args.add_argument('--generate', type=Path, help='only generate the selected corpus to this file')
    source_args.add_argument('--input', type=Path, help='benchmark an existing file instead of generating one')
    args = parser.parse_args()
    if min(args.rounds, args.threads, args.rows if args.rows is not None else 1) < 1:
        parser.error('rounds, threads and rows must be positive')
    corpora = tuple(QUERIES) if args.corpus == 'all' else (args.corpus,)
    defaults = {'paths': 1_000_000, 'mixed': 1_000_000, 'prose': 100_000, 'cjk': 100_000, 'long': 20_000}
    if args.input and (len(corpora) != 1 or args.rows is not None):
        parser.error('--input needs a single corpus and no --rows')
    if args.generate:
        if len(corpora) != 1 or args.binaries:
            parser.error('--generate needs a single corpus and no binaries')
        generate(args.generate, corpora[0], args.rows or defaults[corpora[0]])
        return
    if len(args.binaries) != 2:
        parser.error('expected two binaries (or --generate)')
    binaries = [str(Path(binary).resolve(strict=True)) for binary in args.binaries]
    print('corpus / query / binary | scan median / min (ms) | ingestion median / min (ms) | matches',
          flush=True)
    # Keep temporary benchmark data in the worktree, not in the system temp dir.
    with TemporaryDirectory(prefix='bench-', dir=Path(__file__).resolve().parent.parent / 'target') as tmp:
        for corpus in corpora:
            source = args.input or Path(tmp) / corpus
            if not args.input:
                generate(source, corpus, args.rows or defaults[corpus])
            for query in args.query or QUERIES[corpus]:
                samples = [[], []]
                expected = None
                for rnd in range(args.rounds):
                    for b in (rnd % 2, 1 - rnd % 2):
                        metrics, counts = run(binaries[b], source, query, args.duration, args.threads)
                        if expected is not None and expected != counts:
                            raise SystemExit(f'{corpus} {query!r}: item/match count mismatch: '
                                             f'{expected} != {counts}')
                        expected = counts
                        samples[b].append(metrics)
                for label, series in zip(('first', 'second'), samples):
                    averages, minima, ingestion = zip(*series)
                    print(f'{corpus} / {query!r} / {label} | {median(averages):.2f} / {min(minima):.2f}'
                          f' | {median(ingestion):.2f} / {min(ingestion):.2f} '
                          f'| {expected[1]}/{expected[0]}', flush=True)
            if not args.input:
                source.unlink()


if __name__ == '__main__':
    main()
