# Filter and matching performance

## Reproduce

Build both revisions with the same release toolchain. The original Rust baseline
was `345debf`; use the fzf revision in [the porting guide](porting.md) for the Go
comparison. Set `BASE`, `SIF`, and `FZF` to the respective executables.

```sh
cargo +1.101.0 build --release -j2
scripts/bench.sh "$BASE" "$SIF" --corpus all --rounds 3 --duration 250ms
scripts/bench.sh "$FZF" "$SIF" --corpus mixed --threads 10
```

`benches/filter.py` generates deterministic ASCII paths, mixed Unicode paths,
prose, CJK and long lines. Each invocation measures ingestion once and repeated
cold-cache scans (`--bench`). The script alternates launch order, checks item and
match counts, averages the per-process scan means and reports the best observed
scan and ingestion times. These are filter workloads, not interactive latency.
Use `--input "$CORPUS"` to substitute an existing corpus. Use full differential
checks, not benchmark counts, to verify ordering and stdout.

For a sampling profile on macOS (repeat scans long enough to sample past
process startup and ingestion):

```sh
mkdir -p target/perf
scripts/bench.sh --corpus paths --generate target/perf/paths
"$BASE" --bench 4s --threads=2 --filter fzm < target/perf/paths &
pid=$!
sample "$pid" 2 1 -file target/perf/fzm.sample
wait "$pid"
```

On the baseline, about 1,500 on-CPU leaf samples for `fzm` landed in V2 scoring,
about 900 in forward byte search and 280 in subsequence orchestration. For
`zzzz`, forward byte search dominated (~1,700 samples vs. ~430 in V2 scoring).
An empty-query run over 8M path lines showed allocation, copying and `to_chars`
as major ingestion costs. Idle joins and poller sleep are not included in these
hotspot counts.

## Optimization steps

Apple Silicon, Rust 1.101.0. Numbers are milliseconds, **mean / minimum**;
each row is one interleaved before/after comparison. Comparisons made at
different times are not paired with one another. To measure individual steps,
set `BASE` and `SIF` to binaries immediately before and after the relevant commit
(`988d31e`, `7dd24e1`, `8297eed`, `9312d5a`, respectively) and use:

```sh
scripts/bench.sh "$BASE" "$SIF" --corpus paths --query zzzz --rounds 3
scripts/bench.sh "$BASE" "$SIF" --corpus mixed --query fzm --query zzzz --rounds 3
```

| Change | Workload | Before | After |
| --- | --- | ---: | ---: |
| One list lock per input block | ASCII paths, `zzzz` ingestion, 2 threads | 50.48 / 49.61 | 48.15 / 47.80 |
| Shared backing for ASCII blocks | ASCII paths, `zzzz` ingestion, 2 threads | 45.61 / 44.96 | 23.61 / 23.32 |
| Shared backing for ASCII blocks | ASCII paths, `zzzz` scan, 2 threads | 10.83 / 10.54 | 11.91 / 11.71 |
| Share ASCII records in mixed blocks as well | Generated mixed paths, `zzzz` ingestion, 2 threads | 87.61 / 87.32 | 79.22 / 78.05 |
| Reject foldable rune misses before filling the first DP row | Generated mixed paths, `fzm` scan, 2 threads | 57.35 / 54.26 | 37.82 / 36.55 |
| Same prefilter | Generated mixed paths, `zzzz` scan, 2 threads | 41.57 / 40.64 | 23.54 / 22.99 |

The arena applies to collected filter input (including `--bench`), not to the
interactive reader or streaming `--no-sort` path. Colored or transformed input
still goes through the record builder; non-ASCII records keep their decoded
representation. No change to the scoring scope or tie-breaking was needed for
the folded prefilter.

## Final results on generated corpora

Representative scans from the two-thread, three-round comparison against the
original Rust baseline. Several cheap ASCII-only scans got slower with arena
views; faster ingestion does not make those repeated scans faster.

| Corpus / query | Baseline scan | Final scan | Baseline ingestion | Final ingestion |
| --- | ---: | ---: | ---: | ---: |
| ASCII paths / `fzm` | 29.72 / 29.47 | 29.26 / 28.86 | 47.93 / 47.67 | 23.52 / 23.29 |
| ASCII paths / `zzzz` | 10.79 / 10.57 | 11.85 / 11.72 | 48.64 / 48.10 | 23.49 / 23.29 |
| ASCII paths / `p` | 5.60 / 5.44 | 7.15 / 7.07 | 47.93 / 47.79 | 23.33 / 23.19 |
| Mixed paths / `fzm` | 50.22 / 49.68 | 34.67 / 34.28 | 95.38 / 95.20 | 78.68 / 78.64 |
| Mixed paths / `zzzz` | 37.93 / 37.53 | 22.03 / 21.65 | 95.89 / 95.45 | 79.77 / 79.25 |
| Prose / `qbf` | 6.87 / 6.08 | 6.19 / 5.70 | 6.77 / 6.55 | 3.64 / 3.54 |
| CJK / `fzm` | 24.25 / 22.85 | 4.12 / 3.85 | 21.76 / 21.43 | 20.76 / 19.98 |
| CJK / `東京` | 6.44 / 5.88 | 6.42 / 5.88 | 21.84 / 21.82 | 20.52 / 20.16 |
| Long lines / `fzm` | 125.02 / 123.27 | 112.06 / 108.60 | 6.31 / 5.89 | 4.93 / 4.69 |

## Result versus fzf

On the original 1M-line mixed path corpus (`--input "$CORPUS" --corpus mixed
--threads 10`, four 350 ms rounds), all four scan and ingestion measurements
were ahead of fzf. Use the generated `mixed` corpus for a self-contained replay
of the same kinds of workload; it is not the same input.

| Query | fzf scan | sif scan | fzf ingestion | sif ingestion |
| --- | ---: | ---: | ---: | ---: |
| `fzm` | 12.64 / 11.66 | 8.34 / 8.02 | 86.88 / 86.32 | 77.22 / 76.17 |
| `zzzz` | 9.36 / 8.79 | 5.38 / 5.12 | 86.67 / 85.94 | 76.57 / 75.50 |
| `a` | 20.75 / 14.84 | 12.14 / 11.47 | 87.16 / 85.55 | 77.03 / 76.42 |
| `src 'main !lib` | 51.04 / 49.15 | 18.28 / 17.79 | 87.33 / 86.47 | 77.16 / 76.83 |

### Experiments not retained

- A 16-byte NEON/SSE2 window reused across several pattern letters. This did
  not beat the existing `memchr` implementation consistently. For ASCII
  `zzzz`, scan time went from 11.32 / 10.96 to 12.17 / 11.88 ms; `fzm`
  was effectively flat (32.32 / 31.18 to 32.62 / 31.41 ms).
- Fusing widening, folding and first-row initialization for ASCII V2 widened
  the hot loop. ASCII `fzm` went from 31.32 / 30.82 to 37.04 / 36.19 ms;
  long-line `fzm` regressed from 116.56 / 115.82 to 147.16 / 146.41 ms.
- Four-lane portable comparisons for forward ASCII-in-rune search changed
  mixed `fzm` from 37.85 / 36.43 to 36.78 / 35.91 ms, but CJK `fzm`
  from 4.15 / 3.84 to 4.18 / 3.98 ms. The small, mixed effect did not justify
  the more complex search loop.
