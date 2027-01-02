#!/usr/bin/env python3
"""Measure retired instructions for field selection and UTF-8 ingestion on macOS."""

import argparse
import os
from pathlib import Path
import re
from statistics import median
import subprocess


CORPORA = {
    "paths": ("src/module/component", "main.test.rs", "main", 100_000),
    "mixed": ("src/módulo/コンポーネント", "caféかな試験.rs", "かな", 100_000),
    "cjk": ("東京都港区/日本語の文書", "日本語検索対象のファイル", "日本", 100_000),
    "long": ("path", "main", "main", 50_000),
    "adversarial": ("界", "", None, 50_000),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--mode", choices=("plain", "nth", "awk", "multi", "with-nth"), action="append")
    args = parser.parse_args()
    args.directory.mkdir(parents=True, exist_ok=True)
    env = {k: v for k, v in os.environ.items() if not k.startswith("FZF_")}
    for mode in args.mode or ("plain", "nth", "awk", "multi", "with-nth"):
        sep = {"awk": " ", "multi": "::"}.get(mode, "\t")
        flags = {"plain": [], "nth": ["--nth=2"], "awk": ["--nth=2"],
                 "multi": ["--nth=2"], "with-nth": ["--with-nth={2} {1}"]}[mode]
        if mode not in ("plain", "awk"):
            flags += ["--delimiter=" + sep]
        for corpus, (prefix, field, common, rows) in CORPORA.items():
            path = args.directory / f"{mode}-{corpus}"
            with path.open("w", encoding="utf-8") as out:
                for i in range(rows):
                    rare = "rareq" if i % 101 == 0 and common else ""
                    # Keep the rare marker within the searched AWK field.
                    row = f"{prefix}/{i}{sep}{field}"
                    suffix = f"{rare}{sep}tail"
                    if corpus in ("long", "adversarial"):
                        row += "a" * (800 - len(row) - len(suffix))
                    out.write(row + suffix + "\n")
            queries = (("frequent", common), ("rare", "'rareq"), ("miss", "zzzz")) if common else (("adversarial", "aaab"),)
            for label, query in queries:
                counts = [[], []]
                for trial in range(args.rounds):
                    for j in (trial % 2, 1 - trial % 2):
                        binary = (args.before, args.after)[j].resolve()
                        with path.open("rb") as data:
                            run = subprocess.run(["/usr/bin/time", "-l", binary, "--threads=1", *flags, "-f", query],
                                                 stdin=data, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                                                 text=True, env=env, timeout=45)
                        samples = re.findall(r"(\d+)\s+instructions retired", run.stderr)
                        if run.returncode not in (0, 1) or len(samples) != 1:
                            raise RuntimeError(run.stderr)
                        counts[j].append(int(samples[0]))
                before, after = (int(median(values)) for values in counts)
                print(f"{mode:8} {corpus:11} {label:11} {before:12,} {after:12,} {after / before - 1:+.2%}", flush=True)


if __name__ == "__main__":
    main()
