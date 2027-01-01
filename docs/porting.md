# Porting guide

sif is a port of fzf at commit `f344eab223f217f3ab2bad8005c4eedb19a96634` (v0.77.0-4).

## Approach

1. `scripts/bootstrap.sh` translates fzf and its Go tests mechanically with
   [go2rust](https://github.com/tylerlaprade/go2rust). The result links go2rust's GPL-3.0 runtime,
   so it is **never committed**. It is a local reference: it shows each Go construct in Rust and is
   a second oracle next to the Go binary.
2. The crates here are native Rust written from fzf's MIT-licensed Go source. Do not copy from
   go2rust's runtime (`gort`) or depend on it.
3. Behavior is checked by fzf's Go unit tests ported to Rust, by fzf's own tmux-driven Ruby suite,
   and by comparing output with the Go binary.

## Layout

| Crate      | Go source                                                             |
| ---------- | --------------------------------------------------------------------- |
| `sif-util` | `src/util/*`                                                          |
| `sif-algo` | `src/algo/*`                                                          |
| `sif-tui`  | `src/tui/*` (light renderer; tcell and Windows are out of scope)      |
| `sif-core` | `src/*.go`, one module per Go file (`terminal.go` is split)           |
| `sif`      | `main.go`                                                             |

## Conventions

- Names: Go `FooBar`/`fooBar` becomes `foo_bar`; types keep their name in `UpperCamelCase`; constants
  become `SCREAMING_SNAKE_CASE` or enum variants. Keep one module per Go file with the same name, so
  that the API of a module can be predicted from the Go source.
- Keep fzf's explanatory comments where the reason still holds.
- Types:
  - `rune` is `char`. Invalid UTF-8 decodes to U+FFFD per byte, as in Go.
  - `int` is `i32` for screen geometry and signed arithmetic, `usize` for lengths and indexes.
  - Input lines and anything derived from them are bytes (`&[u8]`, `Vec<u8>`); they may be invalid
    UTF-8 and must survive a round trip. Options, queries and unexpanded templates are
    `&str`/`String`. Use `OsString` for expanded Unix commands and environment entries and
    `&[u8]` for OSC 8 URI and parameter payloads.
  - `(T, error)` is `Result<T, E>`; "not found" is `Option`, never `-1`.
  - `iota` constants are enums; bit flags are a newtype with associated constants.
  - `interface` is a trait object only where more than one implementation exists.
- Ownership:
  - A `Chunk` is immutable once shared (`Arc<Chunk>`). The chunk being filled is owned by `ChunkList`
    and copied into a snapshot. `change-with-nth` builds new chunks; it never edits shared items.
  - A rank entry (`RankedItem` in `result.rs`) is a small `Copy` value with the chunk and item index
    and the rank points. `Merger` owns the `Arc<[Arc<Chunk>]>` that resolves it to an `ItemRef`.
- No package globals. The scoring scheme is `&Scheme` (from `Scheme::new("default" | "path" |
  "history")`), the sort criteria live in `Pattern`, and the `Col*` colors live in a `Palette`
  returned by `init_theme`.
- Concurrency: `std::thread`, `std::sync` and atomics. No async runtime. Use blocking waits
  with a cancellation wakeup where possible. Readiness uses `sif_util::wait_readable` on
  borrowed descriptors; macOS `poll` does not reliably report readiness on ttys or FIFOs.
- `unsafe` is denied by default. A module that needs it (SIMD, libc) opts in with
  `#![allow(unsafe_code)]`, stays small, offers a safe interface, and has a `// SAFETY:` comment on
  every block.
- Port every Go test of a file, in the same order and with the same name in `snake_case`.
- Everything in the repository is in English. Never write local paths, user names or credentials.

## Known boundaries

- macOS and Linux are supported. Windows and the tcell backend (including its tests) are out of
  scope. Shell integration embeds the upstream scripts; the standalone `fzf-tmux` wrapper is not
  shipped.
- Typed text, option strings and binding templates are Unicode, so malformed bytes in command-line
  arguments or environment-based options are not preserved the way raw input and substituted item
  bytes are. Status JSON only represents Unicode text. `AnsiState::write_ansi` is the lossless
  serialization API; `Display` is a UTF-8 diagnostic view. As in Go, OSC 8 parsed from terminal
  input rejects malformed UTF-8 and control characters; byte-exact serialization does not bypass
  that input validation.
- An accepted item keeps its invalid bytes. fzf prints U+FFFD for them once it has drawn the item.
- With `--freeze-right`, fzf can write the ellipsis of the shortened middle over the first
  characters of the frozen fields, as both share a slice. sif shows the fields intact.
- Escape framing uses a monotonic deadline rather than counting sleeps. Exact timestamps, process
  scheduling and platform-derived error strings are not part of the compatibility guarantee.
- The primary release acceptance checks are the upstream Ruby suite, fixed tmux captures, and
  filter differentials. Use [`scripts/bench-pty.py`](../scripts/bench-pty.py) for startup, key-to-redraw
  and idle activity. Runnable examples and dependencies are in [testing.md](testing.md).

## Local toolchain

The MSRV is 1.96 and the CI toolchain is 1.101. For faster local builds, [Ohm](https://github.com/astral-sh/ohm) (`cargo +ohm`) and
[mold](https://github.com/rui314/mold) 3.1 or later work on Linux and macOS (beta there):

```bash
RUSTFLAGS="-Clink-arg=-fuse-ld=mold" cargo +ohm nextest run -j2 --workspace
```

Neither is required, and neither is used for release builds.
