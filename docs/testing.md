# Testing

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
# Screens after every key: seed, number of the first scenario, and count.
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
`.cargo/mutants.toml`. The weekly/manual workflow uploads reports even when a
shard fails so missed, timed-out, and unviable mutations can be distinguished.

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
