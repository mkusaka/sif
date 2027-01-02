#!/usr/bin/env python3
"""Count the instructions of filter commands with callgrind and compare them with recorded budgets.

Counts depend on the compiler, the target and the CPU features that memchr selects, but not on the
load of the machine. Run with --write after an intended change and commit the result.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

BUDGETS = Path(__file__).resolve().parent.parent / 'benches' / 'instructions.json'
RECORDS = 10_000
TOLERANCE = 0.03


def corpora():
    n = range(RECORDS)
    return {
        'paths': [f'src/module{i % 97}/component_{i}/main.test.rs' for i in n],
        'mixed': [f'src/módulo{i % 97}/コンポーネント_{i}/main.test.rs' for i in n],
        'cjk': [f'東京都港区/日本語の文書/第{i}号/検索対象のファイル' for i in n],
        'ansi': [f'\x1b[3{i % 8}msrc/module\x1b[0m/component_{i}/main.rs' for i in n],
        'fields': [f'{i}\tsrc/module{i % 97}/main.rs\tfoo bar\tlast' for i in n],
        'long': [' '.join(f'src/module{j % 97}/component_{j}/main.rs' for j in range(i, i + 25))
                 for i in range(RECORDS // 25)],
    }


CASES = {
    'build/paths': ('paths', ['-f', 'zqxj']),
    'build/mixed': ('mixed', ['-f', 'zqxj']),
    'build/cjk': ('cjk', ['-f', 'zqxj']),
    'build/ansi': ('ansi', ['--ansi', '-f', 'zqxj']),
    'build/with-nth': ('fields', ['-d', '\t', '--with-nth={2} {1}', '-f', 'zqxj']),
    'print/all': ('paths', ['-f', '']),
    'print/stream': ('paths', ['+s', '-f', 'main']),
    'print/accept-nth': ('fields', ['-d', '\t', '--accept-nth=2', '-f', '']),
    'fuzzy/paths': ('paths', ['-f', 'scmain']),
    'fuzzy/one': ('paths', ['-f', 'e']),
    'fuzzy/mixed': ('mixed', ['-f', 'main']),
    'fuzzy/cjk': ('cjk', ['-f', '日本']),
    'fuzzy/long': ('long', ['-f', 'scmain']),
    'fuzzy/v1': ('paths', ['--algo=v1', '-f', 'scmain']),
    'exact/paths': ('paths', ['-f', "'main"]),
    'exact/cjk': ('cjk', ['-f', "'検索"]),
    'exact/long': ('long', ['-f', "'main"]),
    'exact/inverse': ('paths', ['-f', '!e']),
    'prefix': ('paths', ['-f', '^src']),
    'suffix': ('paths', ['-f', 'rs$']),
    'nth/tab': ('fields', ['-d', '\t', '--nth=2', '-f', 'main']),
    'nth/awk': ('fields', ['--nth=2', '-f', 'main']),
    'nth/regex': ('fields', ['-d', '[\t ]+', '--nth=2', '-f', 'main']),
    'sort/tac': ('paths', ['--tac', '-f', 'main']),
    'sort/begin': ('paths', ['--tiebreak=begin,chunk', '-f', 'main']),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('binary')
    parser.add_argument('--write', action='store_true', help='record the counts as the new budgets')
    parser.add_argument('-j', '--jobs', type=int, default=os.cpu_count())
    opts = parser.parse_args()
    budgets = json.loads(BUDGETS.read_text()) if BUDGETS.exists() else {}
    with tempfile.TemporaryDirectory() as tmp:
        for name, lines in corpora().items():
            Path(tmp, name).write_text('\n'.join(lines) + '\n', encoding='utf-8')
        env = {'PATH': os.environ['PATH'], 'HOME': tmp, 'LC_ALL': 'C.UTF-8'}

        def count(case):
            corpus, args = CASES[case]
            command = ['valgrind', '--tool=callgrind', '--callgrind-out-file=/dev/null', opts.binary,
                       '--threads=1', *args]
            with open(Path(tmp, corpus), 'rb') as source:
                proc = subprocess.run(command, stdin=source, stdout=subprocess.DEVNULL,
                                      stderr=subprocess.PIPE, env=env, text=True)
            # Exit status 1 means that nothing matched.
            found = re.search(r'Collected : (\d+)', proc.stderr)
            if proc.returncode not in (0, 1) or not found:
                raise RuntimeError(f'{case}: status {proc.returncode}\n{proc.stderr[-2000:]}')
            return int(found[1])

        with ThreadPoolExecutor(opts.jobs) as pool:
            counts = dict(zip(CASES, pool.map(count, CASES)))
    failed = []
    print(f'{"case":18}{"per record":>12}{"change":>9}')
    for case, instructions in counts.items():
        budget = budgets.get(case)
        change = instructions / budget - 1 if budget else 0
        if change > TOLERANCE:
            failed.append(case)
        note = '  over budget' if change > TOLERANCE else '  record it' if change < -TOLERANCE else ''
        print(f'{case:18}{instructions / RECORDS:12.0f}{change:+9.1%}{note}' if budget
              else f'{case:18}{instructions / RECORDS:12.0f}      new')
    text = json.dumps(counts, indent=2) + '\n'
    if opts.write:
        BUDGETS.write_text(text)
    elif set(budgets) != set(CASES):
        print(f'\nCases and budgets differ. Record these in {BUDGETS.name}:\n{text}')
    if failed:
        print(f'More than {TOLERANCE:.0%} over budget: {", ".join(failed)}')
    return bool(failed)


if __name__ == '__main__':
    sys.exit(main())
