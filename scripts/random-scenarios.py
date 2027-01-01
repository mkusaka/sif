#!/usr/bin/env python3
"""Print seeded random scenarios for tmux-compare.sh --random.

One scenario per line: name, input command, options and steps, separated by tabs.
Every scenario depends only on the seed and its index.
"""
import random
import shlex
import sys

BORDERS = ['rounded', 'sharp', 'bold', 'block', 'thinblock', 'double', 'horizontal', 'vertical', 'top', 'bottom', 'left', 'right', 'line', 'none']
SIDES = ['up', 'down', 'left', 'right']
LINES = [
    'alpha', 'alphabet soup', 'beta', 'bravo charlie', 'src/main.go', 'src/lib/beta.rs', 'foo bar baz', 'a:b:c:d', 'one two  three', '12', '345',
    '日本語テキスト', '한국어 문장', 'café crème', 'e\\314\\201clair', 'emoji 👍 ok', 'tab\\tseparated\\tline', '', ' leading', 'trailing  ',
    '\\033[31mred\\033[m apple', '\\033[1;44mblue berry', '\\033[4mun\\033[7mder\\033[0mline', 'ctl\\001\\002 chars', 'bad \\377 byte',
    'lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua',
    'abcdefghijklmnopqrstuvwxyz0123456789' * 4, '長い行' * 30,
]
LABELS = ['label', ' 日本 ', '\033[32mgreen\033[m', 'a very long label that does not fit in a narrow window at all, really']
COLORS = ['dark', 'light', 'base16', 'bw', 'fg:1,bg:2', 'hl:underline,hl+:reverse', 'border:#ff8800', 'current-bg:236,gutter:-1',
          'nth:bold,fg:dim', 'alt-bg:237', 'selected-bg:52,selected-fg:3', 'header:italic,info:5,prompt:6,pointer:7,marker:8,query:9']
ACTIONS = '''beginning-of-line backward-kill-subword backward-subword backward-kill-word best cancel
 change-border-label(new) change-footer(foot) change-footer-label(fl) change-ghost(boo) change-header(head)
 change-header-lines(2) change-header-lines(0) change-header-label(hl) change-input-label(il) change-list-label(ll) change-multi change-multi(2)
 change-multi(0) change-nth(2|..) change-with-nth(1|2..|..) change-pointer(>) change-preview(echo_{q}_{}) change-preview-label(pl)
 change-preview-window(up|left,30%|hidden|) change-preview-window(down,3,border-top|right) change-prompt(new>) change-query(a)
 clear-query clear-multi clear-screen deselect deselect-all select select-all toggle toggle-all toggle-in toggle-out
 disable-search enable-search toggle-search down-match up-match down-selected up-selected enable-raw disable-raw toggle-raw exclude exclude-multi
 restore-excluded first last forward-subword kill-line kill-subword kill-word page-down page-up half-page-down half-page-up hide-header show-header
 toggle-header hide-input show-input toggle-input hide-preview show-preview toggle-preview offset-down offset-up offset-middle pos(3) pos(-2) pos(0)
 preview(seq_40) preview-down preview-up preview-page-down preview-half-page-up preview-bottom preview-top put(x) refresh-preview
 reload(seq_30) reload-sync(echo_re;seq_8) replace-query search(b) toggle-hscroll toggle-multi-line toggle-preview-wrap
 toggle-preview-wrap-word toggle-sort toggle-track toggle-track-current track-current toggle-wrap toggle-wrap-word toggle-zoom toggle+down
 transform-header(echo_{}) transform-query(echo_{q}b) transform-prompt(echo_{n}) transform-footer(echo_f) transform(echo_up+up) unbind(a) yank jump
 up+up+toggle down+down+select
 print(x)+ignore bell execute-silent(true)'''.split()
KEYS = '''a b c e o s 1 2 / Space é 日 BSpace BSpace DC Left Right Up Up Up Down Down Down C-a C-e C-u C-w C-y C-k Tab Tab BTab PgUp PgDn Home End
 M-b M-f M-d M-z C-b C-f C-l C-n C-p S-Up S-Down S-Left S-Right M-BSpace'''.split()
BOUND = [('ctrl-o', 'C-o'), ('ctrl-r', 'C-r'), ('f3', 'F3'), ('ctrl-v', 'C-v'), ('ctrl-x', 'C-x'), ('alt-1', 'M-1'), ('alt-2', 'M-2'), ('f2', 'F2')]


def scenario(rng):
    options = []

    def maybe(chance, *choices):
        if rng.random() < chance:
            options.append(rng.choice(choices))

    def size():
        return rng.choice(['20%', '50%', '80%', '3', '8', '30'])

    def window():
        parts = [rng.choice(SIDES), size()]
        parts += rng.sample(['wrap', 'wrap-word', 'cycle', 'follow', 'noinfo', 'hidden', '+3', '+{n}-/2', '~2', 'border-' + rng.choice(BORDERS),
                             f'<{rng.choice([30, 60, 90])}({rng.choice(SIDES)},{size()})'], rng.choice([0, 0, 1, 2, 3]))
        return ','.join(parts)

    def area(name, chance, styles=()):
        maybe(chance, *[f'--{name}-border={style}' for style in [*BORDERS, *styles]])
        if rng.random() < chance:
            options.append(f'--{name}-label={rng.choice(LABELS)}')
            maybe(.6, *[f'--{name}-label-pos={at}' for at in ['3', '-3', '2:bottom', '-4:bottom', '0', '100']])

    maybe(.7, '--multi', '--multi', '--multi=2')
    maybe(.5, '--layout=reverse', '--layout=reverse-list')
    maybe(.3, '--cycle')
    maybe(.15, '--style=full', '--style=minimal', '--style=full:double')
    maybe(.3, *[f'--border={style}' for style in BORDERS])
    if rng.random() < .2:
        options.append(f'--border-label={rng.choice(LABELS)}')
        maybe(.6, '--border-label-pos=3', '--border-label-pos=-3:bottom')
    area('list', .15)
    area('input', .15)
    maybe(.15, '--margin=1', '--margin=5%,2', '--margin=1,2,3,4')
    maybe(.15, '--padding=1', '--padding=5%,2', '--padding=0,2')
    maybe(.3, '--info=inline', '--info=hidden', '--info=right', '--info=inline-right', '--info=inline: < ', '--info-command=echo i$FZF_MATCH_COUNT')
    maybe(.1, '--prompt=日> ', '--prompt=', '--prompt=\033[31mred\033[m ')
    maybe(.1, '--pointer=', '--pointer=>>', '--pointer=→')
    maybe(.1, '--marker=', '--marker=*', '--marker=++')
    maybe(.05, '--gutter= ', '--gutter=x')
    if rng.random() < .3:
        options.append('--header=' + rng.choice(['HEAD', 'one\ntwo', 'long ' * 30, 'tab\tbed', '\033[34mblue\033[m 日本語']))
        area('header', .2, ['inline'])
    maybe(.3, *[f'--header-lines={n}' for n in [1, 2, 3, 30]])
    maybe(.1, '--header-first')
    maybe(.05, *[f'--header-lines-border={style}' for style in [*BORDERS, 'inline']])
    if rng.random() < .2:
        options.append('--footer=' + rng.choice(['FOOT', 'one\ntwo\nthree']))
        area('footer', .2, ['inline'])
    if rng.random() < .4:
        options.append('--preview=' + rng.choice(['echo {}', 'seq 50', 'echo {n} {q}; seq 3', 'printf "%s\\n" {+}', 'yes "wide text 日本語 to wrap" | head -30 | paste - - - -',
                                                 'printf "\\033[31mred\\033[44m on blue\\nstill\\033[m plain\\n"', 'echo $FZF_PREVIEW_COLUMNS $FZF_PREVIEW_LINES', 'true']))
        maybe(.7, f'--preview-window={window()}')
        maybe(.2, *[f'--preview-label={label}' for label in LABELS])
        if rng.random() < .15:
            options.append('--preview2=echo two {}')
    maybe(.25, '--wrap', '--wrap=word', '--wrap-sign=>>')
    maybe(.15, '--gap', '--gap=2', '--gap-line', '--gap-line=-=')
    maybe(.15, '--scroll-off=3', '--scroll-off=100')
    maybe(.15, '--no-hscroll', '--keep-right', '--hscroll-off=3', '--hscroll-off=100')
    maybe(.1, '--ellipsis=', '--ellipsis=>', '--ellipsis=....')
    maybe(.1, '--tabstop=1', '--tabstop=3')
    maybe(.15, '--highlight-line')
    maybe(.25, *[f'--color={spec}' for spec in COLORS])
    maybe(.05, '--no-color', '--no-bold', '--no-unicode')
    maybe(.3, '--height=40%', '--height=~90%', '--height=~50%', '--height=12', '--height=-3', '--height=5')
    maybe(.15, '--scrollbar=|', '--scrollbar=ab', '--no-scrollbar')
    maybe(.5, '--ansi')
    if rng.random() < .25:
        maybe(.5, '--delimiter=:', '--delimiter=/', '--delimiter= ')
        options.append(rng.choice(['--nth=1', '--nth=2..', '--nth=-1', '--with-nth=2..', '--with-nth={1}-{2}', '--with-nth=1,1']))
        maybe(.2, '--accept-nth=1')
    maybe(.25, '--freeze-left=1', '--freeze-right=1', '--freeze-left=2')
    if '--freeze-right=1' in options:
        # fzf writes the ellipsis of the middle over the first characters of the frozen fields.
        options = [o for o in options if not o.startswith('--ellipsis')] + ['--ellipsis=']
    maybe(.1, '--track')
    maybe(.15, '--tac')
    maybe(.15, '--no-sort')
    maybe(.1, '--exact', '--no-extended', '--disabled')
    maybe(.08, '--raw')
    maybe(.05, '--tail=5')
    maybe(.1, '--ghost=type here')
    maybe(.05, '--no-input')
    maybe(.1, '--no-separator', '--separator=', '--separator=-=')
    maybe(.1, '--query=a', '--query=foo bar')
    maybe(.1, '--print-query', '--expect=ctrl-c,enter')
    maybe(.05, '--filepath-word', '--jump-labels=abc')
    rng.shuffle(options)

    keys = list(KEYS)
    for name, tmux_name in rng.sample(BOUND, rng.randrange(5)):
        # No spaces in the table above: it is split on them.
        options.append(f'--bind={name}:{rng.choice(ACTIONS).replace("_", " ")}')
        keys += [tmux_name] * 5

    lines = rng.choices(LINES, k=rng.choice([0, 1, 3, 10, 30, 30, 120]))
    records = '\\n'.join(lines).replace('%', '%%')
    source = f'printf {shlex.quote(records)}' if lines else 'true'
    if rng.random() < .25:
        source = f'seq {rng.choice([5, 100, 3000])}'
    elif rng.random() < .25:
        options.append('--read0')
        lines = ['\\n'.join(rng.choices(LINES, k=rng.choice([1, 1, 2, 3, 12]))) for _ in range(rng.choice([1, 3, 20]))]
        source = 'printf ' + shlex.quote('\\000'.join(lines).replace('%', '%%'))

    steps = []
    for _ in range(rng.randint(8, 20)):
        kind = rng.random()
        if kind < .1:
            steps.append('@' + rng.choice(['80x24', '60x15', '40x10', '99x40', '30x24', '80x12', '15x10']))
        elif kind < .18:
            # Button 0 is left, 2 right, 64 and 65 the wheel; 4 is shift, 32 a drag.
            button, x, y = rng.choice([0, 0, 0, 2, 4, 64, 65, 68]), rng.randint(1, 80), rng.randint(1, 24)
            steps.append(f'mouse:{button}:{x}:{y}:M')
            if button < 64:
                if rng.random() < .6:
                    x, y = rng.randint(1, 80), rng.randint(1, 24)
                    steps.append(f'mouse:{button + 32}:{x}:{y}:M')
                steps.append(f'mouse:{button}:{x}:{y}:m')
        else:
            # One key at a time: where the list scrolls depends on which intermediate states were drawn.
            steps.append(rng.choice(keys))
    steps.append(rng.choice(['Enter', 'Enter', 'Escape']))
    return source, ' '.join(['--multi' if not options else '', *[shlex.quote(o) for o in options]]).strip(), steps


def escape(text):
    """Keep a field on one line; tmux-compare.sh decodes it with printf %b."""
    return text.replace('\\', '\\\\').replace('\n', '\\n').replace('\t', '\\t').replace('\033', '\\033')


def main():
    seed, first, count = map(int, sys.argv[1:])
    for i in range(first, first + count):
        source, options, steps = scenario(random.Random(f'{seed}:{i}'))
        print(f'random-{seed}-{i}', escape(source), escape(options), *steps, sep='\t')


if __name__ == '__main__':
    main()
