#!/usr/bin/env python3
"""Compare filter stdout, stderr, and exit codes against a supplied fzf binary."""
import argparse
import concurrent.futures
import itertools
import os
import random
import subprocess


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('sif')
    parser.add_argument('fzf')
    parser.add_argument('--rows', type=int, default=24000)
    args = parser.parse_args()
    rng = random.Random(413)
    words = [b'alpha', b'alphabet', b'ALPHA', b'beta', b'bravo', b'delta', 'über'.encode(),
             'u\u0308ber'.encode(), '新しい'.encode(), b'\xffalpha', b'\xe2\x82', b'']
    rows = []
    for i in range(args.rows):
        a, b, c = rng.choices(words, k=3)
        if i % 4 == 0:
            b = b'\033[31;44m' + b + b'\033[m'
        if i % 41 == 0:
            c += b'\b!'
        if i % 67 == 0:
            c += b'\nmultiline'
        if i % 73 == 0:
            b += b'\r'
        rows.append(b'%d:%s/%s:%s  ' % (i, a, b, c))
    datasets = {sep: sep.join(rows) + sep for sep in (b'\0', b'\n')}
    env = {k: v for k, v in os.environ.items() if not k.startswith('FZF_')}
    opts = [[], ['--no-sort'], ['--no-sort', '--sync'], ['--tac'], ['--no-sort', '--tac'],
            ['--no-sort', '--header-lines=17'], ['--ansi', '--header-lines=14', '--print-query'],
            ['--tail=1255', '--header-lines=420', '--tac', '--ansi'],
            ['--tail=22000', '--header-lines=9000'],
            ['--ansi', '-d:', '--nth=2', '--tiebreak=begin,length'],
            ['--ansi', '-d[:/]+', '--nth=2..3', '--tiebreak=end,length'],
            ['--ansi', '-d[\ufffd:]+', '--nth=2..3'],
            ['--no-sort', '-d(?:)', '--nth=2..'],
            ['--ansi', '-d:', '--tiebreak=pathname,length'],
            ['--tiebreak=chunk,begin,end'], ['--scheme=path'], ['--scheme=history'],
            ['--ansi', '-d:', '--with-nth=2,3', '--nth=1', '--tac'],
            ['-d:', '--with-nth={2}/{1}', '--accept-nth=3,1'],
            ['--ansi', '-d:', '--accept-nth=2'], ['--no-extended', '--algo=v1', '--no-sort'],
            ['--exact', '--literal', '--no-sort'],
            ['--read0', '--print0', '--ansi', '--no-sort', '--print-query'],
            ['--read0', '--print0', '--ansi', '-d:', '--with-nth=2..', '--tail=2200']]
    queries = ['', 'a', 'alpha', 'ALPHA', 'a a', '^[', '^alpha', 'alpha$', 'über', 'u\u0308ber',
               "'beta'", '!delta | bravo', '!delta !beta', '| | bravo', '新', '\ufffd']

    def compare(case):
        options, query = case
        arguments = ['--threads=2', *options, '--filter', query]
        source = datasets[b'\0' if '--read0' in options else b'\n']
        ref, actual = [subprocess.run([program, *arguments], input=source, capture_output=True,
                                      env=env, timeout=15) for program in [args.fzf, args.sif]]
        if (ref.returncode, ref.stdout, ref.stderr) != (actual.returncode, actual.stdout, actual.stderr):
            offset = next((i for i, (a, b) in enumerate(zip(ref.stdout, actual.stdout)) if a != b),
                          min(len(ref.stdout), len(actual.stdout)))
            return (f'{arguments!r}: exits {ref.returncode}/{actual.returncode}; first output mismatch '
                    f'at {offset}: {ref.stdout[offset:offset+50]!r} / {actual.stdout[offset:offset+50]!r}; '
                    f'stderr {ref.stderr!r} / {actual.stderr!r}')
        return None

    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        failures = list(filter(None, pool.map(compare, itertools.product(opts, queries))))
    for failure in failures:
        print(failure)
    print(f'{len(opts) * len(queries) - len(failures)}/{len(opts) * len(queries)} comparisons passed')
    return bool(failures)


if __name__ == '__main__':
    raise SystemExit(main())
