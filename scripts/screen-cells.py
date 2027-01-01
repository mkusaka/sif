#!/usr/bin/env python3
"""Rewrite `tmux capture-pane -e` output so that equal lines are lines that look the same.

Cells are written with the colors and attributes one can see. The foreground of a blank is not one
of them, and tmux reports it differently for cells that were erased and cells that were overwritten.
"""
import re
import sys

OFF = {22: (1, 2), 23: (3,), 24: (4,), 25: (5, 6), 27: (7,), 28: (8,), 29: (9,)}


def main():
    attributes, colors = set(), {}
    for line in sys.stdin.buffer.read().decode(errors='replace').split('\n'):
        if line.startswith('cursor='):
            print(line)
            continue
        cells = []
        for part in re.split('(\033\\[[0-9;:]*m|\033\\]8;[^\033\a]*(?:\033\\\\|\a))', line):
            if part.startswith('\033[') and part.endswith('m'):
                codes = [[int(n or 0) for n in code.split(':')] for code in part[2:-1].split(';')]
                while codes:
                    (code, *rest) = codes.pop(0)
                    if code == 0:
                        attributes, colors = set(), {}
                    elif code in (38, 48, 58):
                        size = 0 if rest else 4 if codes[0][0] == 2 else 2
                        colors[code // 10] = tuple(rest) or tuple(c[0] for c in codes[:size])
                        del codes[:size]
                    elif code in (39, 49, 59):
                        colors.pop(code // 10, None)
                    elif code in OFF:
                        attributes = {a for a in attributes if a[0] not in OFF[code]}
                    elif code < 10:
                        attributes = {a for a in attributes if a[0] != code} | {(code, *rest)}
                    else:
                        colors[code % 100 // 10 if code < 100 else 4] = (code,)
            elif not part.startswith('\033]8'):
                cells += [(ch, frozenset(attributes), dict(colors)) for ch in part]
        out, before = '', None
        for ch, attrs, color in cells:
            if ch == ' ':
                # Reversed blanks show the foreground; lines are drawn in it, too.
                attrs = frozenset(a for a in attrs if a[0] in (4, 7, 9))
                color = {k: v for k, v in color.items() if k == 4 or k == 3 and attrs}
            style = f'{sorted(attrs)}{sorted(color.items())}'
            if style != before:
                out, before = f'{out}<{style}>', style
            out += ch
        print(re.sub(r'(<\[\]\[\]>)? *$', '', out))


if __name__ == '__main__':
    main()
