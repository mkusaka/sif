#!/usr/bin/env python3
"""Compare retired instructions for the byte and decoded-rune search paths on macOS."""

import argparse
import os
from pathlib import Path
import re
from statistics import median
import subprocess
from tempfile import TemporaryDirectory

from filter import generate


QUERIES = {
    'paths': ('rs', 'zzzz', 'qqqq'),
    'mixed': ('abc', 'main', 'zzzz', '日本'),
    'cjk': ('日本', '東京', '京語', '界界'),
    'long': ("'main", "'needle", "'nomatch", "'aaab"),
    'decoded-long': ('日本', '京語', '界界', '語', 'aaab'),
}


def fixture(path, corpus):
    if corpus in ('paths', 'mixed', 'cjk'):
        generate(path, corpus, 200_000)
        if corpus != 'paths':
            every, marker = (11, 'カナ/café/') if corpus == 'mixed' else (3, '日本語／')
            lines = path.read_text(encoding='utf-8').splitlines()
            with path.open('w', encoding='utf-8') as out:
                for i, line in enumerate(lines):
                    out.write((marker if i % every == 0 else '') + line + '\n')
        return

    frequent, rare, head = (' main', ' needle', '') if corpus == 'long' else (' 日本語', ' 東京語', '漢')
    with path.open('w', encoding='utf-8') as out:
        for i in range(50_000):
            suffix = f' {i:05d}' + (frequent if i % 3 == 0 else '') + (rare if i % 997 == 0 else '')
            out.write(head + 'a' * (800 - len(head) - len(suffix)) + suffix + '\n')


def instructions(binary, path, query, env):
    with path.open('rb') as source:
        result = subprocess.run(
            ['/usr/bin/time', '-l', binary, '--threads=1', '-f', query],
            stdin=source, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
            text=True, env=env, timeout=25,
        )
    stat = re.search(r'(\d+)\s+instructions retired', result.stderr)
    if result.returncode not in (0, 1) or stat is None:
        raise RuntimeError(f'{binary} on {path.name} / {query!r}: {result.stderr}')
    return int(stat[1]), result.returncode


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('before', type=Path)
    parser.add_argument('after', type=Path)
    parser.add_argument('--rounds', type=int, default=5)
    parser.add_argument('--corpus', choices=QUERIES, action='append')
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error('--rounds must be positive')
    binaries = [args.before.resolve(strict=True), args.after.resolve(strict=True)]
    env = {k: v for k, v in os.environ.items() if not k.startswith('FZF_')}
    target = Path(__file__).resolve().parent.parent / 'target'
    target.mkdir(exist_ok=True)
    print('| Corpus / query | Before | After | Change |')
    print('| --- | ---: | ---: | ---: |')
    with TemporaryDirectory(prefix='rune-scan-', dir=target) as directory:
        for corpus in args.corpus or QUERIES:
            path = Path(directory) / corpus
            fixture(path, corpus)
            for query in QUERIES[corpus]:
                samples = [[], []]
                exits = set()
                for trial in range(args.rounds):
                    for i in (trial % 2, 1 - trial % 2):
                        count, code = instructions(binaries[i], path, query, env)
                        samples[i].append(count)
                        exits.add(code)
                if len(exits) != 1:
                    raise RuntimeError(f'{corpus} / {query!r}: different exit statuses')
                before, after = map(median, samples)
                print(f'| {corpus} / `{query}` | {before:,.0f} | {after:,.0f} | '
                      f'{(after / before - 1) * 100:+.2f}% |', flush=True)
            path.unlink()


if __name__ == '__main__':
    main()
