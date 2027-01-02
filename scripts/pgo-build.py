#!/usr/bin/env python3
"""Build a release binary optimized with a profile of typical filter commands.

Needs the llvm-tools component of the Rust toolchain. Set CARGO_BUILD_TARGET to build for another
target that this machine can run. Arguments are passed to cargo build.
"""

import os
from pathlib import Path
import subprocess
import sys
import tempfile

from instructions import CASES, corpora

ROOT = Path(__file__).resolve().parent.parent


def rustc(*args):
    return subprocess.check_output(['rustc', *args], text=True).strip()


def build(flags, target):
    env = dict(os.environ, RUSTFLAGS=f'{os.environ.get("RUSTFLAGS", "")} {flags}'.strip(),
               CARGO_TARGET_DIR=str(target))
    subprocess.run(['cargo', 'build', '--release', '--locked', '-p', 'sif', *sys.argv[1:]],
                   cwd=ROOT, env=env, check=True)


def main():
    target = Path(os.environ.get('CARGO_TARGET_DIR', ROOT / 'target')).resolve()
    host = next(line[6:] for line in rustc('-vV').splitlines() if line.startswith('host: '))
    profdata = Path(rustc('--print', 'sysroot'), 'lib/rustlib', host, 'bin/llvm-profdata')
    if not profdata.exists():
        sys.exit('llvm-profdata not found; run: rustup component add llvm-tools')
    trained = target / 'pgo' / os.environ.get('CARGO_BUILD_TARGET', '') / 'release/sif'
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        build(f'-Cprofile-generate={tmp}/raw', target / 'pgo')
        for name, lines in corpora().items():
            (tmp / name).write_text('\n'.join(lines * 5) + '\n', encoding='utf-8')
        env = {'PATH': os.environ['PATH'], 'HOME': str(tmp), 'LC_ALL': 'C.UTF-8'}
        for corpus, args in CASES.values():
            with open(tmp / corpus, 'rb') as source:
                proc = subprocess.run([trained, *args], stdin=source,
                                      stdout=subprocess.DEVNULL, env=env)
            if proc.returncode not in (0, 1):  # 1: nothing matched
                sys.exit(f'training command {args} exited with {proc.returncode}')
        subprocess.run([profdata, 'merge', '-o', target / 'sif.profdata', tmp / 'raw'], check=True)
    build(f'-Cprofile-use={target}/sif.profdata', target)


if __name__ == '__main__':
    main()
