# Verified kernels

Run `verus --crate-type lib verification/main.rs` from the repository root with
Verus `0.2026.12.27.fb52791` and its Rust toolchain (`1.100.1`). The verification
workflow pins and checks the release archive. See [testing](../docs/testing.md).

The executable blocks in `crates/sif-{algo,core,tui,util}/src/kernel_bodies.rs`
are compiled by Cargo and read directly by Verus. The ordinary Rust macros
strip contracts, ghost arguments, loop invariants, and proof blocks. There is
no Verus build dependency on these crates.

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

### Call-site conditions (reviewed, not proved by Verus)

- **Scoring:** `Scheme::new` builds the private bonus tables using values from
  `0` through `MAX_BONUS` (10), including the first-hit bonus in the ASCII
  single-rune path. For a one-based pattern prefix `k`, the bound is
  `10 + 26*k` and the consecutive count is at most `k`. The V2 guard excludes
  `k > 1000`, and the first-row calls start their left score at zero. The
  two-rune path carries the previous column's first-row cell and bonus; the
  general row fill starts the left score at zero and reads diagonals from a
  written region (the first match columns strictly increase). An extended run
  of `n` in column `j` reads `bonuses[j + 1 - n]`: its diagonal run ends at
  `j - 1`, so `n <= j + 1`. That element and the two-rune path's saved bonus
  are the bounded values modeled by the ghost `first_bonus`. The `gap` calls
  therefore have nonnegative input; `calculate_score` calls it with zero.
- **Offsets:** V1's forward iterator yields indices below `n`, so its recorded
  endpoint is at most `n`; the reverse iterator yields starts below that
  endpoint. Pattern indices come from `0..m`. The exact scan guards `i < n`
  and resets or exits on reaching `p == m`. For the flat V2 matrix, the offset
  contract requires a representable allocation length and read coordinates
  with `row < m` and `f0 <= col <= last`. Those coordinates are an obligation
  of `backtrace`, not a proved property of it. For a successfully allocated
  matrix of the intended dimensions, `row * width` is bounded by the `i16`
  slice's size and adding the text column fits `usize`. The initial `width * m`
  allocation arithmetic itself is not proved. The two-rune backtrace uses
  separate row slices, not `matrix_index`.
- **Chars:** The leading and trailing whitespace scans only count within the
  text and do not overlap if any non-space exists. `trim_right_end` needs the
  caller's requested minimum to be at most the text length (the filter caller
  derives it from ANSI endpoints in that text). Arena slicing checks range
  order and bounds; `shared_trim_end` needs that order and a requested length
  within the existing view, which `slice_right` checks for shared ASCII.
- **Display arithmetic:** `runes_width_with` calls `tab_width` for an interior
  or final tab cluster and `strings_width_with` calls it for byte tab clusters.
  Both rely on a positive tabstop and a nonnegative, representable sum of
  prefix and accumulated width. The generic width APIs do not enforce these
  conditions. `repeat_to_fill_with` requires a nonzero supplied width (also
  for the terminal layout caller); the subsequent count conversion and string
  allocation are separate and not proved.
- **Tables:** `simple_lowercase` uses the static disjoint range table;
  `Prop::for_char` takes the `cp < 128` path before the packed, ordered width
  table whose first run starts at 128. Tests check the actual tables' ordering
  and edge lookups. The lemmas files contain specification helpers and an
  arithmetic injectivity lemma, not alternate executable implementations.
- **Windows:** `LightWindow::new` clamps dimensions nonnegative. `enclose_x`
  and `enclose_y` need a representable origin plus extent; `move_and_clear`
  needs a representable width minus cursor column on the space-fill path.
  These are normal screen-layout conditions, not enforced for arbitrary
  geometry supplied through the renderer API.
- `pack_rank` takes any four `u16`s. The rank-order lemma uses the lane recovery
  contract, not a second executable implementation.
- `radix_sort_results` calls `radix_pass` only at or above the small-sort cutoff, with
  shifts in `0..64`. Resizing scratch and swapping equal-length slices preserve
  the required lengths. The pass forwards that shift unchanged to `radix_count`
  and `radix_bucket`. `lemmas_core.rs` defines the digit frequencies and the
  position of an input occurrence by counting smaller digits and earlier equal
  digits; those are specifications of the actual histogram and scatter, not a
  second sort. When `radix_pass` returns false the caller retains the source.
- `transform` gets `n` from a slice of nonzero-sized `Token`s, so the length
  fits `i64`; `field_bounds` passes it unchanged to `explicit_ordinal`. There
  are no preconditions on the two parsed bounds. The caller slices only if
  the signed interval is nonempty and uses checked `get` for the prefix.
- `Merger::get` checks `index < count` before reflecting the index;
  `find_index` checks its converted index before reflecting it too. For the pass
  path, `count = count_items(chunks).saturating_sub(start)`, so a valid result
  has `index + start < count_items(chunks) <= usize::MAX`. `CHUNK_SIZE` is
  positive. Resolving these coordinates to an item also relies on the snapshot
  layout (at most a short first and last chunk) and representable rank coordinates.
- `match_chunk` enumerates items of a `Chunk`, which is limited to `CHUNK_SIZE`.
  The ASCII prefilter clears bits only for indices from `Chunk::ascii_runs`,
  whose runs are contiguous subranges of those items. Both bitmap lengths are
  `CHUNK_SIZE.div_ceil(64)`, so the selected word is in bounds.
- `State::constrain` calls `list_viewport` only in a positive-height loop. The
  wrapped case with a nonempty list counts at least the first item, and the
  other cases use the loop's positive capacity. It clamps the cursor first.
  The nonnegative count condition relies on the merger length fitting `i32`;
  that cast is not checked. `get_scrollbar` explicitly clamps `per_line` and
  `height` before calling `list_scrollbar`.

The other kernels in the table have no input preconditions.

These are local contracts. Verus does **not** verify the production calls or
whole matcher loops, including V1's scan and `calculate_score`, V2's matrix
construction, traceback, or arithmetic outside the scoring and offset
kernels. In the core crate it does not verify the full radix-sort composition
(zero-byte elision, buffer swaps and copy-back, the small-sort fallback, or the
`tac` tie reversal), tokenization or prefix lookup, snapshot layout or rank
resolution, cache or prefilter policy, or the scroll-margin adjustment after the
initial clamp. It does not verify allocation, text prepending, whitespace
classification or caching, native word loads or popcount, the ASCII fast
path, scalar tails, UTF-8 decoding, Unicode table generation, other table
lookups, full terminal input parsing (including the standard integer parser),
or layout. In particular the SWAR result is a mask, not a count of decoded
runes for invalid UTF-8. Ordinary Rust tests cover integration and kernel
boundary cases.
Cargo-mutants does not currently generate mutants inside the kernel macro
invocations; this is a tool limitation, not an equivalence exclusion.
