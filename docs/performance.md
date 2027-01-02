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
match counts, and reports the median of per-process scan means and the best
observed scan and ingestion times. The round-one tables below predate the
switch from mean to median. These are filter workloads, not interactive latency.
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

At the end of round one, the arena applied to collected filter input
(including `--bench`), not to the interactive reader or streaming `--no-sort`
path. Colored or transformed input still went through the record builder;
non-ASCII records kept their decoded representation. No change to the scoring
scope or tie-breaking was needed for the folded prefilter.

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

### Round-one experiments not retained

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

## Round two

Use `scripts/profile.sh CORPUS QUERY THREADS` to build with line tables and
print the hottest samply functions and source lines. Set `SAMPLY` if the
executable is not on `PATH`, `PROFILE_TOOLCHAIN=1.101.0` for the release
compiler, or `PROFILE_BIN` to reuse a build. On macOS the report uses `atos`;
when moving an executable, keep its dSYM alongside it.

### Interactive input

```sh
scripts/bench.sh --corpus paths --rows 10000000 --generate target/paths-10m
python3 benches/interactive.py target/paths-10m 10000000 "$BASE" "$SIF" "$FZF"
```

Apple Silicon, Rust 1.101.0. Figures are **median / minimum** from interleaved
launches. First list is the first nonempty count on the PTY; full list is the
screen with the final count, not source EOF. The mixed corpus had 62% ASCII
records and was repeated ten times for 10M. This compares the reader rollout
before later matcher changes.

| Corpus / process | First list (ms) | Full list (ms) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: |
| Mixed 1M / before | 37.0 / 31.5 | 126.0 / 105.4 | 152.0 / 151.9 |
| Mixed 1M / arena | 42.5 / 39.2 | 111.9 / 98.6 | 163.6 / 163.5 |
| Mixed 1M / fzf | 31.8 / 30.9 | 126.4 / 124.9 | 168.1 / 168.0 |
| Mixed 10M / before | 44.8 / 37.2 | 1068.8 / 1056.3 | 1482.4 / 1482.4 |
| Mixed 10M / arena | 43.1 / 42.7 | 865.8 / 864.9 | 1600.9 / 1600.8 |
| Mixed 10M / fzf | 33.1 / 31.1 | 989.6 / 986.3 | 1599.7 / 1599.6 |
| ASCII 10M / before | 43.0 / 29.1 | 546.8 / 515.0 | 1078.5 / 1078.4 |
| ASCII 10M / arena | 41.9 / 38.8 | 280.2 / 260.3 | 1026.6 / 1026.5 |
| ASCII 10M / fzf | 32.9 / 32.3 | 486.2 / 479.8 | 1030.5 / 1030.2 |

First draw did not improve consistently. Read events are coalesced, and a
snapshot can now wait for a read block rather than one record. In a heavily
loaded follow-up the mixed 10M median was 1903 ms versus fzf's 1536 ms, but
the minima were 1009 and 1365 ms respectively; the ranking is not robust.

Complete pipe and command-output blocks share storage, including unchanged
ANSI text and raw `--with-nth` input. Rewritten colored/transformed text,
decoded runes, walker results and boundary-spanning records may still allocate
individually. Headers detach from the arena, and tail drops release arenas
when neither live items nor old snapshots use them. Mixed blocks can retain
raw Unicode spans alongside their decoded forms, explaining the 119 MiB RSS
increase over the Rust baseline. On the mixed profile, `to_chars` and the
per-record callback fell from 9.3% and 7.3% of CPU weight to below 0.5% each.

### Matching

Two-thread stable release scans, median / minimum, in milliseconds:

| Corpus / query | Before | After |
| --- | ---: | ---: |
| Paths / `p` | 10.14 / 7.44 | 8.23 / 5.83 |
| Paths / `zzzz` | 14.79 / 12.27 | 11.77 / 9.10 |
| Paths / `fzm` | 37.23 / 31.54 | 34.92 / 29.27 |
| Paths / `a` | 36.01 / 28.04 | 35.26 / 29.07 |
| Mixed / `fzm` | 43.86 / 35.25 | 42.72 / 35.80 |
| Mixed / `zzzz` | 27.01 / 22.54 | 29.15 / 23.68 |
| Mixed / `a` | 62.12 / 50.82 | 65.58 / 51.57 |
| Prose / `qbf` | 8.03 / 5.74 | 7.15 / 5.19 |
| CJK / `東京` | 9.23 / 6.14 | 8.59 / 5.98 |
| Long / `fzm` | 116.45 / 106.15 | 84.15 / 77.23 |
| Long / `zzzz` | 104.88 / 96.88 | 77.32 / 67.44 |

Short consecutive ASCII spans amortize `memchr` startup across records.
Cold scans build span indexes, even when mixed input has few useful spans.
Dense probes, long lines and cached candidates go straight to scoring.
The ASCII `zzzz` byte-search and subsequence leaves fell from 77.2% to
under 1%, replaced by the candidate pass (82.3%). For `p`, forward search
fell from 43.8% to 6.9%, and the candidate pass took 44.8%.

The V2 fill zips aligned slices for inputs, diagonals and destinations. Its
best-score update is specialized out of interior rows; the dynamic first-bonus
lookup remains checked. On long `fzm`, V2 took 97.2% of CPU weight before and
95.6% including the final-row kernel after, with a shorter scan. The empty
query still bypasses scoring; merge and radix sort are unchanged.

On ASCII paths, `zzzz` at 1, 2 and 10 threads took 20.84 / 17.43,
11.60 / 9.06 and 8.19 / 4.24 ms; fzf took 36.48 / 30.80, 20.40 / 15.59
and 13.88 / 6.60 ms. The ten-thread spread was large. Typing `f`, `fz`, `fzm`
on 1M paths with two threads took 33.3 / 26.8, 36.7 / 26.5 and 27.1 / 24.1 ms
versus 26.2 / 21.9, 34.8 / 26.2 and 30.5 / 28.5 ms before, and 56.2 / 39.3,
49.0 / 33.9 and 34.3 / 30.3 ms in fzf. The first uncached key pays indexing;
the last can reuse `fz` candidates. To reproduce:

```sh
scripts/bench.sh --corpus paths --generate target/paths
python3 benches/interactive.py target/paths 1000000 "$BASE" "$SIF" "$FZF" \
    --flag=--threads=2 --step f:676531 --step z:332495 --step m:145226
```

### Round-two experiments not retained

- An eight-byte arithmetic case-pair scan regressed the ASCII `zzzz` minimum
  from 12.10 to 14.54 ms and `p` from 7.13 to 9.52 ms. Kept `memchr`.
- Without the density probe the arena scan regressed dense ASCII `a` from
  26.96 to 43.66 ms minimum. Long runs also need the short-line cutoff.
- Iterating only set candidate bits improved `zzzz` but worsened `p`
  minimum in two reruns (5.70 to 6.21 and 5.77 to 6.20 ms, two threads).
- Packing only ASCII records added a classification/copy pass. Mixed `fzm`
  ingestion minimum went from 88.64 to 104.69 ms and CJK `東京` from 20.85 to
  31.37 ms. Kept the single-copy mixed arena.

## Interactive performance

Run from the checkout root. Set `FZF` to the reference release executable,
`SIF` to the release executable under test, and `TRACE_SIF` to a separate build
with `--features profiling`. Use the same toolchain for compared Rust releases.

| Question | Command |
| --- | --- |
| What scenarios exist? | `scripts/bench-interactive.py --list` |
| When do the first items and the completed list appear? How much CPU and resident memory did the finder use? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario load --jsonl target/load.jsonl` |
| How does ingestion scale beyond 1M records? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario load/plain --size 10000000` |
| How does the real directory walker scale? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario load/walker --walker-size 1000000` (use `--walker-shape=wide`, `deep` or `flat` for a different layout) |
| How fast is traversal without building items or drawing the finder? | `cargo +ohm bench -j2 -p sif-core --features bench-internals --bench walker` |
| When is each query result visible (loaded list, incremental/backtrack/paste/switch, different search modes, and while reading)? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario search` |
| What do cursor motions, page motions, resize, multi-selection, preview, Unicode rewrap, reload, field changes, and accept cost? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario ui` |
| When does `--filter --no-sort` emit its first record and finish draining? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario filter/stream` |
| What is the empty-list startup cost? What does the driver itself cost? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario startup --calibrate` |
| What does an idle finder cost? | `scripts/bench-pty.py "$FZF" "$SIF" --services` |
| Where do finder threads spend time during an interactive scenario? | `SIF_TRACE=target/search.json scripts/bench-interactive.py "$TRACE_SIF" --scenario search/fuzzy --runs 1` |
| Which phases dominate? Which key took longest? | `scripts/trace-summary.py target/search.json` (or open the JSON in Perfetto) |
| Which instructions are on CPU? | `PROFILE_BIN="$SIF" scripts/profile.sh --interactive search/fuzzy --size 1000000` |
| Can I use Instruments on macOS? | `PROFILE_SAMPLER=xctrace PROFILE_BIN="$SIF" scripts/profile.sh --interactive search/fuzzy --size 1000000` |
| How fast is one kernel in isolation? | `cargo +ohm bench -j2 -p sif-core --features bench-internals --bench kernels -- matcher` (omit `matcher` for all kernels) |
| Do all the kernel fixtures run once? | `cargo +ohm bench -j2 --profile dev -p sif-core --features bench-internals --bench kernels -- --test` |

### Measurement details

- No options means the entire scenario suite. Options can select concrete
  names or groups, repeatedly. The table reports per-binary median, nearest-rank
  p95, minimum and median ratio to the first executable. `--jsonl FILE` also
  saves individual trials in run order; `--jsonl -` emits just JSON on stdout.
  Latencies and cumulative CPU are milliseconds; resident memory is MiB.
- Each trial starts a fresh process. Alternate order between repetitions and
  keep corpora and walk trees in the same fixture directory for both binaries.
  Walk loads default to 100k files; increase `--walker-size` explicitly when
  disk/inode cost is acceptable. File/command loads and streaming default to
  100k and 1M records; `--large` adds 10M. Search/UI default to 100k except
  toggle-all and accept-many (1M). Use `--threads` for the same explicit worker
  limit, or omit it to compare each finder's defaults. No corpus generation
  time is included. The timings reflect warm filesystem caches, not a
  controlled cold disk.
- The PTY handles terminal queries, sends real key/resize events, and drains
  the rendered bytes. It waits for the closing synchronized-update sequence
  after the relevant marker. The initial list and final count can arrive in
  separate frames, in either order; the full-count time requires both.
  Final search markers require the expected count, a stopped reader and no
  progress percentage. Each step has a distinct count from the previous one,
  or a distinct render witness for interface actions.
  For typing during ingestion a gated pipe holds back the remainder until the
  first queried snapshot renders. Preview startup includes the child process
  and checks a visible line; preview scroll checks a newly exposed line.
- Finder resource measurements exclude feeder/command/preview children. For
  childless cases, `wait4` gives the finder's CPU and RSS high-water mark through
  teardown. In cases with finder-owned children it would aggregate their CPU
  and RSS, so the driver samples the live finder: Linux `VmHWM` and self CPU;
  macOS current RSS every 10 ms or so (a sampled lower bound on the peak) and
  self CPU converted from Mach ticks. Profiler launch wrappers are excluded
  from resource reporting. Compare measurements with the same configuration.
- The trivial raw-mode calibrator measures both one-byte echo and detection of
  a synchronized frame about 2.4 KiB in size. Very small UI results can be
  comparable to this overhead; repeat before attributing a regression. The
  p95 of five observations is the maximum, not a precise tail estimate.
- Use Criterion for the kernel suite: batching excludes fixture resets and
  setup for the consuming ordering kernels; it supplies warmup, distributions
  and regression comparisons without a custom timer. The opt-in, doc-hidden
  `bench-internals` adapters feed framed bytes to the real key parser and
  render real list rows into `io::sink()` without starting a terminal loop.

### Traces and sampling

```sh
CARGO_TARGET_DIR=target/profile-trace cargo +1.101.0 build --release -j2 --features profiling
TRACE_SIF=target/profile-trace/release/sif
SIF_TRACE=target/search.json scripts/bench-interactive.py "$TRACE_SIF" --scenario search/no-sort --runs 1
scripts/trace-summary.py target/search.json
```

`SIF_TRACE` is read only by a `profiling` build. Use a different path for each
trial: the file is replaced on each launch, finalized on graceful exit, and
not guaranteed on a crash, `SIGKILL`, or replacement via `become`. Trace data
contains phase names, counters, timestamps and synthetic thread IDs, not input
text. Spans are wall times; `thread-ms` sums spans, `wall-ms` unions their
intervals. Nested spans (including flush and tty write) overlap and must not be
added. Per-key entries start at input decode, not at the external PTY write.
For query keys the report looks for a final publish and following flush; a
burst can coalesce or cancel work, so keys may have no completed frame. The
outside-in harness remains the completion and latency oracle.

Each producer builds local event batches; IPC and JSON serialization do not
run per record. The scan counters use worker-local totals, emitted once per
worker scan, not a timestamp per match attempt. `candidates_scored` counts
records ranked, not DP cells or every term invocation. `prefilter_rejected`
counts observed early fuzzy rejections (a record can be tried against more
than one term); cache-empty chunk masks and whole-result cache hits are
reported separately. Input that is split and built in the same loop has a
combined span; the batch path additionally reports block-boundary splitting
and item building. The walker span covers traversal and item construction.

For sampling, build with `--profile bench` (line tables) or omit `PROFILE_BIN`
to have the driver do so. Samply launches in the PTY and can record the whole
scenario, including startup/ingestion. Instruments attaches by PID and the
harness waits for its readiness notification before driving actions on the
live finder. Use samply launch for spawn-to-load profiling. Set `PROFILE_DIR`
to a fresh output directory for each capture. Sampling and trace runs are for
attribution, not comparison with unprofiled wall-time runs.

To check exclusion from normal builds (use the same profile and toolchain):

```sh
export CARGO_TARGET_DIR=target/performance/exclusion
cargo +1.101.0 build --release -j2
cp "$CARGO_TARGET_DIR/release/sif" "$CARGO_TARGET_DIR/sif-default"
cargo +1.101.0 build --release -j2 --no-default-features
cmp "$CARGO_TARGET_DIR/sif-default" "$CARGO_TARGET_DIR/release/sif"
! nm "$CARGO_TARGET_DIR/sif-default" | grep -E 'sif_util.*trace|ScanCounters'
! strings "$CARGO_TARGET_DIR/sif-default" | grep -F SIF_TRACE
nm "$TRACE_SIF" | grep 'sif_util.*trace' | head
```

On the Apple Silicon run below, both release builds were byte-identical
(3,397,344 bytes). Neither contained trace symbols or the `SIF_TRACE` string;
setting the environment variable did not create a file. The feature build
emitted trace symbols and produced JSON consumed by the summary script.

### Outside-in baseline

Apple Silicon, Rust 1.101.0, reference fzf from the revision in
[the porting guide](porting.md). Five interleaved trials per scenario on the
synthetic fixtures, with the toolchain/worker machine shared. Values are
medians, `fzf / sif`; the script also prints the p95 and minimum. The initial
calibration was 0.029 ms for an echo and 0.085 ms for a synthetic frame; the
corresponding p95 values were 3.359 and 4.277 ms. A quieter repeat measured
0.013 / 0.042 ms (median) and 0.060 / 0.379 ms (p95). Treat sub-millisecond
samples and the busy-machine tails accordingly.

| Workload | First list (ms) | Full count (ms) | Finder CPU (ms) | Peak RSS (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Plain, 100k | 36.28 / 23.47 | 44.04 / 23.56 | 13.53 / 8.49 | 17.95 / 13.03 |
| Plain, 1M | 37.81 / 46.46 | 87.67 / 46.51 | 81.02 / 40.35 | 103.25 / 98.20 |
| ANSI, 1M | 43.38 / 56.19 | 407.59 / 286.57 | 501.91 / 231.89 | 210.11 / 172.75 |
| `--with-nth`, 1M | 36.98 / 60.42 | 608.29 / 408.37 | 587.28 / 307.37 | 239.25 / 134.39 |
| `--nth`, 1M | 36.89 / 45.93 | 95.32 / 52.06 | 72.16 / 39.75 | 103.11 / 98.17 |
| `--read0`, 1M | 39.33 / 52.32 | 78.57 / 52.60 | 72.60 / 39.78 | 103.20 / 98.20 |
| `--tail`, 1M | 40.05 / 39.14 | 93.20 / 47.14 | 74.43 / 34.41 | 98.66 / 51.41 |
| `--header-lines`, 1M | 32.66 / 40.74 | 111.65 / 52.41 | 79.20 / 38.49 | 103.16 / 98.25 |
| `--tac`, 1M | 94.19 / 48.26 | 94.34 / 48.83 | 78.68 / 38.83 | 103.16 / 98.22 |
| Command, 1M (live sampling) | 48.19 / 44.58 | 250.68 / 110.70 | 90.03 / 40.74 | 103.36 / 98.19 |
| Walker, 100k files | 57.42 / 59.03 | 87.49 / 91.85 | 170.73 / 154.45 | 25.47 / 16.86 |
| Plain, 10M (one opt-in pair) | 35.48 / 57.33 | 688.33 / 493.99 | 565.47 / 340.66 | 953.06 / 949.33 |

| Workload | Median ms, fzf / sif |
| --- | ---: |
| Empty startup | 22.28 / 17.07 |
| Fuzzy, final character `q` | 2.27 / 4.75 |
| Exact, final character `q` | 4.05 / 5.18 |
| Multi-term, final term | 2.50 / 2.59 |
| Path / history schemes, second character | 2.76 / 4.22; 2.14 / 3.29 |
| No-sort, second character | 2.26 / 4.24 |
| Backspace from `zxq` | 0.47 / 0.55 |
| Paste `zxq` / switch to `vyk` | 4.85 / 4.88; 1.51 / 2.67 |
| Type while loading, partial / final | 11.64 / 14.13; 238.73 / 197.12 |
| Scroll / page down / page up | 0.13 / 0.09; 0.49 / 0.28; 0.33 / 0.22 |
| Resize / Unicode rewrap | 1.48 / 0.48; 6.47 / 2.29 |
| Preview start / page | 14.34 / 13.90; 0.35 / 0.29 |
| Reload / change-with-nth | 49.60 / 31.15; 40.22 / 23.99 |
| Toggle all / accept all, 1M | 188.74 / 183.29; 3026.92 / 3101.63 |
| Streaming filter, 1M, first output / drain | 7.79 / 7.61; 334.16 / 256.49 |

### Three slow spots on repeat

The comparison above is intentionally unprofiled. The slowest search cases
varied, so the search measurements were repeated with nine interleaved trials
and `--with-nth` with five. These are the three worst distinct scenarios in
that repeat. Trace measurements come from separate `SIF_TRACE` trials and
locate work on the Rust side, not the reason for fzf's timing.

| Scenario | Repeat median, fzf / sif | Trace evidence |
| --- | ---: | --- |
| Loaded fuzzy search, second character, 100k | 2.08 / 3.63 ms (1.75×) | The `x` result took 4.23 ms from decode to flush in the trace: 3.54 ms scanning, 0.21 ms sorting and 0.25 ms in the relevant render batches. |
| Switch to unrelated `vyk`, 100k | 2.63 / 4.45 ms (1.69×) | From the paste commit to the result flush, 3.16 of 3.50 ms was worker scan. The switch back to `zx` hit the whole-result cache (98 chunks avoided). |
| First list with `--with-nth`, 1M | 38.15 / 60.74 ms (1.59×) | One trace had 29.31 ms in terminal initialization, a 10.08 ms snapshot before the first list render, and 22.58 ms in that frame's flush. Block building totalled 292.71 ms over the load; the full count still completed sooner than fzf's. These spans overlap. |

The initially slower `q` step in fuzzy search reversed in the repeat
(3.00 / 2.63 ms). The no-sort `x` step narrowed to 3.41 / 4.38 ms. Neither
initial ratio on its own is a stable regression estimate.

## Round three: interactive latency

### Scan attribution

The interactive coordinator passed `max(1, threads)` to the matcher. The
option's default is zero, which selects the available CPUs in both the filter
path and fzf. In a loaded 100k-row trace the default used one worker per key;
`x` spent 3.59 and 2.27 ms in that worker on two runs. With ten workers
passed explicitly, scan spans covered 2.07 ms of wall time, but starts were
spread over 2.23 ms. Restoring the default lets the scanner use the same CPU
limit as fzf, while preserving an explicit `--threads=1`. Two traces of the
restored default put all ten `x` spans inside 0.73 and 1.61 ms. The `vyk`
intervals overlapped the one-worker times; this is not evidence of a repeatable
switch latency gain.

The synthetic `z` query matches half of each full chunk, exactly the threshold
at which the chunk cache stores a bitmap. `zx` can use that prefix bitmap;
`vyk` cannot, and switching back to `zx` hit the whole-result cache in the
trace. A 1M-row samply capture of the switch had 2.9% of CPU weight in the
ASCII candidate pass and 2.2% in span-index initialization. No reason to move
that work onto ingestion was established. At 10k the single-worker `x` scan
was only 0.32 ms in a diagnostic trace; scheduling and tty writes could both
exceed that. Scan spans alone are not a key-to-screen tail measurement.

### First list attribution

- Snapshotting took 238.28 and 79.96 ms cumulatively in two 1M-row
  `--with-nth` traces. Before any sorting or rendering, the snapshot shared
  the lock that protected ANSI parsing and field transformation. In the
  staged variant, both traces spent at most 1.14 ms in snapshotting, including
  just 3 and 4 microseconds waiting on the list lock. The coordinator can
  snapshot previously published records while the reader is tokenizing the
  next block; a field change still waits for that block to publish. Plain
  input keeps the direct, single-pass insertion path.
- The long flush was inside `write_tty`, after acquiring the output lock.
  The PTY driver read the multi-kilobyte frame in 1024-byte pieces on this
  macOS host, and could be descheduled between pieces. Synchronized updates
  have no acknowledgement to wait for. Terminal reply traffic was in the
  preceding startup query, not the list frame. A first frame could include
  both blank-list clearing and list content. In the staged-reader control
  it was 5,710 bytes in one fused frame. Erase-to-end-of-line reduced two
  fused frames to 3,041 and 3,045 bytes. It is used only on the alternate
  screen, with the default background and no window to the right. Smaller
  writes still suffered scheduling delays on the loaded host.
- Keep the startup query and activation sequence. An earlier usable frame
  can use a previously committed snapshot, but a frame still cannot render
  before the terminal startup handshake.

### Experiment not retained

Staging plain records along with transformed input added a move of every
item. Plain 1M ingestion CPU was higher in one interleaved repeat and the
ordering reversed in the other. Plain ingestion does not tokenize fields or
parse ANSI, so it keeps direct block insertion.

### Outside-in follow-up

Compared the pre-round Rust release, the final release and fzf on Apple
Silicon with Rust 1.101.0. The two interleaved sweeps covered the interactive
scenario set at 10k, 100k and 1M lines (the separate walker used 100k files).
The focused repeats used 12 trials per binary for 100k fuzzy and switch, and
nine for the staged-reader versus line-erase startup comparison. Both
all-corpus filter runs had identical match counts.

The host stayed busy despite waiting: one-minute load was roughly 156–293
on a ten-CPU machine during the release comparisons. The synthetic frame
p95 reached 38.06 ms in a plain-load follow-up calibration. Median, minimum
and p95 were collected, but these observations do not establish quiet-host
latency gains or rule out regressions. In particular, the `vyk` switch was
still slower than fzf in both focused medians, and the key-to-screen tail was
not resolved. Two 15-trial plain-load repeats put median finder CPU within
2% of the pre-round Rust release; the wall timings were less consistent.

No 10k scenario exceeded 1.15× fzf in both sweep medians. Other follow-up
candidates were first list on 1M plain, resize and field-change workloads,
ANSI full count at 1M, and typing while loading at 100k and 1M. The ANSI
traces still spent most of their wall time building items, not waiting for
the snapshot lock. The gated partial query sometimes waited 24–26 ms from
query change to snapshot while the coordinator was coalescing read events
(on both the old and new binaries); the actual partial scan was below
0.14 ms. Another run queued promptly but spent 36 ms in the tty write.
Startup gating and read coalescing were not changed. The 100k scroll
difference was below the calibration tail.

One baseline benchmark timeout was reproduced: a completed frame contained
the final count, followed by a frame with the first rows and no reprint of the
count. The driver now tracks both witnesses together. No count or screen
assertion was removed; the repaired driver completed 120 repetitions of the
previously failing 10k toggle-all fixture.

### Idle CI results after round three

Medians of four `benchmark.yml` jobs on idle x86-64 and arm64 runners. All
ratios below are sif/fzf. Each set had one metric above parity.

| Scenario set | Metrics | Geometric mean before round three | Geometric mean after round three | Above parity |
| --- | ---: | ---: | ---: | --- |
| Load (1M) and search (100k) | 71 | 0.70 | 0.50 | Walker full count (addressed since) |
| UI (100k) and search (1M) | 80 | 0.78 | 0.53 | Toggle all |

| Scenario / metric | fzf (ms) | sif before round three (ms) | sif after round three (ms) |
| --- | ---: | ---: | ---: |
| Search while loading (1M), partial key | 20.7 | 15.0 | 20.1 |
| Search while loading (1M), final key | — | 141 | 123 |
| Toggle all (100k), toggle | 10.8 | — | 11.4 |
| Accept many (100k), accept | 71 | — | 71 |

Toggle-all peak RSS was 1.07× fzf.

## Directory walker

```sh
scripts/bench-interactive.py "$FZF" "$BASE" "$SIF" --scenario load/walker --runs 9
scripts/bench-interactive.py "$FZF" "$SIF" --scenario load/walker --walker-shape=deep
cargo +ohm bench -j2 -p sif-core --features bench-internals --bench walker
PROFILE_BIN="$SIF" scripts/profile.sh --interactive load/walker
```

The default `sharded` fixture has 1,000 files per directory, `wide` has ten,
`deep` adds a 32-directory chain to each shard, and `flat` puts all files in
one directory. Criterion times traversal, path packing and counting the records
without building finder items; it creates the fixtures outside the timed loop.

| | fzf / fastwalk 1.0.14 | Previous sif | Current sif |
| --- | --- | --- | --- |
| Workers | Goroutines, 4–32 on Linux, 4/6/10 on macOS | Same limits, scoped threads per root | Same limits, caller participates; no pool for a flat root or single chain |
| Directory queue | LIFO dispatcher with buffered work, enqueue and result channels | LIFO under one mutex; separate enqueue, completion and dequeue locks | LIFO with one lock to publish children, retire the completed job and claim the next one |
| Directory reads | Linux: 8 KiB `getdents64` buffer; macOS: `opendir` / `readdir_r` | `std::fs::read_dir`, no stat for known `d_type` | Linux: reusable 32 KiB `getdents64` buffer; macOS: `opendir` / borrowed `readdir` records |
| Sorting and paths | Pooled slice of dirent pointers, allocated names and joined paths | Owned name and joined path for each result | Reused name arena and sort records; append file prefix and name directly to a worker's output block |
| Ingestion | Callback and chunk-list lock per record | Builder and list locks and event-state store per record | Same shared text arena as pipe input, two locks and one event-state store per block |

Fastwalk does not use parent-relative directory opens: `readDir` opens the
joined path, as sif still does. On both systems sif now uses parent-relative
`statat` for the `DT_UNKNOWN` fallback, not for ordinary records. The few
remaining full paths are for directory jobs and symlink handling. Keeping
parent descriptors alive across queued jobs would add descriptor-lifetime
and budget management; the regular-file workload does not need it. Sorted
regular files, other entries, then directories are still visited in each
parent; the interleaving among directories is not specified.

### Results and limitations

Apple Silicon/APFS, Rust 1.101.0, 100k files, nine interleaved trials against
`beddef2` and the reference fzf. The host was heavily loaded. Wall times below are median / minimum /
p95 in ms. Instructions are from a separate interleaved run, wrapping each
finder with macOS `/usr/bin/time -l`; system calls are from a separate 10k-file
Instruments File Activity capture, filtering to the traced finder PID and
counting `getdirentries64` in `RawVirtualfilesystemCalls`.

| Metric | fzf | Previous sif | Current sif |
| --- | ---: | ---: | ---: |
| Full list (ms) | 223 / 160 / 346 | 227 / 181 / 358 | 202 / 131 / 304 |
| Finder CPU, median (ms) | 134 | 112 | 130 |
| Retired instructions, median (millions) | 1,109 | 1,030 | 767 |
| Involuntary context switches, median | 588 | 815 | 240 |
| Directory opens / `getdirentries64` calls (10k files) | 11 / 51 | 11 / 51 | 11 / 51 |

Five interleaved 10k-file trials per shape gave the following medians; the
wide tree was faster than fzf but not the previous sif in this wall-time run.
Deep trials use `--keep-right` so the filename witness remains visible.

| Shape | Full list (ms), fzf / previous sif / current sif | Finder CPU (ms), same order |
| --- | ---: | ---: |
| Flat | 39.7 / 29.8 / 24.3 | 17.2 / 13.1 / 10.9 |
| Wide | 65.3 / 42.4 / 49.1 | 54.5 / 50.8 / 48.2 |
| Deep | 63.2 / 26.3 / 22.6 | 36.3 / 37.5 / 33.2 |

The captures had no per-file `stat` calls. Linux syscall counts were not
measured locally: with 32-byte dirents and full buffers, the 100k sharded
fixture would take about 202 `getdents64` calls including EOF reads, versus
502 with an 8 KiB buffer. The actual counts depend on the filesystem. The
macOS CPU result is close to fzf but is higher than the old sif despite fewer
instructions: the separate `time -l` run showed median user CPU falling
from 30 to 10 ms and median system CPU rising from 70 to 100 ms. Samply's
largest leaves were `getdirentries64` (35% before, 55% after) and contention
in the ingestion callback (26% before, 25% after); the latter still occurs
around batches rather than individual items. Percentages from separate
captures are not absolute durations.

Neither Rust queue waits on a timer for termination. Not spawning idle
workers for flat roots or chains and combining queue transitions reduce
scheduling overhead. The final count can still land after a coordinator
coalescing sleep if it arrives just after a partial render, and `ReadFin`
still joins the unparked poller. These are plausible contributors to the
Ubuntu arm64 spread, not an attribution from APFS measurements. Re-run on an
idle Linux runner before drawing conclusions about the Linux tail.

## Round four: typing while reading and bulk selection

### Query latency while reading

```sh
SIF_TRACE=target/loading.json scripts/bench-interactive.py "$TRACE_SIF" \
    --scenario search/loading --size 1000000 --runs 1
```

Repeat with `--threads 1` to undo the worker-count change, and build `46f4e7c`
with `c691546` reversed to isolate the ingestion-lock change. Inspect the
first `query_change` event and the following `snapshot`, `scan_worker`, and
`publish` spans in order; the stock trace summary pairs search keys with
*final* results.

The fixture sends just 128 plain rows before the key and releases the other
rows only after the 64/128 frame. The partial snapshot fits in one chunk, so
it uses one scan worker even with the restored default. The reader is blocked
on the pipe, not building records or holding the snapshot lock. In five
baseline traces with default threads and five with `--threads 1`, the first
scan took 8–23 µs, and the snapshot lock always took less than 1 µs to acquire.
Query change to snapshot took up to 16.01 and 12.56 ms, respectively.
Reversing the staging change also left the delay: in five traces the longest
query-to-snapshot wait was 21.27 ms, while the snapshot itself (including lock
acquisition) stayed below 10 µs. There were also several milliseconds of
scheduling and PTY-write delay on some runs. Neither reducing the worker limit
nor changing how the next block is built addresses a delay *before* the
partial snapshot.

The coordinator used to sleep after handling input while the reader was
active. The sleep was the same whether another read notification was pending
or a new query had arrived. It now waits on the event box until the same
coalescing deadline, but a changed search or quit can end the wait. Read and
matcher notifications still coalesce. This does not change the matcher, its
worker limit, or reader publication, and there is no throttle on a loaded
list. The old timer already existed before round three: the traces expose a
phase-sensitive delay, not a reproduction of the idle CI median regression.
With the wakeup, query change to snapshot took 0.018–3.32 ms in five traces;
in one of those trials rendering and flushing still took over 51 ms after
publish. In a separate diagnostic, the feeder stayed gated through a second
key (`x` after the 64/128 frame for `z`). The second query reached its snapshot
in 7.16–51.50 ms on the old binary. In five of six new traces, an in-progress
coalescing wait ended within 0.19 ms of the query change; the other took
9.26 ms. Both versions published the 32/128 frame while the pipe was held.

In three interleaved runs each of loaded fuzzy and switch search at 100k and
1M, median finder CPU was 0.91–0.99× the baseline. That is a check on work done,
not key-to-screen latency. The host load was around 300 on ten CPUs, and the
gated feeder itself was slow. Confirm partial, final, and loaded-list wall
latencies on idle CI.

### Bulk selection

For a previously empty selection, selecting most or all of a contiguous
pass-through result records the snapshot and its ordered range rather than
inserting one entry and retaining a chunk reference per row. Membership is
arithmetic; deselections allocate a one-bit-per-row mask on demand. Individual
selections, or selections of ranked results, still use the sparse map.
Reselected items append in selection order. The fast path uses the matching
result, not the displayed raw list, and honors reverse input order, headers,
and the `--multi` limit. Expired tail snapshots release their run when few
selections remain; reload tracking carries only the old order to the new
items. Output, status, and placeholders read from the same selection order.

Acceptance no longer sorts a full pass-through selection just to emit it in
order. In separate 100k-row samply captures, `write` was the CPU leaf for
85.8% of recorded weight before and 90.6% after. The printer still writes
line-by-line to stdout; the input-to-exit measurement is mostly output work,
not selection ordering. The two sample percentages are not absolute times.

Apple Silicon, Rust 1.101.0, 100k rows, seven interleaved trials against
`46f4e7c`. Both builds had profiling compiled in, with tracing disabled for
these trials. Retired instructions are from a separate seven-trial repeat
under macOS `/usr/bin/time -l` (same wrapper for each binary).

| Workload / median | Before | Ordered run |
| --- | ---: | ---: |
| Toggle all, finder CPU (ms) | 18.91 | 9.18 |
| Toggle all, instructions (millions) | 130.6 | 75.7 |
| Toggle all, peak RSS (MiB) | 30.06 | 14.45 |
| Accept many, finder CPU (ms) | 302.52 | 294.03 |
| Accept many, instructions (millions) | 2512.1 | 2442.8 |
| Accept many, peak RSS (MiB) | 30.06 | 14.47 |

In three separate toggle-all traces, `bulk_selection` took 8.63 ms median
before and 2 µs after. The outside-in median toggle fell from 15.54 to
4.25 ms on the loaded host. Accept wall times went in the opposite direction
in that sweep (653 to 825 ms), despite fewer retired instructions. The printer
and output destination did not change. Confirm the wall-time results on CI.

## Round five: printing and decoding

Sampling 40 filter commands by instruction count (`/usr/bin/time -l`, one scan
thread, 200k records) showed a different bottleneck from the matcher: commands
with many matches spent 75-89% of CPU time in `write`, one call per record.
Counts include the kernel. They are less sensitive to other load than wall
time, but are not latency measurements.

| Change | Workload | Instructions before | After |
| --- | --- | ---: | ---: |
| Write records in 64 KiB blocks | paths, empty query | 5,101M | 433M |
| | paths, `+s`, `e` (streaming) | 5,097M | 627M |
| | paths, `rs$` | 5,269M | 614M |
| | CJK, `日本` | 3,406M | 1,004M |
| Encode decoded text directly into the block | paths, empty query | 434M | 314M |
| | CJK, `日本` | 1,004M | 857M |
| Widen ASCII runs as blocks while decoding | paths, no match | 287M | 249M |
| | paths, empty query | 310M | 277M |
| Append selected fields without intermediate tokens | `--with-nth='{2} {1}'` | 2,261M | 2,023M |
| Read text in one representation during exact matching | paths, `!a` | 613M | 471M |
| | paths, `'src` | 436M | 381M |
| Look up class and case by block of 16 scalars | CJK, `日本` | 860M | 793M |
| | CJK, `'東京` (both changes) | 893M | 777M |
| Look up the class of each scalar below U+3100 directly | accents and kana, `main` | 1,474M | 1,413M |
| Reserve the template output | `--with-nth='{2} {1}'` | 2,002M | 1,884M |
| View fields in the record instead of copying them | `--with-nth='{2} {1}'` | 1,811M | 1,548M |
| | tab-delimited `--nth=2` | 2,129M | 1,790M |
| | AWK-style `--nth=2` | 1,690M | 1,299M |

On idle CI runners (two x86-64 and two Arm jobs, 100k records, 7 runs each),
accepting every record took 0.07x the time before this round and 0.06x that of
fzf; draining a streaming filter took 0.50x and 0.21x. The first match of the
streaming filter came 11% later (about 0.14 ms), because it waited for the rest
of its read; it is now written at once. Other scenarios were unchanged.

fzf also writes each record separately; it takes 5,455M for the first row. The
streaming filter flushes after every read of its input, so a slow producer
still sees each match at once. The interactive finder prints only on exit.

Not retained: validating a whole record before decoding instead of walking its
valid chunks (at most 1%). CJK decoding and ANSI color spans are the remaining
allocation-heavy paths; `--with-nth` went from 14 allocations per record to 5.

The `kernel_ir` checks now include the final matrix row: no stack slots, and no
failure call beyond the entry slice and the first bonus of a consecutive run.

## Round five: chunked rune search

On decoded text, the fuzzy scope's first/last-hit searches now compare eight
runes at a time. Only a matching chunk needs a first/last set-bit scan; the
suffix's partial chunk still uses the old loop. This works for an exact rune
or an ASCII case pair and leaves byte searches, candidate selection, and
scoring unchanged. Worst-case search remains linear and uses constant space.

```sh
python3 benches/rune-scan.py "$BASE" "$SIF"
python3 benches/rune-scan.py "$BASE" "$SIF" --corpus long --rounds 11
```

Apple Silicon and Rust 1.101.0, baseline `dc9c4db`. Figures are median retired
instructions from interleaved `/usr/bin/time -l` runs, including ingestion,
sorting, output to `/dev/null`, and kernel instructions. Each finder had one
scan thread. There are 200k generated path, mixed and CJK rows per corpus and
50k 800-rune rows per long corpus. `decoded-long` adds non-ASCII text to force
rune storage. `aaab` on the long fixtures repeats the head letter but never
contains the tail letter. The short ASCII and long ASCII rows are controls:
they do not use the modified rune search. Five trials per binary except the
11-trial long ASCII repeat. The initial five-trial `'nomatch` control read
+1.28% (124,550,248 → 126,139,544); it did not repeat.

| Corpus / query | Before | After | Change |
| --- | ---: | ---: | ---: |
| paths / `rs` | 788,482,171 | 786,009,018 | -0.31% |
| paths / `zzzz` | 100,634,516 | 101,083,315 | +0.45% |
| paths / `qqqq` | 91,802,590 | 92,593,267 | +0.86% |
| mixed / `abc` | 296,290,738 | 290,198,354 | -2.06% |
| mixed / `main` | 537,081,884 | 534,939,599 | -0.40% |
| mixed / `zzzz` | 280,825,184 | 275,941,969 | -1.74% |
| mixed / `日本` | 328,147,399 | 315,603,057 | -3.82% |
| CJK / `日本` | 1,015,078,613 | 986,848,522 | -2.78% |
| CJK / `東京` | 1,120,085,681 | 1,092,666,919 | -2.45% |
| CJK / `京語` | 932,144,006 | 905,655,234 | -2.84% |
| CJK / `界界` | 856,671,118 | 824,031,686 | -3.81% |
| long / `'main` | 554,189,447 | 554,367,167 | +0.03% |
| long / `'needle` | 126,784,706 | 127,289,553 | +0.40% |
| long / `'nomatch` | 120,772,034 | 120,427,738 | -0.29% |
| long / `'aaab` | 125,918,608 | 125,655,814 | -0.21% |
| decoded-long / `日本` | 856,855,678 | 649,523,260 | -24.20% |
| decoded-long / `京語` | 640,746,121 | 433,488,496 | -32.35% |
| decoded-long / `界界` | 638,697,863 | 427,790,138 | -33.02% |
| decoded-long / `語` | 845,388,707 | 633,494,500 | -25.06% |
| decoded-long / `aaab` | 640,859,436 | 437,707,244 | -31.70% |

Not retained: reducing eight Boolean comparisons to an any-hit result and
rescanning that chunk. The compiler scalarized the reduction on baseline
x86-64, and the AArch64 prototype saved only 0.75% on CJK `日本` and 13.08% on
long decoded `京語` in the initial instruction-count probe. A sum of lane flags
vectorized only half the chunk in an assembly probe. The full mask has a lane
for every comparison and needs no second pass over a hit chunk.

Emit optimized crate assembly without deferring vectorization to fat LTO:

```sh
cargo +1.101.0 rustc -p sif-algo --release -j2 --target "$TARGET" \
    --config profile.release.lto=false -- --emit asm
```

Check the inlined rune searches for `pcmpeqd`/`pmovmskb` on
`x86_64-unknown-linux-gnu` and `cmeq.4s` on `aarch64-apple-darwin`. The final
macOS executable also contains the NEON comparisons with fat LTO. See
[the mask and scan proofs](../verification/text.md).

### ANSI record building

The item builder keeps one byte workspace and one span workspace. When a
rewrite is needed it reserves enough for the input length, then builds the
final text from that workspace. Unchanged records still borrow the arena
when possible. The spans move from the scratch vector into one `Arc`
allocation. Both scratch capacities are retained for the life of the
builder. For the short ASCII profile fixtures the steady-state allocation
budget is two per styled record (text and spans) and one for an unstyled
standalone record. The public extraction API still returns an owned buffer
for rewritten bytes. Nothing changes in field selection, text decoding,
or ranking.

When the scanner encounters an ordinary byte, it skips runs in 16-byte
blocks. A minimum reduction rules out entire blocks before a scalar locator
checks the possible control bytes. False positives such as tabs fall through
without affecting the framing or the offset of any later backspace. The
minimum reduction uses the same source loop on both targets. The scanner
still visits only a constant number of bytes per skipped byte, including when
all blocks need the scalar check; control framing is unchanged.

The linked AArch64 release loads a 16-byte register and uses `uminv.16b`.
On baseline x86-64 the minimum is out of line so it lowers independently to
an unaligned vector load and `pminub` reductions (SSE2). To inspect the
optimized per-crate x86-64 assembly rather than the LTO intermediate:

```sh
cargo +1.101.0 rustc -j2 -p sif-core --release --target x86_64-unknown-linux-gnu \
    -- --emit asm -C linker-plugin-lto=no
```

Apple Silicon, Rust 1.101.0 release, five interleaved runs per workload with
100,000 records and one scan thread. `BASE` is `dc9c4db`. Counts include the
whole process and kernel work, with stdout redirected to `/dev/null`.

```sh
python3 benches/ansi-instructions.py "$BASE" "$SIF" target/ansi-workloads --rounds 5
```

Each pair is median before → median after, in millions of retired instructions. Rare means
one row in 101 matches `'rareq`; the never-match query is `zzzz` except on the
all-`a` adversarial input. All rows use `--ansi` except the last control.

| Corpus | Frequent hit | Rare hit | Miss |
| --- | ---: | ---: | ---: |
| Short ASCII paths (`main`) | 655.02 → 568.60 | 389.08 → 302.85 | 369.32 → 283.59 |
| Accents and kana (`かな`) | 780.28 → 670.87 | 729.35 → 621.01 | 605.84 → 497.20 |
| CJK (`日本`) | 929.81 → 798.53 | 733.90 → 602.58 | 727.65 → 596.06 |
| 800-character lines (`main`) | 6,997.61 → 6,008.81 | 2,053.13 → 1,065.16 | 2,021.49 → 1,032.80 |
| 800 `a`s (`aaab`) | — | — | 2,037.72 → 1,041.26 |
| Dense color changes | — | — | 945.79 → 852.31 |
| Dense SGR resets | — | — | 353.90 → 339.96 |
| Shift controls only | — | — | 393.77 → 397.50 |
| One printable byte | — | — | 70.65 → 69.66 |
| Tab-separated fields | — | — | 343.18 → 270.21 |
| Tabs only | — | — | 124.47 → 111.80 |
| Alternating printable bytes and tabs | — | — | 126.15 → 108.16 |
| Short ASCII paths without escapes | — | — | 121.24 → 83.74 |
| Same, without `--ansi` | — | — | 53.38 → 53.50 |

Not retained: reducing five exact byte comparisons with boolean OR looked
vectorized in isolation, but the inlined AArch64 block became a scalar branch
tree. Testing that predicate before the normal framing dispatch also penalized
control-dense input: the shift-only pilot went from 393.45M to 440.04M, and
still took 421.48M after removing the duplicate dispatch. The minimum
reduction avoids those per-byte tests on ordinary blocks. The final
shift-only fixture is the closest to the 1% regression limit (+0.95%).

### Decoded fields and record building

- `--nth`: AWK and one-scalar literals split decoded records in eight-rune
  chunks and locate the first separator only in a matching chunk. For longer
  literals, `memmem` searches one UTF-8 encoding and the tokenizer counts
  scalars at match ends to recover rune spans. Both paths copy only selected
  spans, preserving byte storage for ASCII-only fields. Regex and malformed
  literal needles retain the encoded path. Byte-backed records no longer
  validate known ASCII as UTF-8 before tokenizing. `Chars` remains 32 bytes on
  64-bit targets; no record retains an extra UTF-8 copy or a shared rune
  allocation. The temporary field table on decoded records uses two `usize`s
  per field, not a `Chars` per field. Worst-case splitting is still linear.
- `--with-nth`: reuse the token vector and template output. For AWK and valid
  literal needles, field decoding supplies the malformed-byte information
  without a separate whole-record validity scan. A byte regex reuses one
  whole-record validity decision. Standalone short ASCII records now need
  three allocations instead of five; the retained input can be shared in
  reader batches. Capacities persist across records, including ANSI rebuilds.
- Decode: once any rune may fold to ASCII, stop consulting the fold bitmap.
  Before that, skip the bitmap for U+3000 through U+9FFF, a zero region checked
  against the actual table at compile time. A one-byte decode from a non-ASCII
  start already implies malformed input, so no replacement-rune comparison is
  needed. The allocation estimate and retained rune storage are unchanged.

An initial multi-scalar splitter that validated each encoded field and used a
scalar ASCII test regressed the long adversarial case from 646.67M to 708.11M
instructions (+9.50%, 20k rows). It was not retained. The splitter now counts
through the known `str` and uses the chunked ASCII reduction; see the `multi`
rows below. SSE2 uses `pcmpeqd`/`pmovmskb` for separator masks and `por` for
ASCII reduction. NEON uses `cmeq.4s` and `orr`, respectively. The decode change
removes work from the existing scalar loop rather than changing UTF-8 dispatch.

Apple Silicon, Rust 1.101.0, baseline `ea47879`. Each pair is the median before
and after in millions of retired instructions including ingestion, matching,
output to `/dev/null` and kernel work. The workload driver uses `/usr/bin/time -l`
and `--threads=1`. There are 100k short paths, mixed accent/kana, or CJK records
per short corpus and 50k 800-scalar records per long corpus. The frequent query is
`main`, `かな` or `日本`, as appropriate; `'rareq` hits one record in 101, `zzzz`
misses, and the adversarial query `aaab` misses a field filled with `a`s. `nth`
uses a tab literal, `awk` the default delimiter, `multi` a `::` literal, and
`with-nth` the tab-delimited template `{2} {1}`.

```sh
python3 benches/field-instructions.py "$BASE" "$SIF" target/fields --rounds 5
```

| Mode | Corpus | Frequent hit | Rare hit | Miss |
| --- | --- | ---: | ---: | ---: |
| plain | paths | 376.96 → 375.35 | 98.16 → 98.19 | 55.32 → 55.89 |
| plain | mixed | 489.86 → 479.35 | 462.74 → 453.00 | 317.29 → 306.94 |
| plain | CJK | 673.64 → 665.53 | 343.67 → 334.73 | 335.32 → 327.54 |
| plain | long | 255.80 → 252.00 | 138.16 → 139.30 | 125.41 → 124.09 |
| plain | adversarial | — | — | 437.45 → 436.69 |
| nth | paths | 437.58 → 419.90 | 264.96 → 246.75 | 260.15 → 240.98 |
| nth | mixed | 1,385.84 → 647.21 | 1,228.36 → 488.37 | 1,179.91 → 438.24 |
| nth | CJK | 1,695.41 → 724.49 | 1,478.48 → 509.40 | 1,478.67 → 511.48 |
| nth | long | 379.03 → 347.51 | 262.94 → 233.13 | 249.29 → 219.66 |
| nth | adversarial | — | — | 1,593.32 → 665.32 |
| awk | paths | 437.55 → 418.69 | 266.69 → 247.99 | 262.78 → 245.11 |
| awk | mixed | 1,182.30 → 646.23 | 1,023.23 → 488.67 | 971.39 → 437.46 |
| awk | CJK | 1,388.84 → 725.69 | 1,165.99 → 511.31 | 1,163.59 → 506.94 |
| awk | long | 666.80 → 639.21 | 557.04 → 528.44 | 543.60 → 513.76 |
| awk | adversarial | — | — | 1,838.43 → 695.47 |
| multi | paths | 454.43 → 433.34 | 281.35 → 262.31 | 277.30 → 259.49 |
| multi | mixed | 1,416.88 → 923.48 | 1,255.52 → 761.26 | 1,206.75 → 708.79 |
| multi | CJK | 1,723.85 → 1,070.42 | 1,491.39 → 849.35 | 1,496.35 → 851.22 |
| multi | long | 399.33 → 374.02 | 287.81 → 259.08 | 274.30 → 245.44 |
| multi | adversarial | — | — | 1,629.97 → 1,582.02 |
| with-nth | paths | 745.47 → 676.52 | 307.89 → 239.68 | 297.17 → 229.23 |
| with-nth | mixed | 1,309.77 → 1,082.62 | 1,336.17 → 1,109.93 | 1,204.12 → 979.34 |
| with-nth | CJK | 1,842.67 → 1,523.75 | 1,518.20 → 1,200.14 | 1,508.59 → 1,191.90 |
| with-nth | long | 424.04 → 384.04 | 338.98 → 289.80 | 323.22 → 275.98 |
| with-nth | adversarial | — | — | 790.35 → 702.80 |

The plain ASCII controls do not enter the changed field or decode kernels.
Plain and `with-nth` used seven trials; the field scans used five. The plain
path miss initially read +1.02%; a 19-trial repeat gave 56.41M → 55.64M.
In that repeat plain long rare/miss read +1.12%/+3.08% (141.55M → 143.13M and
122.91M → 126.69M). At four times the input size, 11-trial medians were
476.12M → 474.06M and 430.75M → 428.31M; neither increase repeated. Treat
sub-percent differences on these controls as unresolved on the shared host.

See [field splitting proofs](../verification/terminal.md) and
[decode proofs](../verification/pglyph.md).

## Round five: exact candidate jumps

Exact matching keeps its subsequence feasibility test for multi-rune queries.
When no prefix is pending, the jumping path advances to the next possible
head instead of stepping through misses. ASCII uses
`memchr`/`memchr2` and their reverse forms, and seed the jump from the
already-computed feasibility scope. A one-byte pattern needs only a directional
head search to establish feasibility. The ASCII loops specialize by direction
and fold bytes directly. A small lookahead prefers scalar stepping for dense
heads unless the initial jump already covers most of the line. On decoded
lines the jump is restricted to long lines whose fold-safe prefilter already
found a distant first candidate; the lookahead and subsequent jumps reuse the
eight-rune chunk searches.

The instruction series compares against `c303238` on Apple Silicon with Rust
1.101.0, `--threads=1`, and output discarded. The [full table](exact-scan-results.md)
includes both directions, every workload, and the rejected experiments. Run a
corpus at a time to keep repetitions bounded:

```sh
python3 benches/exact-scan.py "$BASE" "$SIF" --corpus long --rounds 7
python3 benches/exact-scan.py "$BASE" "$SIF" --corpus dense --rounds 7
```

| Corpus / query / direction | Before | After | Change |
| --- | ---: | ---: | ---: |
| Short paths / `'main` / forward | 226,918,758 | 190,819,023 | -15.91% |
| Accents and kana / `'main` / forward | 435,045,477 | 412,520,019 | -5.18% |
| 800-byte ASCII / `'main` / forward | 542,164,224 | 148,547,553 | -72.60% |
| 800-byte ASCII / `'main` / backward | 158,233,466 | 156,926,339 | -0.83% |
| 800-byte ASCII / `'aaab` / forward | 126,363,446 | 124,687,300 | -1.33% |
| 800-rune mixed / `'日本` / forward | 4,455,243,792 | 3,916,147,552 | -12.10% |
| 800-rune dense CJK / `'漢字` / forward | 4,555,544,105 | 4,594,786,099 | +0.86% |

No final workload exceeded 1% more retired instructions across 124
corpus/query/direction combinations. The largest increase was the dense CJK
row above; the largest reduction was 85.40% on `dense-offset` / `'ea` backward.

Eager byte/rune searches saved work on sparse heads but regressed repeated
hits. Gating on length and distance alone did not fix regressions in the
scalar byte loop. Seeding and sampling helped discriminate sparse heads from
dense ones, but direction specialization and direct byte folding were needed
for the scalar path. Removing the multi-rune byte prefilter cut some setup
cost, but raised the forward long `'aaab` case from 131M to 7,647M instructions:
a missing `b` otherwise rejects the record before trying repeated `a` heads.
A distant first rune on its own also proved insufficient: dense CJK after a
miss run needed the same neighborhood check as the byte path.

A rarest-character anchor was not implemented: its frequency ranking and
candidate translation would add per-record setup, and rejecting by an interior
character would need a different skip contract. `memmem` or slice comparison
was not implemented: the byte text and scalar pattern do not have the same
representation, and byte comparison alone does not cover case-insensitive or
normalized matching. For the short patterns measured here the useful change
was avoiding misses, not widening the verification of each surviving prefix.

The skip intervals advance monotonically in scan order. Fixed-width lookahead
does not change the worst case of O(text length × pattern length) or the
constant extra search space. Overlaps, threshold exits and exact scores use
[the same selection proof](../verification/scans.md). Assembly from the two
baseline targets (command above) shows `pcmpeqd`/`pmovmskb` on x86-64 and
`cmeq.4s` with lane narrowing on AArch64 in the decoded candidate searches.
The exact-scan IR assertion additionally checks that an exhausted callback
eliminates the scalar scan entirely.

## Round five: folded candidates

A decoded line with the fold flag no longer always has to step over every
rune. For an ASCII needle, the eight-lane mask accepts the needle, its ASCII
case partner when relevant, and every rune at or above U+00C0. The last
comparison is deliberately conservative: it rules out ASCII runs without
consulting the Unicode tables, but every surviving candidate still goes
through the original acceptance rule. Exact matching uses the mask in either
scan direction, including boundary-exact. The V2 prefilter uses the same
mask to find the next greedy hit and keeps a predecessor before the earliest
possible head, allowing scoring to omit the irrelevant prefix. The V2 slab
budget still uses the full line length.

Short lines and lines sampled as dense keep scalar stepping. On long sparse
lines exact matching also checks the eight lanes at the scanning edge: if all
lanes are candidates and the edge starts with a literal head, an exact folded
search for the other end can reject a repeated-head miss before the scalar
scan. For example, `aaab` in a long run of `a` does not need to restart at every
`a`. An absent tail cannot produce an occurrence; a present tail leaves
selection unchanged. The extra search is linear and uses constant space, so
the exact worst case remains O(text length × pattern length). The feasibility
scan is linear: the cursor advances after every candidate and only a partial
chunk can be examined again. No scratch allocation was added.

The generic raw-rune gate still cannot certify absence on foldable text. V1
and the decoded V2 singleton retain their existing feasibility routes; the
former cannot use V2's scoring scope in place of its directional window, and
the latter can already stop at its first qualifying forward hit. Prefix and
suffix match fixed alignments and do not search for candidates. Non-ASCII
needles and byte-backed records keep the existing searches.

The initial edge-only density probe missed a long accent run with an ASCII
suffix: backward exact `main` took 3,409M → 3,986M instructions. Sampling the
interior fixes that. Probing only the same alignment in the middle also let a
periodic accent run through: forward `zqx` took 1,024M → 1,055M. The final probe
checks adjacent positions there. Using just the conservative mask to reject a
missing tail was insufficient: a lone accent is a candidate even when it
cannot fold to the tail. The verified tail search checks the actual fold.

The [96-case instruction-count matrix](folded-scan-results.md) compares
against `7f187c3` on Apple Silicon with Rust 1.101.0. The largest measured
increase was 0.47%; the largest reduction was 92.51%. Byte-backed controls
also vary in whole-process counts; no byte-search algorithm changed. The
same assembly command as for
[raw rune search](#round-five-chunked-rune-search) shows `pcmpeqd`, `pcmpgtd`
and `pmovmskb` on SSE2, and `cmeq.4s` and `cmhi.4s` on NEON. Both process all
eight lanes before testing the mask. The IR assertion also covers the folded
mask, and [the search proofs](../verification/scans.md) retain feasibility,
exact scores and ordered occurrences.
