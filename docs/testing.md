# Testing sif

## Release acceptance and terminal latency

Build a release binary, then run the shell suite and screen and filter comparisons.
Set `RUBY` to a Ruby 3.4+ interpreter. The shell suite also needs tmux and Zsh;
Bash 5, Fish and Nushell enable their additional integration tests.

```sh
cargo +1.101.0 build --release -j2 --locked
RUBY=ruby scripts/integration.sh target/release/sif -j 10
LC_ALL=C.UTF-8 scripts/tmux-compare.sh /path/to/upstream/fzf target/release/sif
LC_ALL=C.UTF-8 python3 scripts/diff-filter.py target/release/sif /path/to/upstream/fzf
python3 scripts/bench-pty.py /path/to/upstream/fzf target/release/sif
python3 scripts/bench-pty.py --services /path/to/upstream/fzf target/release/sif
```

The PTY benchmark measures fork-to-first-list and key-to-matched-list redraw.
It samples process wakeups on macOS and uses context switches as a proxy on
Linux. `--services` also starts an idle HTTP listener and a silent preview;
run without concurrent test or build jobs for meaningful timings.

Example on macOS (Apple M1 Max, interleaved release binaries, five starts and
100 keys per binary per mode). These are single-run estimates on a shared host,
not thresholds; tail latency is sensitive to scheduling.

| Workload | Finder | Startup median (ms) | Key median / p95 (ms) | Idle interrupt wakes/s |
| --- | --- | ---: | ---: | ---: |
| List only | fzf | 19.65 | 0.53 / 2.03 | 32.93 |
| List only | sif | 13.71 | 0.29 / 2.46 | 0.00 |
| HTTP + silent preview | fzf | 31.45 | 0.31 / 2.24 | 133.15 |
| HTTP + silent preview | sif | 17.60 | 0.28 / 3.08 | 0.00 |

## Tests and properties

```sh
cargo +ohm test -j2 --workspace --locked
cargo +ohm fmt --all --check
cargo +ohm fmt --manifest-path fuzz/Cargo.toml --all --check
CARGO_TARGET_DIR=target/clippy CARGO_BUILD_BUILD_DIR=target/clippy \
  cargo +1.101.0 clippy -j2 --workspace --all-targets --locked -- -D warnings
```

The default proptest case count is small. Use `PROPTEST_CASES=10000` for a
longer run or `PROPTEST_RNG_SEED=<seed>` to replay a seed. The matcher model
uses an explicit small alphabet, candidate enumeration, and straightforward
subsequence traversal. It checks every matcher's existence/range, contiguous
scores where applicable, v1 scoring, and v2 position witnesses. Tests
compare byte and rune storage paths, both directions, and reusable vs.
unbounded scratch. The original exhaustive and prefilter tests also compare
fast paths against the general algorithm.

Some natural laws are not Go contracts: boundary-exact uses a bonus on the
side it scans from, v2 may have a different start without traceback, and
v2 scoring uses finite-width state, resets and early exits rather than
finding a mathematical maximum over all alignments. The v2/v1 score law is
checked only for empty and single-rune queries. Normalization is tested with
correspondingly normalized patterns, not by passing a non-normalized query to
the normalized matcher. Chars tests model Go's per-byte replacements and
line-cap edge cases. Width segmentation uses a separate Unicode 15.0
implementation; wrapping uses the byte-width API as an oracle for Chars'
separate rune-width engine. Width policies additionally check the known ASCII
and CRLF cases and that ambiguous-wide never narrows a cluster. Regenerate
case/category fingerprints with `go run verification/go-unicode/main.go`
using a Go installation with Unicode 15.0 tables (the program checks this).

The laws of `sif-core` and `sif-tui` are in their `tests/properties.rs`. They
compare snapshots, mergers and incremental searches with plain vectors and fresh
scans. Two laws are weaker than they look, as in Go: ANSI states compare
hyperlinks by identity, and a printed range that starts at -1 loses its end.

## Comparison with fzf

Both scripts take a reference binary built from the commit in
[`porting.md`](porting.md) and need a UTF-8 locale. Without the random options
they run a fixed set of cases.

```sh
# Output, messages and exit codes of --filter; prints a minimized input.
scripts/diff-filter.py <sif> <fzf> --seed 7 --seconds 60 --failures 5
# Visible screen cells after every key: seed, number of the first scenario, and count.
scripts/tmux-compare.sh --random 7 0 100 <fzf> <sif>
# Replay one scenario and show its screens.
scripts/tmux-compare.sh -s --random 7 42 1 <fzf> <sif>
```

Before looking into a difference between screens, compare the reference with
itself: some screens depend on timing in fzf too. The scenarios wait for a stable
screen after every key for this reason, and a machine under heavy load can still
be too slow for that.

## Fuzzing

Install nightly and `cargo-fuzz` (`0.13.2` is used in CI):

```sh
rustup toolchain install nightly-2026-12-16 --profile minimal
cargo +nightly-2026-12-16 install -j2 --locked cargo-fuzz --version 0.13.2
CARGO_BUILD_JOBS=2 cargo +nightly-2026-12-16 fuzz run matchers -- -max_total_time=60 -max_len=256
```

Repeat for `chars`, `width`, `ansi`, `options` (with key bindings),
`placeholder`, `terminal_input` and `http_request`. The `fuzzing` feature of
`sif-core` exposes two parsers that are otherwise private; nothing else may
enable it. The fuzz project has a separate manifest and
lockfile. With a custom compiler/linker environment, unset `RUSTFLAGS` and
`CARGO_ENCODED_RUSTFLAGS` before running: an explicitly empty encoded flag
variable can silently suppress cargo-fuzz's instrumentation. Check the log
for loaded coverage counters. Use at most two concurrent fuzzers locally.
Corpus and crashing inputs go to `fuzz/corpus/` and `fuzz/artifacts/`; replay a
crash by passing its path after the target and keep minimized reproductions as
Rust regression tests. Do not commit arbitrary generated corpora.

## LLVM IR checks

The `sif-algo` and `sif-util` `kernel_ir` targets use the dev-only `ir-assert`
dependency against the real kernel bodies. To run the ignored tests with the same compiler
as the dedicated CI job:

```sh
# ir-assert's nested build must keep its build directory under its target directory.
(
    unset CARGO_BUILD_BUILD_DIR
    CARGO_BUILD_JOBS=2 cargo +1.101.0 test -j2 -p sif-algo -p sif-util --locked --test kernel_ir -- --ignored
)
```

Tests check absence of panic paths, calls and allocas, including in `ascii_prefix`
and `count_runes`. Both orientations of the directional index and their
hand-written equivalents must be branch-free. The eight-rune mask builder
must also be branch-free and fit an IR size bound that rules out scalarized
lane comparisons, both for raw equality and for the folded variant with the
U+00C0 cutoff. The decoded field's ASCII check also has an IR size budget
for the eight-lane OR reduction and its scalar tail. An exhausted
exact-candidate callback must not enter the scalar exact loop or load its text.
These are structural checks, not exact machine-instruction counts, and do not
rely on unsafe in the library.

## Profile assertions

`crates/profile-assert` is a development-only helper for asserting what one test
case costs. `Profile::of(samples, work)` counts the allocations of one warm run,
then samples the instruction pointer on CPU time and attributes each sample to
its function and every function inlined there. Only the calling thread is
observed.

```rust
Profile::of(400, || scanner.scan(&request))
    .allocates_at_most(40)
    .spends_at_most(0.02, "search_category");
```

Allocation counts are exact, so give them the current value. Shares are
estimates: an assertion fails only if the share exceeds its limit by three
standard errors. They do not depend on how fast or busy the machine is, but are
not a measure of speed either. Assert the absence of a cost that should not be
there, not the distribution of useful work. A failure prints the most expensive
functions.

`crates/sif-core/tests/profiles.rs` has a case for each kind of query and input.
Decoded `--nth` may allocate span and result vectors and the selected text,
not encoded records or discarded fields. Standalone ASCII `--with-nth` has a
three-allocation budget: two for the original record and one for the final
text; a batch can share the original's backing storage. These tests need an
optimized build with line tables:

```sh
cargo +1.101.0 test --profile bench -p sif-core --locked --test profiles -- --ignored
```

## Comparisons with fzf and instruction budgets

The `compare` job of the CI workflow builds the pinned fzf revision and compares
filter output, the screens of `scripts/tmux-compare.sh`, and the commands that
start a popup:

```sh
python3 scripts/popup-compare.py /path/to/fzf "$PWD/target/release/sif"
```

`popup-compare.py` puts fake `tmux` and `zellij` commands on the path. They record
their arguments and the generated script, then act as the finder in the popup.

`scripts/instructions.py` counts the instructions of filter commands with
callgrind (Linux) and fails if a case takes 3% more than
`benches/instructions.json`. After an intended change, run it with `--write` on
x86-64 with the compiler of the CI job, or copy the counts that the job prints.

## Coverage

```sh
cargo +1.101.0 llvm-cov --workspace --exclude profile-assert --summary-only
```

To include the integration suite, build and run everything in the environment
printed by `cargo llvm-cov show-env --sh`, then use `cargo llvm-cov report`. Look at
uncovered code, not at the percentage: unused code and features without any test
both show up there.

## Mutation testing

Install `cargo-mutants` 27.1.0. Use two workers, limit the compiler build jobs,
and select one module and one zero-based shard at a time. For example:

```sh
CARGO_BUILD_JOBS=1 cargo +ohm mutants -j2 -p sif-algo -f algo.rs --shard 0/8
CARGO_BUILD_JOBS=1 cargo +ohm mutants -j2 -p sif-util -f chars.rs --shard 0/8
```

Advance the numerator to cover the whole module. Use more shards for shorter
local batches, `--list` to enumerate the exact shard, and `-o <directory>` to
keep each batch's report. Unset custom build/target directories for mutation
runs so workers use separate build trees. For an isolated rerun, copy the
surviving mutation's name into a precise `--re` filter. A surviving mutant is
not proof of a bug or equivalence; prefer a test for the observable behavioral
difference. Any equivalence exclusion needs its own reason in
`.cargo/mutants.toml`. The weekly/manual workflow includes options, actions,
pattern, chunklist, and matcher. It shards the option arguments, parsers, and
validation separately, uses 16 shards for width instead of eight, and enables
`profiling` for the pattern and utility state shards so tests can check scan
counters. Reports are uploaded even when a shard fails so missed, timed-out,
and unviable mutations can be distinguished.

## Verus

Install the toolchain shown in the release's `version.json`, check the archive
SHA-256 for your platform, and run the unpacked release's `verus` executable:

```sh
rustup toolchain install 1.100.1 --profile minimal
verus --version
verus --crate-type lib verification/main.rs
```

The workflow contains the exact Linux archive and checksum. See
[`verification/README.md`](../verification/README.md) for the proof scope.
