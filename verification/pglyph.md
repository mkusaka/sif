# Glyphs, character classes, and light-terminal events

`crates/sif-util/src/glyph_bodies.rs`, `crates/sif-algo/src/class_bodies.rs`, and
`crates/sif-tui/src/event_bodies.rs` are the executable bodies, not models.
`lemmas_pglyph.rs` contains their specs. No assumptions about library functions
were added; the proofs reuse the existing UTF-8, byte conversion, slice and
iterator contracts.

| Production path | Checked by Verus |
| --- | --- |
| `ascii_prefix` | Exactly the maximal ASCII prefix. Each SWAR high bit corresponds to its input byte, and the first set bit picks the first non-ASCII lane. The scalar tail completes the same predicate. |
| `decode_runes`, `append_widened` | The result is the Go decode of the entire input, including one U+FFFD per malformed byte. The ASCII block appends the exact byte-to-char widenings in order. The flags still give the existence of a bitmap hit and of a malformed start: an earlier hit or a zero bitmap region makes another lookup unnecessary, and a one-byte step from a non-ASCII start is always malformed. A well-formed U+FFFD does not set the flag. |
| `runes_are_ascii` | The reduction and its scalar tail accept exactly slices in which every scalar fits ASCII. This preserves the byte representation when selecting a field from an otherwise decoded record. |
| `view_get`, `view_len`, `widen_runes`, `prefix_slice`, `decoded_byte_prefix`, `prepend_runes`, `prepend_bytes` | Index and length use the same mathematical rune sequence. Widening preserves that sequence. A byte prefix at a decoded offset represents exactly the requested rune prefix, including on malformed input. A valid UTF-8 prefix prepended to arbitrary bytes contributes exactly its own runes and cannot change the decoding of the old bytes. The raw and cached-rune branches use these kernels. |
| `resize_scratch` | Both typed workspaces obey the strict-fit budgeting rule; a rejected index request leaves the full budget to the rune request. Live prefixes survive resize and all newly exposed entries are zero. This is a logical element budget, not a claim about the allocator's physical capacity. |
| `classify`, `initial_state`, `next_state`, `cluster_start`, `cluster_push`, `byte_cluster_tail`, `rune_cluster_tail`, `byte_cluster` | Packed table lookup gives the specified width and grapheme property, including Hangul arithmetic and ambiguous-width selection. Transition rules distinguish CRLF from other controls, pair adjacent regional indicators, and retain the special pictographic state. The two tails consume exactly the maximal joining prefix. On the Go-decoded scalar sequence they agree on the width and lookahead state, and cutting the bytes partitions that scalar sequence. Positive consumption and exact suffix preservation imply that repeating the scan covers every scalar once, even on malformed input. |
| `sum_cluster_widths`, `newline_cells`, `byte_width_limit`, `rune_width_limit` | The result is the ordered sum of actual cluster widths, including the separate CR/LF policy. The ASCII shortcut implements the same sum. The width-limit loops stop at the first rejected cluster, report the accepted prefix, and include the rejected cluster in the overflow width. These real loops call the checked cluster builders directly; no caller-provided partition or width callback is needed. |
| `build_scalar_class`, `build_block_class`, `build_block_has_case` | The const builders sweep sorted, disjoint ranges. Each scalar entry is the exact category (including holes); each non-mixed block gives that answer for every scalar in it. A block marked as having no case cannot intersect any case range. |
| `simple_lowercase`, `category`, `simple_case`, `scorer_class` | The cached Unicode lookups give the same answers as `search_category` and `search_case`. A range hit uses its stride/parity/delta as applicable and case results are valid Unicode scalars; a hole leaves case unchanged. The scorer uses the ASCII table or the shared cached category lookup, with Unicode whitespace and nonword fallbacks. |
| `new_scheme`, `ascii_classes`, `class_bonuses`, `normalize_all`, `rune_fuzzy_index` | Scheme names choose the specified delimiters, initial class and weights; every ASCII entry obeys the class rule and every pair obeys the transition score rule. Normalization preserves the length and applies the page rule at every position. The rune-search adapter discharges both first/last finder contracts; its scope contains every feasible embedding of a nonempty pattern. |
| `ordinary_key`, `escape_key`, `escape_frame`, `numeric_key`, `nav`, `meta_modifier`, `string_reply`, `paste_reply` | A nonempty frame consumes at least one byte and no more than its length, including an extra ESC prefix. Ordinary control/UTF-8 and Alt scalar fallbacks agree with the decoder. The CSI/SS3 short keys and function keys use their tabulated entries; numeric keys satisfy the navigation/editing/function/paste mapping exactly, or reject malformed CSI frames. The framing proof now excludes any earlier final, including rxvt `$`. Frame replacement ends at a CSI terminator. OSC/DCS/APC reply recognition and bracketed-paste reply grammar are byte predicates. |
| `mouse_buttons`, `click_update`, `parse_rgb`, `sgr_color`, `continuation_columns`, `fits_cluster`, `wrap_push`, `next_fill_row` | Mouse button bits specify wheel direction and modifiers. A double click requires recent identical saved positions on a release/drag and clears the pair. Hex pairs use exact radix-16 semantics, including signs and a zero component on error. SGR uses exact RGB byte extraction or the specified palette code. Wrapping flushes exactly when the next cluster would overflow and resets to the continuation width; fill advances only to an available row. |

## Findings and checks at the boundary

- **Cluster widths are not bounded by two.** The real table assigns three and four
  cells to U+2E3A and U+2E3B. Joining U+0903 spacing marks repeatedly can make one
  cluster wider still. The width spec is an exact fold, including selectors and
  suppressed additions for Hangul L and regional indicators; it does not cap
  the result. Explicit wrapping of `i32` sums preserves optimized Rust behavior
  and removes debug-only overflow traps in the extracted width loops. It does
  not give `i32` the range of Go's 64-bit `int`.
- Width-table searches require the same packed-table invariants checked by
  Rust constant evaluation: ordered run starts, first start 128, valid
  property IDs and legal cell codes. Class/case range ordering and all case
  targets of the actual tables are checked in constant evaluation. The Unicode
  adapters pass the same ranges used to initialize their const-built caches;
  Verus checks the builders and consumers against the same cache predicates.
  Both category caches still use one byte per entry, checked at compile time.
  The two
  normalization page arrays' existing const checks supply their dimensions,
  indices and zero sentinel. Unicode table generation is not axiomatized.
- The byte cluster adapter checks nonemptiness; the scalar/byte limit loops
  discharge it themselves and pass `1` or `2` for ambiguous width. For each tab
  actually reached, the tab-expanding APIs still require a positive tabstop
  and a nonnegative representable accumulated width plus prefix (the CLI
  rejects zero/negative tab stops). The truncators do not expand tabs and
  require neither condition. These public width APIs do not sanitize arbitrary
  geometry arguments. For example `strings_width("a\t", i32::MAX, 8,
  i32::MAX)` reaches a tab after the accumulated offset has exceeded the
  `i32` bound; the Rust API's old debug build can panic there while Go's
  64-bit arithmetic can represent it. Positive `--tabstop` is not by itself
  a guarantee that arbitrary width sums fit; end-to-end widening would change
  the existing `i32` width API.
- `Chars` projects temporary `RuneView`s: owned and arena-backed ASCII share
  the widening abstraction; decoded and malformed storage borrow the rune
  cache. Arena extents, `get`/`slice_right` indices, and trim/copy bounds
  retain their prior API requirements. The malformed slice branch receives
  the old bytes and an end bounded by the paired rune cache; decode and the
  prepend/prefix kernels establish the sequence relation. The fold bitmap
  starts above ASCII and ends below `u32::MAX`. Const evaluation checks the
  bitmap base alignment and all zero bytes covering `[U+3000, U+A000)` in
  the actual table passed to the decoder. Two allocated slices have a
  combined length no greater than `usize::MAX`. Vec/Box allocation failure,
  Arc ownership and atomic cache freshness are outside the Verus model.
- `esc_sequence` starts on ESC after `get_char` dispatches. A successful tty
  read supplies a byte; mouse reply queries can extend but not shrink the
  pending input buffer. The mouse adapter changes size only to a verified
  `mouse_frame` length and the retry path clips to the already buffered bytes.
  Time, offset-query effects, and the moving buffer/absolute cursor are not in
  the pure decoder theorem. The RGB parser runs after the public length check;
  the preceding `#` is still the caller's convention, not a required byte.
  SGR receives only primary codes 38, 48 and 58. Window geometry and column
  arithmetic must still fit `i32`; these helpers do not clamp arbitrary
  caller-supplied geometry or replace the existing tab calculation.

## Falsification and code generation

The field and decode follow-up rejected dropping an ASCII reduction lane,
excluding a foldable block from the bitmap lookup, and dropping the malformed
flag update. Separate mutations of the rune splitter rejected the wrong AWK
whitespace, a repeated mask lane, the wrong in-chunk offset, inverted
whitespace skipping, and omission of the final literal field. There are no
new trusted declarations. The decoder's test oracle is the previous scalar
loop; it compares exact scalars and both flags over short byte strings and
boundary cases. See [the instruction counts](../docs/performance.md#decoded-fields-and-record-building).

Temporary mutations rejected by Verus (all reverted): change the first ASCII
lane or invert the lowercase stride guard; start a regional indicator in the
wrong state, join CRLF into `Cr`, change the ASCII or selector width, corrupt
the initial cluster width, omit the state update, zero a completed tail width,
advance zero scalars, split CRLF after one byte, count it as one column, or skip
a cluster's addition; omit ASCII widening, misdetect a valid U+FFFD, fill
new scratch runes with the wrong value, change view length/index or widening,
return the empty prefix, ignore the decoded byte offset, omit either suffix
in prepend, or reject an exactly fitting byte/scalar width; swap ASCII case
classes, transpose the bonus table, invert category parity, change case-pair
parity or bypass normalization; misdecode a hex digit or minus sign, swap RGB
lanes, report a stale double click, allow zero continuation width, reject an
exact fit, change zero byte fallback, change a Meta modifier, ignore the
navigation modifier, replace F12, reject SS3, shorten the paste reply, change
the OSC separator, misclassify DEL or F4, or advance past a CSI terminator.
Also rejected: the wrong starting class for `path`, misclassifying Unicode
whitespace, swapping the rune-search directions, retaining the prefix column
on a wrap, allowing a fill to move beyond the last row, reading the wrong
mouse modifier bit, and no longer treating rxvt `$` as a final.

Unicode cache mutations rejected by Verus: skip a range at its inclusive end,
flip the scalar builder's parity, cache a mixed class block as empty,
invert the case-block flag, return no class on a scalar-cache
hit, or replace an uncased scalar with NUL. The ordinary cached-vs-range test
still checks every Unicode scalar for category, lowercase, and uppercase.

On AArch64 with Rust 1.101.0, an optimized `category` probe returning the
category discriminant (255 for no class) went from 27 to 18 static instructions
in the lookup dispatch, excluding range search. The scalar path went from 22
to 9 executed instructions and the cached BMP block path from 23 to 14. The
scalar entry is returned directly; the block path tests the mixed sentinel
before tail-calling the search. Neither cache path needs a bounds-panic call.
The optimized `classes_of` profile passes with a 2% combined budget for
`search_category`, `unicode_category`, and `interval_entry` on mixed and CJK
workloads. The cache change passed 826 Verus obligations, 609 ordinary workspace
checks, five IR tests, four optimized profile tests, pinned Clippy, and 384
Go-filter comparisons with 2,600 input records.

AArch64 release assembly probes with Rust 1.101.0, before/after (static
instructions in the named probe, excluding out-of-line callees): decoding
574 → 525, scalar width with limit 278 → 187, byte width with limit 270 → 257,
raw width sum 312 → 266, CR/LF width sum 347 → 316, and byte truncation
264 → 61. The out-of-line cluster scanner grew from 95 to 124 instructions;
it still has the ASCII early exit, and additional bounds failures are cold
paths. Decode removes the `Utf8Chunks` validation pass but the vectorized
widening now follows a `Vec::resize` zero fill. These are code-generation
checks, not a claim that every input is faster. The dedicated IR checks
include both ASCII prefix and rune count, without calls or panic paths.

Earlier glyph and event checks: 669 Verus obligations; 101 util, 66 algo and 60 TUI ordinary
tests; five separately enabled IR tests; and pinned Clippy with `-D warnings`.
All 84 Go-filter comparisons passed across the three schemes and both matchers,
using case/normalization queries, mixed Unicode text, and malformed UTF-8.

## Remaining boundaries

- The separate narrow-width transition table in `Chars::width_overflow` feeds
  the generic wrapping kernel. The prefix driver is proved, but this second
  classifier and its lookahead cannot yet instantiate the shared partition
  theorem: there is no proved correspondence between its sparse ranges and
  packed table, or between its numeric state IDs and `State`. `repeat_to_fill`
  still uses an iterator and `String::repeat` allocation, and `truncate_with`
  still materializes the selected prefix by an ordinary scalar iterator.
- `Text`, `ByteSpan`, `ByteSlice`, `TextArena`, and the existing `Cow`, `Box`,
  `Arc` and atomic storage adapters are not represented as one verified owned
  type. The proofs compose their pure slice/sequence operations, not arena
  lifetime/ownership or allocator capacity, metadata races, formatter output,
  or external arguments to indexing. `Chars::new`, `set_text`, the cache-copy
  and detach operations, the `to_bytes`/`to_str` ownership/encoding adapters,
  and the fold-hint scan used when adopting a rune box remain outside Verus.
- `index_byte_two`, `last_index_byte_two`, `try_skip` and its reverse still
  delegate to memchr's SIMD search; the standalone harness does not link it.
  Full `Chars`-based matcher adapters (`ascii_fuzzy_index`, scratch allocation,
  Unicode fold dispatch, direct bonus-table reads, and the `Query` callbacks)
  remain dependent on their reviewed projection/lookup contracts. The rune
  finder path and scheme construction now discharge their own contracts.
- `LightInput` still owns asynchronous reads, timeouts, reply matching,
  scrolling and absolute cursor updates. Mouse timing is provided as
  `recent`; offset I/O and event construction remain in the adapter. `wrap_line_internal` and `fill_text` still iterate over grapheme
  slices and construct buffers or issue terminal writes; the pure state
  transitions are checked, but there is not yet an end-to-end theorem for
  tab expansion and rendering. Theme composition, formatting of SGR and key
  names, the graphic-table edition, stdout/terminal operations, concurrency,
  and floating-point/OS-backed utilities retain their pre-existing boundaries.
