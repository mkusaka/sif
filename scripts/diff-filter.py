#!/usr/bin/env python3
"""Compare filter stdout, stderr, and exit codes against a supplied fzf binary."""
import argparse
import concurrent.futures
import itertools
import os
import random
import subprocess
import time


PIECES = ['alpha', 'ALPHA', 'alphabet', 'Beta', 'bravo', 'foo', 'Foo', 'fooBar', 'foo_bar', 'src', 'main.go', 'a', 'b', 'B',
          '1', '42', '/', '//', '/', '-', '_', '.', ',', ':', ':', ' ', ' ', '  ', '\t', '$', '^', "'", '!', '|', '\\',
          'über', 'u\u0308ber', 'É', 'é', '新しい', '한국어', '👩‍👧', 'ſ', 'K', 'İ', 'ı', 'ß', '\u00a0', '\u3000', '\u200b', '\ufffd']
PIECES = [piece.encode() for piece in PIECES] + [
    b'\xff', b'\xe2\x82', b'\r', b'\x01', b'\x7f', b'\b', b'x\b', b'\x0e', b'\x0f', b'\x1b', b'\x1b[', b'\x1b[31m', b'\x1b[1;44m',
    b'\x1b[m', b'\x1b[0;38;5;200m', b'\x1b[38;2;1;2;3m', b'\x1b[K', b'\x1b[4:3m', b'\x1b]8;;http://a/b\x1b\\', b'\x1b]8;;\x1b\\',
    b'\x1b]0;t\x07', b'\x1b(B', b'\x1bM', b'\x1b[?25l']
DELIMITERS = [':', '/', ' ', ',', '\t', '\\t', '[:/]', '[:/]+', ' +', '.', '\\.', 'a', 'al', '^a', 'a*', '(?:)', '$', 'é', '\\s', '[^a-z]', '|', '(', '(?i)B']
CRITERIA = ['length', 'chunk', 'pathname', 'begin', 'end', 'index']


# Long runs of ASCII records take separate paths from the reader to the matcher.
ASCII_PIECES = [piece for piece in PIECES if piece.isascii() and b'\x1b' not in piece and b'\b' not in piece]


def random_record(rng, pieces=PIECES):
    return b''.join(rng.choices(pieces, k=rng.choice([0, 1, 3, 6, 10, 25, rng.randrange(300)])))


def random_term(rng, records=()):
    if records and rng.randrange(3):
        # Part of a record, with gaps, so that most queries match something.
        text = ''.join(rng.choice(records).decode(errors='replace').split())
        at = rng.randrange(len(text) + 1)
        body = text[at:at + rng.randrange(1, 9)].replace('\0', '')
        if rng.randrange(2):
            body = ''.join(ch for ch in body if rng.randrange(4))
        return rng.choice(['', '', '', '', '!', '^', "'"]) + rng.choice([body, body, body.lower()])
    body = ''.join(rng.choices(['a', 'b', 'al', 'A', 'B', 'F', 'foo', 'fb', 'é', 'e', 'u', 'ü', '新', '/', '.', '-', '1', 'k', 's', 'i', 'ß', "'",
                                '$', '^', '!', '\\', '\\ ', '|'], k=rng.choice([0, 1, 1, 2, 3, 5])))
    return rng.choice(['', '', '', '!', '^', "'", "!'", '!^', "^'"]) + body + rng.choice(['', '', '', '$', "'"])


def random_ranges(rng):
    def bound():
        return rng.choice(['', str(rng.randrange(1, 6)), str(-rng.randrange(1, 6))])
    return ','.join(rng.choice([f'{bound()}..{bound()}', bound() or '1']) for _ in range(rng.choice([1, 1, 2, 3])))


def random_options(rng):
    options = []
    def maybe(chance, option):
        if rng.random() < chance:
            options.append(option)
    maybe(.35, '--ansi')
    maybe(.3, rng.choice(['+i', '-i', '--smart-case']))
    maybe(.15, '--literal')
    maybe(.2, rng.choice(['--algo=v1', '--algo=v2']))
    maybe(.15, '--exact')
    maybe(.15, '--no-extended')
    maybe(.25, '--scheme=' + rng.choice(['default', 'path', 'history']))
    maybe(.35, '--tiebreak=' + ','.join(sorted(rng.sample(CRITERIA, rng.randrange(1, 4)), key=lambda name: name == 'index')))
    maybe(.25, '--tac')
    maybe(.25, '--no-sort')
    maybe(.1, '--sync')
    maybe(.2, f'--tail={rng.choice([1, 2, 10, 999, 1000, 1001, 2500])}')
    maybe(.2, f'--header-lines={rng.choice([0, 1, 3, 50, 1000, 1200])}')
    maybe(.5, '--delimiter=' + rng.choice(DELIMITERS))
    maybe(.4, '--nth=' + random_ranges(rng))
    def template():
        if rng.randrange(2):
            return random_ranges(rng)
        return ''.join(rng.choice(['{' + random_ranges(rng) + '}', '{n}', ' ', ':', 'x', '\x1b[32m', '{}']) for _ in range(rng.randrange(4))) + '{1..2}'
    maybe(.25, '--with-nth=' + template())
    maybe(.25, '--accept-nth=' + template())
    maybe(.15, '--read0')
    maybe(.15, '--print0')
    maybe(.15, '--print-query')
    rng.shuffle(options)
    return options


# Values that are valid by themselves. Splicing them gives near misses that reach the error paths.
VALUES = {
    '--height': ['40%', '~50%', '-5', '10', '100%', '~-3'], '--min-height': ['10', '10+', '-1'],
    '--margin': ['1', '1,2', '1,2%,3', '1,2,3,4%'], '--padding': ['1', '5%,2', '1,2,3,4'],
    '--nth': ['1', '..', '2..', '-1', '..-2', '1,2..3', '0'], '--with-nth': ['1', '{1}:{2..}', '{n}', '..'],
    '--tiebreak': ['length', 'begin,end', 'index', 'chunk,pathname', 'length,length'], '--scheme': ['path', 'history', 'default'],
    '--layout': ['reverse', 'default', 'reverse-list'], '--border': ['rounded', 'none', 'line', 'bold', 'top'],
    '--border-label-pos': ['3', '-2:bottom', 'center', 'top'], '--info': ['inline', 'hidden', 'inline:x', 'right', 'inline-right:y', 'default'],
    '--preview-window': ['up,50%', 'right,30%,border-left,wrap', '+{2}-/2,~3', 'hidden', '<80(up,40%)', 'follow,cycle', 'nowrap,noinfo', '3'],
    '--color': ['dark', 'light,fg:1', 'bg:#102030,hl:-1:bold', '16', 'bw', 'pointer:red:underline', 'fg+:reverse', 'base16'],
    '--bind': ['ctrl-a:up', 'a:down+up', 'change:reload(ls)', 'ctrl-x,f2:execute:ls {}', 'enter:become[vi {}]', 'alt-a:change-preview-window(up|down)',
               'start:unbind(a,b)', 'ctrl-t:transform~x~', 'esc:change-nth(1|2)', 'space:put(a)', 'f1:toggle-sort,f2:abort'],
    '--expect': ['ctrl-a', 'ctrl-a,alt-b', 'f1,enter', 'a,,b', 'double-click'], '--toggle-sort': ['ctrl-r', 'a', 'f13'],
    '--tabstop': ['8', '0', '-1'], '--multi': ['3', '0', '-1'], '--tail': ['10', '0', '-1'], '--threads': ['1', '0', '-1'],
    '--history-size': ['10', '0'], '--hscroll-off': ['10', '-1'], '--scroll-off': ['3', '-1'], '--jump-labels': ['abc', 'é', ''],
    '--pointer': ['>', '>>', '新', 'abc'], '--marker': ['*', '**', 'abc'], '--marker-multi-line': ['abc', '╻┃╹', 'ab'], '--gutter': ['x', 'xy', ' '],
    '--ellipsis': ['..', 'abc', 'abcdef'], '--scrollbar': ['|', '||', '|||'], '--gap': ['1', '0', '-1'], '--wrap-sign': ['>', '↳ '],
    '--tmux': ['center', 'right,40%', 'top,30%,20%', 'border-native', 'bottom,1,2'], '--walker': ['file,dir', 'hidden,follow', 'file', 'x'],
    '--walker-skip': ['.git,a', ''], '--listen': ['0', 'localhost:0', '99999', 'a:b:c'], '--style': ['full', 'minimal', 'default', 'full:double'],
    '--delimiter': ['[', '(', 'a(', '\\', '[a-', 'a{2', '*'], '--algo': ['v1', 'v2', 'v3'], '--list-border': ['top', 'x'], '--header-border': ['line', ''],
    '--ghost': ['x'], '--id-nth': ['1', '..', '0'], '--freeze-left': ['1', '-1'], '--freeze-right': ['1', 'x'], '--nonsense': ['1'],
}
TOKENS = [',', ':', '+', '-', '%', '~', '(', ')', '[', ']', '|', '0', '7', '999', ' ', '', '{', '}', 'x', '..', '<', '新', '.5', '1.5', '#12345', '#ggg']


def random_invalid_option(rng):
    flag = rng.choice(list(VALUES))
    value = rng.choice(VALUES[flag])
    for _ in range(rng.choice([0, 1, 1, 2])):
        at = rng.randrange(len(value) + 1)
        kind = rng.randrange(4)
        if kind == 0:
            value = value[:at] + rng.choice(TOKENS) + value[at:]
        elif kind == 1:
            value = value[:at]
        elif kind == 2:
            value = value[:at] + value[at + 1:]
        else:
            value += rng.choice([',', ':', '']) + rng.choice(VALUES[flag])
    options = [f'{flag}={value}'] if rng.randrange(5) else [flag, value]
    if rng.randrange(8) == 0:
        options = [flag]
    return options + (random_options(rng)[:1] if rng.randrange(3) == 0 else [])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('sif')
    parser.add_argument('fzf')
    parser.add_argument('--rows', type=int, default=24000)
    parser.add_argument('--seed', type=int, default=413)
    parser.add_argument('--seconds', type=float, help='run randomized cases for this many seconds')
    parser.add_argument('--failures', type=int, default=1, help='stop a randomized run after this many differences')
    args = parser.parse_args()
    if args.seconds is not None and args.seconds <= 0:
        parser.error('--seconds must be positive')
    rng = random.Random(args.seed)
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
        options, query, source = case
        arguments = ['--threads=2', *options, '--filter', query]
        ref, actual = [subprocess.run([program, *arguments], input=source, capture_output=True,
                                      env=env, timeout=15) for program in [args.fzf, args.sif]]
        if (ref.returncode, ref.stdout, ref.stderr) != (actual.returncode, actual.stdout, actual.stderr):
            offset = next((i for i, (a, b) in enumerate(zip(ref.stdout, actual.stdout)) if a != b),
                          min(len(ref.stdout), len(actual.stdout)))
            return (f'{arguments!r}: exits {ref.returncode}/{actual.returncode}; first output mismatch '
                    f'at {offset}: {ref.stdout[offset:offset+50]!r} / {actual.stdout[offset:offset+50]!r}; '
                    f'stderr {ref.stderr!r} / {actual.stderr!r}')
        return None

    def minimize(case):
        """Drop records while the two programs still disagree."""
        options, query, source = case
        sep = b'\0' if '--read0' in options else b'\n'
        records, size = source.split(sep), source.count(sep) + 1
        while size:
            for start in reversed(range(0, len(records), size)):
                fewer = records[:start] + records[start + size:]
                if compare((options, query, sep.join(fewer))):
                    records = fewer
            size //= 2
        return sep.join(records)

    def random_case():
        """Return options, a query and records; a fifth of the cases mostly test option errors."""
        options = random_invalid_option(rng) if rng.randrange(5) == 0 else random_options(rng)
        sep = b'\0' if '--read0' in options else b'\n'
        # Cross the 1000-item chunk boundary now and then.
        count = rng.choice([0, 1, 2, rng.randrange(40), rng.randrange(200), rng.randrange(3500)])
        pieces = rng.choice([PIECES, ASCII_PIECES, ASCII_PIECES + ['é'.encode()]])
        pool = [random_record(rng, pieces) for _ in range(min(count, 60))]
        if rng.randrange(4) == 0:
            query = rng.choice(queries)
        else:
            query = ' '.join(random_term(rng, pool) for _ in range(rng.choice([1, 1, 1, 2, 3, 4])))
        source = sep.join(rng.choices(pool, k=count) if pool else [])
        if rng.randrange(2):
            source += sep
        return options, query, source

    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        if args.seconds is None:
            cases = [(opts_, query, datasets[b'\0' if '--read0' in opts_ else b'\n'])
                     for opts_, query in itertools.product(opts, queries)]
            failures = list(filter(None, pool.map(compare, cases)))
            for failure in failures:
                print(failure)
            print(f'{len(cases) - len(failures)}/{len(cases)} comparisons passed')
            return bool(failures)
        print(f'random filter seed={args.seed} rows={args.rows}', flush=True)
        deadline = time.monotonic() + args.seconds
        total = failed = 0
        while time.monotonic() < deadline and failed < args.failures:
            cases = [random_case() for _ in range(16)]
            for case, failure in zip(cases, pool.map(compare, cases)):
                total += 1
                if failure:
                    failed += 1
                    print(f'case {total}: {failure}\nstdin = {minimize(case)!r}', flush=True)
        print(f'{total - failed}/{total} randomized comparisons passed')
        return bool(failed)


if __name__ == '__main__':
    raise SystemExit(main())
