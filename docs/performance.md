# Interactive performance

Run from the checkout root. Set `FZF` to the reference release executable,
`SIF` to the release executable under test, and `TRACE_SIF` to a separate build
with `--features profiling`. Use the same toolchain for compared Rust releases.

| Question | Command |
| --- | --- |
| What scenarios exist? | `scripts/bench-interactive.py --list` |
| When do the first items and the completed list appear? How much CPU and resident memory did the finder use? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario load --jsonl target/load.jsonl` |
| How does ingestion scale beyond 1M records? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario load/plain --size 10000000` |
| How does the real directory walker scale? | `scripts/bench-interactive.py "$FZF" "$SIF" --scenario load/walker --walker-size 1000000` |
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

## Measurement details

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
  toggle-all and accept-many (1M). No corpus generation time is included. The
  timings reflect warm filesystem caches, not a controlled cold disk.
- The PTY handles terminal queries, sends real key/resize events, and drains
  the rendered bytes. It waits for the closing synchronized-update sequence
  after the relevant marker. Final search markers require the expected count,
  a stopped reader and no progress percentage. Each step has a distinct count
  from the previous one, or a distinct render witness for interface actions.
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

## Traces and sampling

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
cargo +1.101.0 build --release -j2
mkdir -p target/performance
cp target/release/sif target/performance/sif-default
cargo +1.101.0 build --release -j2 --no-default-features
cmp target/performance/sif-default target/release/sif
! nm target/release/sif | grep -E 'sif_util.*trace|ScanCounters'
! strings target/release/sif | grep -F SIF_TRACE
nm "$TRACE_SIF" | grep 'sif_util.*trace' | head
```
