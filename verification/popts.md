# Options, request parsing and shell quoting

The executable kernels are in `crates/sif-core/src/parse_bodies.rs` and
`crates/sif-util/src/quote_bodies.rs`. `lemmas_popts.rs` gives the grammars,
sequence specifications and proofs. Cargo uses the same executable blocks.

## Findings and compatibility limits

- **A history cursor can already be stale after append.** Load a file with two
  saved lines, set the limit to one, then append a nonempty line. The draft
  cursor was 2 but the truncated history has only two slots; `current()` can
  panic. Go leaves the cursor unchanged as well. The normal terminal calls
  append as it exits and does not navigate afterward. The move contracts
  establish preservation of a *valid* cursor, not recovery of an invalid one.
- **Range printing is not injective.** `1..` and `..-1` normalize to `..`.
  Go also prints any start bound of `-1` as `-1`, so `-1..-2` does not
  round-trip to its original end bound. An empty range list prints the empty
  string, which is not a valid `--nth` option. The theorem states the exact
  result of reparsing, not identity for arbitrary public `Range` values.
- **Action arguments are not a balanced-parenthesis grammar in Go.** The first
  matching closing byte before `+`, `,` or end of input wins. For example,
  `(outer(inner)+continued)+down` closes at the first `)`; imposing nested
  balancing would change which bindings are accepted. The proof includes the
  nested case where an interior `)` is followed by another `)` and is skipped.
- **HTTP body retention is now limited to the declared length.** Previously
  the scanner could accumulate bytes it would later discard. The scanner
  still prioritizes CRLF and reads in the same order; capping the stored body
  preserves the prefix passed to the action parser and the incomplete-body
  test. There is no change to the accepted request grammar.

## Contracts

| Kernels | Checked by Verus |
| --- | --- |
| `decimal_magnitude`, `parse_i64`, `parse_option_integer` | Optional sign followed by ASCII digits; success exactly when the mathematical value fits the signed or unsigned bound. Includes the entire `i64` domain, sign-only input, leading zeros, overflow and junk. Option integers first parse as `i64` and only then clamp to `i32`. |
| `range_dot`, `normalize_range`, `parse_range_bytes`, `parse_nth` | Exact singleton and open/closed interval grammar, including the negative-to-positive rejection and normalization. A comma list accepts exactly its valid fields (no `+` signs), in order, without dropping empty fields or treating an empty list as valid. |
| `render_decimal`, `format_range`, `format_range_list` | Canonical signed decimal without overflow, and exact reparse result for generated range text. The list theorem accounts for order, invalid raw ranges and all Go display normalizations. |
| `digit_end`, `float_lexeme` | Maximal ASCII decimal/hexadecimal digit runs, optional point, exponent, internal underscores, and the one optional underscore after a hexadecimal base marker. Successful hex parts refer to exactly the mantissa and exponent syntax, in bounds. The separate `NaN`/infinity cases are handled by the caller. |
| `hex_mantissa`, `hex_plan`, `round_hex`, `power_of_two_bits` | Packed value equals the hexadecimal value of the retained prefix; earlier prefixes fit below the cut threshold. The sticky bit says some discarded digit is nonzero. Scale tracks which retained or dropped digits lie after or before the point. The plan preserves guard bits including for subnormals, and integer rounding uses nearest with ties to even (unless the sticky bit makes the remainder greater than half). A scale plan gives an encodable binary exponent. |
| `border_code`, `margin_slots`, `preview_sep_at`, `preview_alternative`, `preview_*_token` | Exact border spellings, optional default, and one-to-four margin side replication. Preview scans select maximal delimiter runs and plain tokens, recognize precisely the alternate layout spans, and check the size, header and scroll syntaxes. The scroll grammar permits the optional field, signed adjustments, and the optional signed positive divisor. |
| `pair_cut`, `action_closing_byte`, `action_argument_end` | The separator consumes one byte and the two adjacent slices plus that byte recover the original mask exactly. Action arguments use the matching delimiter kind and the first Go-compatible close. Original binding/key pieces use these same cuts. |
| `query_edges`, `query_piece`, `query_unescape`, `term_operands`, `term_group` | Trimming preserves escaped edge spaces. Each piece ends at the first unescaped ASCII space. Escape decoding preserves every payload byte in order, interpreting backslash-space and literal tab as space. Operand slices retain all bytes except the selected operators. Group transitions distinguish OR markers, empty operands, alternatives and the start of another AND group. |
| `content_length`, `request_buffer_done`, `scanner_capacity`, `append_http_body`, `trim_line_edges`, `get_request_query` | Content length is a positive signed-syntax decimal no larger than the configured limit. Buffer readiness uses the unbounded size sum without overflowing. Growth is capped, body retention is the declared prefix, and edge trimming removes only the configured newline bytes. GET recognizes exactly its existing request/query prefix grammar, and query bytes are ASCII. |
| `key_matches` | Acceptance is equivalent to full byte equality. The loop processes all byte pairs for equal lengths without content-dependent control flow; Verus proves the XOR/OR reduction, not timing or compiler behavior. |
| `history_previous`, `history_next`, `history_excess` | Cursor moves clamp at the ends of a valid history; the removal count retains exactly the smaller of the completed line count and the limit. Loading history uses the newline-only instance of `trim_line_edges`. |
| `quote_bytes`, `scan_posix_word`, `posix_round_trip` | Exact byte encoding for POSIX, Fish and Nushell. The canonical POSIX path of both production word scanners decodes the real encoder's result to the original word, including empty strings, separators, quotes, backslashes and arbitrary raw bytes. The proof composes the two shared executable kernels. |
| `env_entry_separator`, `select_env_entries`, `encode_become` | A valid environment entry uses the first `=` except for the leading-`=` key rule, excludes NUL, and keeps unkeyed records. For each key exactly its last valid entry is kept, in original order. Become output contains the command and all NUL-free environment records in order, each separated by a NUL, or is empty for a NUL-containing command. |
| `shell_identifier`, `escape_tmux_bytes`, `tmux_cells` | Environment export identifiers use the shell's ASCII identifier grammar. tmux format/path escaping doubles every `#` and backslashes only a trailing `;`, preserving other bytes. Integer pane dimensions use the original saturated percentage and footprint clamp. |

## Call sites and trust

- The numeric loops take their starts from verified sign, digit and delimiter
  cuts. The duration adapter uses `digit_end` with start zero and
  `decimal_magnitude` with start zero on the returned whole-number prefix.
  On supported targets `usize` is at most 64 bits for content-length parsing.
- `parse_float` takes the hexadecimal mantissa only from a successful
  `float_lexeme` result. The verified mantissa alphabet and bounds therefore
  apply. The plan is only used for a nonzero packed value, so subtracting its
  leading zeros from 64 gives a bit count in `1..=64`. A scale plan guarantees
  drops below 64 and exponents in `-1074..=1023`; the caller only rounds with a
  positive drop. Decimal float conversion, the final IEEE multiplication and
  `parse_size`'s float comparisons use the ordinary Rust `f64` operations.
- `parse_preview_window_impl` enters each scan with the previous end or zero;
  every next start and alternative endpoint comes from a successful scan.
  `mask_action_contents` calls `action_argument_end` on a nonempty suffix
  after `action_closing_byte` returns its close. Case conversion, regular
  expression name detection, and delimiter masking stay in the caller. The
  mask replaces argument spans with the same number of ASCII bytes and its
  punctuation rewrites preserve byte lengths; visible separators are ASCII
  boundaries in both the mask and the original input. UTF-8 indexing in the
  preview and query adapters likewise cuts only at ASCII syntax or the end.
- HTTP body accumulation starts empty, enters the body after processing
  content length, and never changes that length while appending. Before each
  append the current body is within the declared size, as ensured by the
  previous append. The scanner's syscall and CRLF-search adapters are not
  part of the content-length theorem. History starts with a draft slot and
  drains the prefix computed by `history_excess` before pushing a new draft.
- Rust slices are bounded by `isize::MAX` for these byte buffers, so the quote
  allocator's initial `len + 2` is representable. The UTF-8 adapters remove
  or insert ASCII syntax only. The canonical scanner does not claim that a
  noncanonical word is invalid shell syntax: it leaves other syntax to the
  general scanner. The core parser does not use the canonical fast path for
  environment expansion.
- The environment getter indexes `0..count`, returning exactly that entry's
  borrowed `OsStr` bytes. The sink starts with an empty `HashSet` and vector,
  uses `HashSet::insert` with slice equality, constructs `CString` from the
  verified non-NUL bytes, and reverses the result once. The become encoder
  uses the same index/getter interface over its input records. These are
  reviewed and exercised adapter contracts, not assumptions about our code.
- New trusted standard contracts: `std::hint::black_box` returns its argument
  unchanged (used by the key comparison; equality tests exercise the path),
  and `i64::saturating_mul` clamps the mathematical product to `i64` (tmux
  compares against `i128` multiplication in ordinary tests). Neither contract
  asserts a timing guarantee. `String::with_capacity` and `slice::to_vec` use
  the already listed standard contracts.

## Negative controls and checks

Each shared executable contract was checked against a temporary body mutation;
Verus flagged each affected kernel. The following are the mutations, grouped by
area:

- Ranges and integers: fail to normalize `-1`; discard the next digit;
  return `-1` for the signed minimum; invert the first-byte match; search for
  `.,`; reject positive-start intervals; reject `-` instead of `+` in nth;
  erase list end bounds; clamp the lower overflow to the upper endpoint;
  replace the parsed option integer by zero; print a comma in a range;
  divide the decimal digit extraction using remainder nine; join by `;`.
- Float and preview grammars: miss hex `f`; forget to consume the digit
  following `_`; ignore a leading `-`; accept an empty exponent; change the
  `line` spelling; ignore preview commas; let nested `<` through alternative
  scanning; allow bare `%` and leading-zero headers; use `%` instead of `/`
  in scroll divisors; copy the wrong right margin. For hex arithmetic: change
  one nibble, invert the sticky flag, invert sticky rounding, shift the
  exponent bits by 51, require one dropped bit even when none is needed.
- Query and bindings: ignore escaping at the term split and at right trim;
  decode tab as `_`; change equals to prefix; suppress a required group split;
  pair `{` with `)`; use `.` as an argument separator; overlap a split cut.
- History and HTTP: decrement twice, reset a cursor at the end, invert the
  excess calculation; reject length one, change readiness to strict `>`, miss
  the buffer growth, keep no body bytes, change CR removal, accept lowercase
  `h` in the protocol marker, add `-` to the query alphabet, use AND instead
  of XOR in key comparison.
- Shell and popup helpers: corrupt the POSIX escape byte and its decoder
  independently; return the wrong special environment key offset; omit
  environment order restoration; serialize invalid become records; allow a
  hyphen in shell identifiers, escape every tmux semicolon, and compute pane
  percentages with divisor ten.

On AArch64, Rust 1.101 optimized assembly probes of the old and shared bodies
counted 115 instructions for each quote implementation and 78/76 for raw tmux
escaping. The equal-length key loop still has eight instructions per byte and
no content-dependent branch; the complete probes have 22/23 static instructions.
Full verification reports 665 checked items with no errors. The four ignored
`kernel_ir` tests pass, as do 373 core tests and 90 util tests plus one util
doctest. Ordinary tests include edge values, independent grammar comparisons
and byte round trips; no upstream assertion was removed. The Go reference and
the port also agreed on exit status, stdout and diagnostic presence for 169 CLI
inputs covering nth, sizes, borders, preview windows, bindings and query text.

## Remaining verification boundaries

- `options.rs`, `options/validation.rs`: defaults and option finalization are
  not a verified aggregate transition. They combine Unicode/grapheme width,
  runtime theme and feature selection, and mutable keymap reordering. A stable
  partition theorem for preview actions around `wait` still needs a view of
  the actual `Action` records and a specification for the slice rotation. The
  floating-point equality predicates are not an equivalence relation for
  arbitrary `SizeSpec` (for example, with a NaN size).
- `options/arguments.rs`, `options/parsers.rs`: CLI argument precedence and
  compound option application still mutate `Options` across I/O, map, Unicode
  and string adapters. Color and delimiter regular expressions and the
  placeholder template mapping are not proved. Integer duration digit
  framing and whole components are shared; fractional duration arithmetic,
  decimal float conversion and final binary64 results are not modeled by
  the integer verifier. Margin values pass through those same float adapters.
  Preview token grammars are verified, not the whole mutation of nested
  `PreviewOpts` or its error precedence.
- `actions.rs`: the binding/key lookup tables and action name regex adapter
  are not verified. The byte partition and delimiter bounds do not prove
  `String::replace` mask formation or `HashMap` update semantics. A theorem
  requiring arbitrary nested balancing would contradict the reference.
- `pattern.rs` (term parsing): Unicode normalization and simple-lowercase
  equivalence, and the connection between the OR transition and the full
  `Vec<TermSet>` contents, remain outside the contracts. The production loop
  still folds graphemes/runes into allocating term builders through external
  Unicode tables. The byte cuts, payload projections and group transitions
  establish the syntax but not Unicode semantic equivalence end-to-end.
- `server.rs`: socket reads, CRLF token scheduling and channel delivery are
  unmodeled. Unicode header trim/name conversion and the semantic updates of
  query parameters/headers lack a shared UTF-8/state view. The constant-work
  observation is limited to the inspected key loop, not an all-target timing
  theorem.
- `history.rs`: the exact drain index is verified, but the file-backed state
  transition and `HashMap` overrides are not. Moving the drain into a shared
  body failed because Verus has no spec for `Vec::drain` or its `Drain` result;
  in particular the suffix is established when the iterator is dropped.
  Replacing the drain with per-element moves would sacrifice its bulk copy.
- `shellwords.rs`, `util_unix.rs`: outside the canonical POSIX case, the
  scanners combine quote state, UTF-8/rune offsets, optional environment
  substitution and (in core) optional subprocess execution. The interface
  does not model those callback effects. Path canonicalization and lookup
  work through `Component`, platform metadata and executable checks. No Fish
  or Nushell decoder theorem is claimed; they are different shell grammars.
- `tmux.rs`, `zellij.rs`, `proxy.rs`: shell quoting, tmux escaping, export
  identifier validation and become framing are covered. Command construction,
  pane placement/zoom decisions and forwarding still compose foreign
  command output and filesystem/OS state. There is no spec for the native
  applications' interpretation of arguments or the popup script as a whole.
- `functions.rs`: creation, writing, flushing, removal and retry semantics are
  filesystem contracts. The record-write loop is not connected to a verified
  stream model: the actual `Write` calls can fail mid-record and production
  returns the OS error without a trace of committed bytes.
