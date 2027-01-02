#!/usr/bin/env python3
"""Compare how two binaries start a popup with --tmux, using fake tmux and zellij commands.

The fakes record their arguments, standard input state and the generated script, so that no
multiplexer is needed. Paths of temporary files and of the binaries are normalized.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
import difflib
import itertools
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

FAKE = r'''#!/usr/bin/env python3
import json, os, re, sys
args = sys.argv[1:]
record = {'command': os.path.basename(sys.argv[0]), 'args': args, 'scripts': []}
script = ''
for word in re.findall(r"/[^\s']*fzf-[\w.-]+", ' '.join(args)):
    if os.path.isfile(word) and not word.endswith('.code'):
        script = open(word, errors='surrogateescape').read()
        record['scripts'].append(script)
status = int(os.environ.get('FAKE_STATUS', '0'))
# Behave like the finder in the popup: read the list and return a selection.
pipes = re.search(r"""< ["']([^"']+)["'] > ["']([^"']+)["']""", script)
if pipes:
    record['input'] = open(pipes[1]).read()
    with open(pipes[2], 'w') as output:
        if status == 0:
            output.write('two\n')
# A floating pane reports its status through a file.
code = re.search(r"echo \$\? > '?([^\s';]+\.code)", ' '.join(args).replace("'\\''", "'"))
if code and 'display-message' not in args:
    open(code[1], 'w').write(f'{status}\n')
with open(os.environ['FAKE_LOG'], 'a') as log:
    log.write(json.dumps(record) + '\n')
if 'display-message' in args:
    sys.stdout.write(os.environ.get('FAKE_TMUX_INFO', ''))
sys.exit(status if 'display-message' not in args else 0)
'''

INFO = {
    'tmux-3.5': '',
    'tmux-3.7': '120 40\nnew-pane (newp) [-bdefhIPvZ] [-c start-directory] [-x width]\n',
    'tmux-3.8': '121 41\nnew-pane (newp) [-AbdefhIPvZ] [-c start-directory] [-x width]\n',
    'tmux-tiny': '2 2\nnew-pane (newp) [-A]\n',
}
POPUPS = ['--tmux', '--tmux=center', '--tmux=top,40%', '--tmux=bottom,80%,10', '--tmux=left,30',
          '--tmux=right,50%,100%', '--tmux=center,100%,60%,border-native', '--tmux=up,border-native',
          '--popup=70%', '--popup=right,3,3']
EXTRA = [[], ['--border'], ['--border=none'], ['--border-label= a;b #{c} \x1b[31mred\x1b[m '],
         ['--border=rounded', '--border-label=x'], ["--prompt=it's > ", '--query=a "b" $c `d`;'],
         ['--print0', '--multi', '--bind=enter:become(echo {})'], ['--no-border', '--border-label=-l'],
         ['--preview=cat {}', '--margin=1,2', '--no-input']]


def run(binary, args, env, work, stdin):
    log = work / 'log'
    log.write_text('')
    env = dict(env, FAKE_LOG=str(log))
    proc = subprocess.run([binary, *args], env=env, cwd=work, input=stdin,
                          capture_output=True, timeout=10)
    # A floating pane is awaited by processes that run side by side: one polls the session, so its
    # calls are left out, and the others are compared in a fixed order.
    calls = [json.loads(line) for line in log.read_text().splitlines()]
    calls = sorted((c for c in calls if 'has-session' not in c['args']), key=json.dumps)
    text = json.dumps([calls, proc.returncode, proc.stdout.decode(errors='replace'),
                       proc.stderr.decode(errors='replace')], indent=1, ensure_ascii=False)
    text = text.replace(os.path.realpath(binary), 'BINARY').replace(binary, 'BINARY')
    # The Go version puts the paths of its pipes in double quotes.
    text = re.sub(r'([<>] )(?:\\"|\')(/[^"\'\\]+)(?:\\"|\')', r"\1'\2'", text)
    names = {}
    return re.sub(r'fzf-[\w-]*?\d[\w-]*', lambda m: names.setdefault(m[0], f'TEMP{len(names)}'), text)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument('reference')
    parser.add_argument('candidate')
    parser.add_argument('-j', '--jobs', type=int, default=8)
    parser.add_argument('-v', '--verbose', action='store_true')
    opts = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(os.path.realpath(tmp))
        fakes = root / 'bin'
        fakes.mkdir()
        for name in ('tmux', 'zellij'):
            (fakes / name).write_text(FAKE)
            (fakes / name).chmod(0o755)
        base = {'PATH': f'{fakes}:/usr/bin:/bin:' + os.path.dirname(sys.executable),
                'SHELL': '/bin/sh', 'FOO': "it's\nmulti;line", 'LC_ALL': 'C.UTF-8'}
        tmux = dict(base, TMUX='/tmp/fake,1,0', TMUX_PANE='%7')
        hosts = [(name, dict(tmux, FAKE_TMUX_INFO=info)) for name, info in INFO.items()]
        hosts.append(('tmux-no-pane', dict(base, TMUX='/tmp/fake,1,0')))
        hosts.append(('zellij', dict(base, ZELLIJ='0', ZELLIJ_PANE_ID='3')))
        hosts.append(('zellij-in-tmux', dict(tmux, ZELLIJ='0', ZELLIJ_PANE_ID='3')))

        def compare(case):
            i, ((host, env), popup, extra) = case
            work = root / f'case{i}'
            work.mkdir()
            env = dict(env, HOME=str(work), TMPDIR=str(work), FAKE_STATUS=str([0, 1, 130][i % 3]))
            args = [popup, *extra]
            # The Go version can exit before it has copied the output of a fast popup.
            for _ in range(5):
                results = [run(b, args, env, work, b'one\ntwo\n')
                           for b in (opts.reference, opts.candidate)]
                if results[0] == results[1]:
                    break
            return host, args, results

        # Every pair of host and popup, each with a rotating half of the extra options.
        cases = [(i, case) for i, case in enumerate(itertools.product(hosts, POPUPS, EXTRA))
                 if (i // len(EXTRA) + i) % 2 == 0]
        total, failed = len(cases), 0
        with ThreadPoolExecutor(opts.jobs) as pool:
            for host, args, (reference, candidate) in pool.map(compare, cases):
                if reference == candidate:
                    continue
                failed += 1
                print(f'differ: {host} {args}')
                if opts.verbose or failed <= 3:
                    print('\n'.join(itertools.islice(difflib.unified_diff(
                        reference.splitlines(), candidate.splitlines(), 'reference', 'candidate',
                        lineterm='', n=0), 24)))
    print(f'{total - failed} of {total} popup commands are the same')
    return failed != 0


if __name__ == '__main__':
    sys.exit(main())
