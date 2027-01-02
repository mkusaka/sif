# View state, records, and status output

The executable bodies in [`view_bodies.rs`](../crates/sif-core/src/view_bodies.rs)
are called by `ansi`, `filter`, `printer`, `tokenizer`, and the terminal view.
[`lemmas_pview.rs`](lemmas_pview.rs) contains specifications and proof code.

## Findings

- **ANSI offsets are not always bounded by the rune count of the final bytes.**
  `C3 ESC [ 3 1 m A9 LF` produces `é\n`. The two halves of `é` were counted
  separately before joining. A foreground span is `[1, 2)` and a continuation
  starts at `[3, 3)` even though the returned bytes decode to two scalars. Go's
  `extractColor` also counts the fragments separately; both binaries output
  `C3 A9 LF` in filter mode. The regression test preserves this behavior. The
  theorem bounds offsets by the fragment count, and by the output rune count
  when the copied fragments and tail are individually valid UTF-8.
- **Left trimming does not always choose the longest suffix that fits.**
  With tabstop 4, `界界\t` and budget 4, the queued algorithm shared with Go
  drops both wide glyphs. `界\t` would also fit. The verified drain chooses
  the minimum drop for its *charged* widths, not for a fresh tab expansion.
- A jump now checks `offset + label < count`, not just `label < count`.
  This makes a stale viewport reject a label that would leave the cursor
  outside the result. A full-page-clamped viewport produces the same target.
  Cursor and page arithmetic use wide intermediates to avoid a Rust `i32`
  overflow before clamping; the regular Go-visible behavior is unchanged.
- The pinned Go source has no transpose action. No new key binding was added.

## Contracts

| Production path | Verified property |
| --- | --- |
| `list_set`, `list_move`, `list_position`, `list_page_steps`, `list_jump` | Clamp the signed target; cycle only when moving outward from the relevant boundary; apply layout reversal to the step, not the result index. One-based and end-relative positions work at both `i64` extremes. Jump accepts only an in-bounds viewport-relative row. |
| `wrapped_page_edge`, `wrapped_page_move` | Sum measured heights until the first budget crossing or the end of the list; in reverse, advance the edge past an item that only partly fits. Page motion calls the real verified viewport clamp, moves only in the requested direction, accepts the first legal step, and does not take more than a page of steps. An invalid input cursor with zero usable rows still produces an in-range cursor; directional progress is not claimed from that invalid starting cursor. |
| `query_insert`, `query_delete`, `query_cut`, `query_kill_line`, `query_yank`, `query_put` | Insertion or deletion changes exactly the requested scalar interval. Untouched prefix and suffix stay byte-for-byte at the scalar level. Killing a range remembers exactly that range, and killing an empty tail preserves the previous yank. Returned cursors are valid. |
| `buffer_record`, `buffer_runes`, `print_record`, `print_rune_record`, `flush_buffer` | Concatenate the real blocks sent to the writer with pending bytes: a print adds exactly the record followed by the separator (using canonical UTF-8 for runes), and a flush moves everything pending to the writer and leaves nothing pending. This is a theorem about bytes offered to the writer, not recovery from a failed I/O write. |
| `write_json_string`, `write_json_atom`, `json_hex` | Keep the existing output prefix and append a quoted JSON string. Each atom is a permitted literal, short escape or BMP hex escape; the grammar consumes it deterministically and decodes it to the original scalar. The normal tests also check Go's extra escapes for HTML-sensitive characters and U+2028/U+2029. |
| `field_parts`, `append_tokens`, `append_transformed` | Select the inclusive resolved ordinals in original order, retaining requested repeats and empty ranges, and preserve the transform's prefix-index policy. The two append loops implement the flattening of the same selected field sequences used by `transform`. |
| `dispatch_records` | Visit one record per delimiter, excluding the delimiter itself. Consecutive delimiters yield empty records; an unterminated suffix is not emitted by this block reader. |
| `new_run_mask`, `run_removed`, `run_position`, `run_next`, `run_order`, `run_remove`, `run_length_eligible` | The contiguous selected prefix is a finite set of live ordinals, with exact cardinality. IDs are unique modulo 2³² and order is the initial order plus the ordinal. Remove one bit without editing other memberships. Enumeration yields the least remaining live ordinal, never skipping one. |
| `selection_insert`, `selection_remove`, `selection_toggle`, `materialize_selection` | The represented map is the disjoint union of live run items and singles. Preserve all unrelated memberships and their order values. Toggling removes or inserts exactly one key, or is a no-op when at capacity; accepted toggles advance the version once. Materialization copies exactly the live `(item, order)` pairs into singles and preserves existing singles. |
| `sgr_reset`, `sgr_color`, `sgr_step`, `sgr_style` | SGR folding implements the style transitions: per-channel reset and assignment, normal/bright colors, palette and RGB modes, underline styles, attribute set and clear, and reset when a sequence is empty or has no valid component. An unfinished extended component resets just its target. Colon underline consumes exactly one additional component. |
| `ansi_take`, `ansi_strip`, `ansi_close`, `ansi_open` | A trace partitions the consumed input into copied fragments and scanner frames. Only frames are removed, except LF, which is copied. Spans are ordered and nonoverlapping, allowing zero-width markers; the offset bound uses the decoded fragment lengths (see findings). The extraction workspace can hold an earlier record: success publishes only the current record, an untouched input borrows its bytes, and cancellation leaves both scratch vectors empty. |
| `preview_page`, `preview_header`, `preview_wrap_rows` | A page takes the longest measured prefix that fits, stops after at most one traversal when cycling, and requests at least one line even for empty or clipped bodies. A header requires strictly fewer rows than the window. The wrapping loop counts the first overflowing grapheme of each successive width budget, including the smaller continuation budget and an oversized glyph. |
| `preview_axis`, `section_axis`, `inline_slot` | For the real horizontal list/preview and secondary-pane splits, the half-open sibling bands are adjacent and fit in `[parent,end)` **iff** `parent <= origin`, `preview_size <= allocation + sticky`, and `origin + allocation + sticky <= end`. `sticky` is one only for the right scrollbar overhang. Orthogonal placement is unchanged. A section's raw content is inside its border axis **iff** the cap is nonnegative and both insets fit together. An active inline slot consumes exactly its rows and one adjacent divider; a zero-height slot consumes nothing. These compose across shared axes, before renderer clipping. |
| `trim_ascii_left`, `trim_right_prefix`, `trim_drain` | For printable ASCII, keep exactly the maximal fitting suffix. Right trim returns exactly the prefix ending at the first overflow index from the width kernel. The queue drain removes a shortest prefix attaining the charged budget, or drains everything, and advances by the exact sum of removed scalar counts. The ellipsis path uses the shared width-prefix scan before appending or prepending it. |

## Call sites and trust boundaries

- `State` converts the merger length to `i32`. This assumes at most `i32::MAX`
  visible results; there is no checked conversion at publication. Geometry
  uses nonnegative screen row counts; the wrapped list proof assumes the
  existing 65,536-row bound and a gap in `0..=16383`. The upper gap bound is
  enforced by decorations, but a negative attached `--gap` still reaches the
  wrapped path (as before); that pathological case is outside the proof.
  `CachedLineCounts` has the same measurement contract as in [terminal](terminal.md).
- Query cursors are scalar indices into the current buffer. Insertion starts
  at an existing boundary (including the end); cuts use the two endpoints
  of the current query, or the existing regex word-bound kernels. Growth
  must be representable in `usize`. The allocations themselves are outside
  the proofs. Character, yank, and `put` storage cannot already have lengths
  near `usize::MAX` without exceeding Rust allocation limits.
- `char::encode_utf8` has one new `assume_specification`: a sufficiently large
  mutable buffer gets the canonical UTF-8 prefix, the rest stays unchanged,
  and the returned mutable string refers to the prefix. The ordinary printer
  tests exercise all four encoding widths. `print_runes` reserves enough
  room for four bytes per rune plus the separator and the pending prefix;
  the sum must fit `usize`. The `BlockWriter` adapter offers the exact block
  to `write_all`; it does not promise that a failing I/O operation delivered it.
- `FieldBytes` observes `Chars::to_bytes`. Single-field transforms either
  reuse the same `Chars` or rebuild it from the concatenated bytes; `to_bytes`
  preserves those bytes including malformed UTF-8. Token slices contain
  nonzero-sized elements, so their count fits `i64`. `--with-nth` clears its
  reused token and output buffers before the verified split and append bodies.
  Field decoding drops raw malformed bytes only in the transform adapter; it
  retains the already decoded per-byte replacement runes. A byte regex that
  splits a valid scalar still follows the prior whole-record validity rule.
  The block reader passes
  the strictly increasing in-bounds offsets from `memchr_iter`; `RecordOutput`
  passes these exact ranges to the arena/item builder. The memchr adapter is
  not a new trusted Verus declaration.
- A run is installed only on an empty selection and from `contiguous_pass_order`,
  with the requested length bounded by the merger. Its source adapter owns
  exactly the snapshot item at the requested slot. Later singles only take
  absent indices; `restore` materializes before replacing. All bit removals
  use either a successful run lookup or a live slot in the retain scan.
  Selection versions and run ends must fit `i64`; the combined map length
  must fit `usize`. On supported 64-bit platforms the 32-bit item IDs bound
  that combined length. `HashMap` uses vstd's standard well-formedness model.
- ANSI offsets are `i32`; the extraction proof covers input up to `i32::MAX`
  bytes. `OscSearch` retains the original `memchr2` scanner adapter. The
  observer counts one scalar per valid rune and one per invalid byte, passes
  exact fragments to the callback, and only emits a full-background marker
  for LF. The builder borrows unchanged input (or its arena view); otherwise
  it copies or decodes the stripped bytes before reusing the byte workspace.
  It drains the spans into the item's `Arc`, retaining the scratch capacity.
  Buffer allocation and `Arc` ownership are outside the proof. Style flags
  are checked against the production `Attr` constants.
- Preview uses signed geometry bounded by `i32`, starts within one slot of
  the body, moves by ±1, and supplies a nonnegative row budget. The heights
  adapter projects the corresponding real preview lines. Wrapped cluster
  widths, indent and wrap-sign width are nonnegative, and the image rows
  plus one row per cluster must fit `i32`. Image and grapheme measurement
  remain outside these contracts.
- Section inputs supply fixed border insets and a representable origin plus
  extent. `preview_axis` accepts an oversized split when its arithmetic
  fits, but does not certify that such windows fit. Preview branches feed
  the allocation chosen by the existing size clamp, with the scrollbar
  allowance supplied only when the outer-border policy grants it. Inline
  placement is over at most three slots with heights from `inline_rows`.
- `trim_right_prefix` gets a scalar index from `runes_width_with` at the
  first overflowing grapheme. The left path supplies a nonnegative ellipsis
  width and nonnegative cluster charges, with a positive configured tabstop.
  Draining must be representable even after all queued charges are subtracted;
  the queue's scalar lengths count distinct clusters of the original query.

## Checks

53 shared bodies were mutated in a scratch copy; every mutated body failed
Verus. The mutations changed clamp success, wrap target, ordinal origin, half
page size, jump offset, insertion cursor, delete index, cut destination,
kill-line split, yank destination, record/rune separators (at both layers),
flush clearing, hex digit, short escape, closing quote, field start, token
append, requested field subset, page/header fit equality, continuation row
count, initial run length, bitmap polarity/direction/iteration, run order,
removal bit, inserted order, removed slot, minimum run size, toggle version,
materialized order, SGR reset/channel/RGB shift/empty handling, span endpoints,
retained LF/tail, ASCII budget/right endpoint/queue charge, preview seam,
section inset, inline divider, wrapped edge/first step, inserted rune, and
record advancement. The reusable extraction body also fails verification if
it omits the final copied tail or leaves partial scratch data on cancellation.
The ordinary record tests compare scratch reuse against the old fresh-buffer
loop, including match positions, rank points, and ANSI carry.

ARM64 Rust 1.101 `-O` spot checks, counting instructions in standalone wrappers
around the actual bodies: buffered record 45→45, buffered runes 116→116,
ASCII trim 6→6, queue drain 25→25, run lookup 21→21, next live run entry 21→19,
preview width loop 17→17, and cursor step 18→20 with wide intermediates. The
SGR wrapper retains the same numeric lexer loop; the full static instruction
count is 290→320, after restoring reference-based color updates and parsing
underline subcodes only in their branch (the first proved form was 437).
These are code-shape checks, not wall-clock measurements. All four `kernel_ir`
checks passed under Rust 1.101. No existing Go-port assertion was weakened.

## Remaining boundaries by file

- `ansi.rs`: OSC payload acceptance and URL/Arc identity, non-SGR style
  transitions, serialization, and the actual callback's side effects remain
  adapters. The scanner's escape relation permits more than one abstract
  witness for some ESC prefixes; no independent uniqueness or UTF-8 boundary
  proof for all `ansi_span` witnesses is supplied.
- `item.rs`, `filter.rs`: accept-template closures, arena ownership, mutable
  `Chars` whitespace caches, and the builder's cross-record ANSI carry are
  not modeled; the record partition, extraction, and output are checked.
  Filter scheduling, regex and stream I/O are outside Verus.
- `tokenizer.rs`: regex/UTF-8 origin mapping, empty-literal splitting, range
  parsing, `Chars::to_bytes`, and the `Arc<Chars>` reuse/rebuild in `transform`
  are outside the append theorem.
- `selection.rs`, `actions_list.rs`, `list.rs`: the bulk prefix and single
  operations are verified; the ranked-result bulk fallback's two phase
  `HashSet` and version accounting, retain callback, raw match-navigation
  loops, order-sort of the residual `HashMap` values, and `Arc` snapshot
  identity have no end-to-end invariant. The renderer's measured rows may
  differ from physical rows; the paging theorem is about actual measurement.
- `status.rs`, `printer.rs`: object serialization, lock projection, I/O and
  channel delivery are unchecked; the JSON string and successful block
  stream accounting are covered.
- `layout.rs`, `preview.rs`: `Next` relocates the preview after splitting;
  there is no whole-frame proof of that relocation, header/input/footer
  ordering, join-border glyph ownership or tiny-window clipping. Background
  draws and frames intentionally overlap their contents. The integer
  sibling-band theorem is not a no-overlap claim about all renderer calls.
- `preview_render.rs`, `actions_preview.rs`: image classification and sizes,
  word wrapping, header filtering by image content, pane updates and the
  outer stream of sublines are outside the row loops. The inner proof uses
  the grapheme-width stream, not a proof of the grapheme engine.
- `render.rs`: the Unicode left-trim lookahead that rewrites the pending
  `VecDeque` weights around a tab still uses its mutable ring iterator, which
  has no vstd iteration contract. The drain and scalar counts of what it
  removes are checked, but the whole lookahead is not. The full clipped and
  frozen-field renderer still owns grapheme geometry and highlight shifts.
- `actions_input.rs`: regex word matching, input events and history do not
  have a whole-state invariant. Individual query edits are checked.
- `actions_change.rs`, `actions_exec.rs`, `actions_misc.rs`: option/label and
  live binding changes, command execution, mouse and resize effects still
  depend on mutable terminal state, subprocesses or external parsers. No
  rectangle-state invariant for mouse hit-testing or drag is supplied.
