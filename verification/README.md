# Verified kernels

Run `verus --crate-type lib verification/main.rs` from the repository root with
Verus `0.2026.12.27.fb52791` and its Rust toolchain (`1.100.1`). The verification
workflow pins and checks the release archive. See [testing](../docs/testing.md).

The executable blocks in `crates/*/src/*_bodies.rs` and
`crates/sif-core/src/ranked_item.rs` are compiled by Cargo and read directly by
Verus. The ordinary Rust macros strip contracts, ghost arguments, loop
invariants, and proof blocks. There is no Verus build dependency on these
crates. `lemmas_*.rs` hold specifications and lemmas, never a second
implementation.

Write a proof the way you would write a test: move the real loop into a shared
body, state the property its caller relies on, and check that breaking the body
makes Verus fail. Each area has its contracts, the conditions on callers that
Verus does not check, and what is still unproved:

| Area | Covers |
| --- | --- |
| [V2 matcher](matrix.md) | scope, matrix fill, traceback, one- and two-rune paths |
| [V1, exact and aligned matching](scans.md) | subsequence scans, scoring, substring, prefix, suffix, equality |
| [Ordering](ordering.md) | radix sort, merging, snapshots, chunk scan, prefilter, rank points |
| [Text](text.md) | UTF-8, whitespace, wrapping, width prefixes, versions, Unicode tables |
| [Glyphs, classes, and events](pglyph.md) | graphemes, Chars views and edits, Unicode mappings, scoring schemes, terminal keys and colors |
| [Terminal](terminal.md) | scrolling, layout, tokens, ANSI, colors, input framing |
| [Options and quoting](popts.md) | ranges, numeric and preview grammars, query and binding splits, HTTP, history, shell quoting, environment selection |
| [View state and output](pview.md) | selection, cursor and query edits, preview paging, ANSI extraction, fields, printer, JSON |

No contract is assumed for code in this repository. Eight standard library
functions without a vstd contract are specified with `assume_specification`:
`slice::as_chunks`, `char::from_u32`, `char::encode_utf8`, `slice::to_vec`, `String::with_capacity`,
`vec::IntoIter::as_slice`, `hint::black_box`, and `i64::saturating_mul`.
Callbacks (byte search, heap, character access, environment storage,
rendering measurements, writers) are
interface requirements that the adapters must meet; they are reviewed and
tested, not proved.

## Scalar kernels

| Kernel | Checked by Verus |
| --- | --- |
| `continuation_bits` | On every `u64`, each byte's high result bit is set exactly for `10xxxxxx`, and every other result bit is zero. Thus an ASCII word contributes no continuation bits. |
| `trimmed_len` | Subtractions are safe when trailing whitespace is within bounds and the two runs do not overlap unless the text is all whitespace. All whitespace yields zero; otherwise the result plus both trim runs equals the original length. |
| `trim_right_end` | The slice endpoint is within the text, excludes trailing whitespace where allowed, and never cuts before the requested minimum. |
| `index_at` | For an in-bounds index, forward is identity and backward reflects it within the same range without underflow. |
| `reversed_span` | Reversing a valid half-open span preserves its length, maps both endpoints, and stays within the original bounds. |
| `slab_lengths` | For every capacity and request, the two lengths fit together; each uses Go's strict-fit rule and a rejected index request consumes nothing. |
| `score_split` | A score slice is split only when the requested length strictly fits the remaining capacity, and at exactly the requested index. |
| `gap`, `first_match_score`, `first_row` | Starting a gap costs three points and continuing it costs one. Row one doubles the match bonus, floors gap scores at zero, and carries a consecutive length of one only for a hit. |
| `score_cell` | Under the row invariant, no `i16` operation overflows. Non-matches and gap winners have zero consecutive length. A hit compares the boosted match with the gap, takes the match on ties, and extends or resets the consecutive chunk as appropriate. Scores stay nonnegative and the cell re-establishes the invariant. |
| `matrix_index` | An in-bounds coordinate maps into its row interval in the flat matrix. The `matrix_slots_distinct` lemma proves pairwise distinctness, using the mathematical offset specified by the executable kernel. |
| `raw_span_end`, `shared_trim_end` | A shared raw span can encode every end offset strictly below the owned-record sentinel without truncating it. Trimming a shared ASCII span keeps its start and gives exactly the requested length without growing the view. |
| Integer `constrain` | The result is in bounds for ordered limits, preserves inputs inside them, and returns the minimum for reversed limits. |
| `tab_width`, `repeat_division` | The tab advances 1 through `tabstop` columns to the next stop. The repeat quotient and signed remainder reconstruct the limit, with remainder magnitude below the pattern width magnitude, including for extreme `i32` inputs. |
| `lowercase_range`, `width_run` | Binary search returns the unique containing range in a disjoint lowercase table, or `None` in a hole; packed width runs cover from each start up to the next start, with no upper bound on the final run. |
| `mouse_sub`, `modifier` | Mouse/terminal coordinate subtraction is exact when representable and wraps by one 32-bit period otherwise. The CSI modifier digits (including the `9` alias) map to valid indices of the eight-entry navigation table. |
| `window_contains`, `clear_columns` | Containment is half-open even for empty windows. Clearing emits a nonnegative count that fills from the cursor to the right edge, or zero if already at or past that edge. |
| `score_as_u16` | The original score is retained if representable and clamped to the corresponding endpoint otherwise. |
| `pack_rank` | Each 16-bit lane recovers its original point. The key-order lemma gives equality iff all four points are equal, and unsigned key order iff the points are lexicographically ordered from lane 3 to lane 0. |
| `radix_bucket`, `radix_count`, `radix_pass` | The histogram counts exactly the ranks with each digit, without overflow or out-of-bounds indexing. A uniform digit leaves the destination untouched; otherwise the pass moves each real `RankedItem` to its stable destination. The position-map lemmas establish a bijection of slots, unsigned digit order, and original order within each digit. |
| `explicit_ordinal`, `field_bounds` | One-based ordinals count negative positions from the end without overflow, including the extremes of `i64`. Among existing tokens, the slice selects exactly the positions in the resolved inclusive interval. A nonempty slice is in bounds; the prefix index follows the left bound, except that an out-of-range singleton uses the first token's prefix if there is one. |
| `reverse_index`, `pass_location` | Reflection preserves the index range and is its own inverse. The coordinates select chunk zero exactly for indices in the first chunk; otherwise the item fits a full-width chunk. Decoding the coordinates recovers the absolute result index including the skipped prefix. |
| `bitmap_test`, `bitmap_write` | Read the specified bit; set or clear it without changing any other bit, for any bitmap length and valid bit index. |
| `list_viewport` | The initial offset clamp retains the offset when possible, keeps a nonempty list's cursor in the viewport, and never skips past the last full page. A list fitting in the viewport starts at zero. |
| `list_scrollbar` | For a track and lines per item up to 65536 and any list length and offset: no arithmetic overflows, there is no bar if everything fits, and otherwise the bar has at least one row and ends within the track. |

Their arithmetic conditions are discharged where the loops above call them.
Callers outside Verus must still provide: a positive tabstop and representable
width sums (`tab_width`); a nonzero pattern width (`repeat_division`); a
representable window origin plus extent (`window_contains`, `clear_columns`);
and text endpoints within the text (`trim_right_end`, `shared_trim_end`).

Not verified anywhere: threads, locks, processes, terminal and file I/O,
allocation, regular expressions, and agreement of the Unicode tables with the
standard. Tests, fuzzing and comparison with fzf cover those. Cargo-mutants
does not generate mutants inside the kernel macro invocations; this is a tool
limitation, not an equivalence exclusion.
