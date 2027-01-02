# Verified kernels

Run `verus --crate-type lib verification/main.rs` from the repository root with
Verus `0.2026.12.27.fb52791` and its Rust toolchain (`1.100.1`). The verification
workflow pins and checks the release archive. See [testing](../docs/testing.md).

The executable blocks in `crates/sif-{algo,core,util}/src/kernel_bodies.rs` are
compiled by Cargo and read directly by Verus. The ordinary Rust macro strips
contracts, loop invariants and proof blocks; the verification macros add them back
without changing the executable loop bodies. There is no Verus build dependency
on these crates.

| Kernel | Checked by Verus |
| --- | --- |
| `continuation_bits` | On every `u64`, each byte's high result bit is set exactly for `10xxxxxx`, and every other result bit is zero. Thus an ASCII word contributes no continuation bits. |
| `trimmed_len` | Subtractions are safe when trailing whitespace is within bounds and the two runs do not overlap unless the text is all whitespace. All whitespace yields zero; otherwise the result plus both trim runs equals the original length. |
| `trim_right_end` | The slice endpoint is within the text, excludes trailing whitespace where allowed, and never cuts before the requested minimum. |
| `index_at` | For an in-bounds index, forward is identity and backward reflects it within the same range without underflow. |
| `reversed_span` | Reversing a valid half-open span preserves its length, maps both endpoints, and stays within the original bounds. |
| `slab_lengths` | For every capacity and request, the two lengths fit together; each uses Go's strict-fit rule and a rejected index request consumes nothing. |
| `score_split` | A score slice is split only when the requested length strictly fits the remaining capacity, and at exactly the requested index. |
| `score_as_u16` | The original score is retained if representable and clamped to the corresponding endpoint otherwise. |
| `pack_rank` | Each 16-bit lane recovers its original point. The key-order lemma gives equality iff all four points are equal, and unsigned key order iff the points are lexicographically ordered from lane 3 to lane 0. |
| `radix_bucket`, `radix_count`, `radix_pass` | The histogram counts exactly the ranks with each digit, without overflow or out-of-bounds indexing. A uniform digit leaves the destination untouched; otherwise the pass moves each real `RankedItem` to its stable destination. The position-map lemmas establish a bijection of slots, unsigned digit order, and original order within each digit. |
| `explicit_ordinal`, `field_bounds` | One-based ordinals count negative positions from the end without overflow, including the extremes of `i64`. Among existing tokens, the slice selects exactly the positions in the resolved inclusive interval. A nonempty slice is in bounds; the prefix index follows the left bound, except that an out-of-range singleton uses the first token's prefix if there is one. |
| `reverse_index`, `pass_location` | Reflection preserves the index range and is its own inverse. The coordinates select chunk zero exactly for indices in the first chunk; otherwise the item fits a full-width chunk. Decoding the coordinates recovers the absolute result index including the skipped prefix. |
| `bitmap_test`, `bitmap_write` | Read the specified bit; set or clear it without changing any other bit, for any bitmap length and valid bit index. |
| `list_viewport` | The initial offset clamp retains the offset when possible, keeps a nonempty list's cursor in the viewport, and never skips past the last full page. A list fitting in the viewport starts at zero. |
| `list_scrollbar` | For a track and lines per item up to 65536 and any list length and offset: no arithmetic overflows, there is no bar if everything fits, and otherwise the bar has at least one row and ends within the track. |

### Core call-site obligations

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

These are local contracts. Verus does **not** establish the production call-site
preconditions, full radix-sort composition (zero-byte elision, buffer swaps and
copy-back, the small-sort fallback, or the `tac` tie reversal), tokenization or
prefix lookup, snapshot layout or rank resolution, cache or prefilter policy,
or the subsequent scroll-margin adjustment. It also does not establish the
correctness of the standard library ASCII fast path, native word loads or
popcount, the scalar tail, UTF-8 decoding, whitespace classification or caching,
allocation success, or the rest of the matcher and its scoring/traceback
arithmetic. In particular the SWAR result is a mask, not a count of decoded
runes for invalid UTF-8. Cargo tests exercise the integration paths and the
`Chars` trim-length conversion separately.
Cargo-mutants does not currently generate mutants inside the kernel macro
invocations; this is a tool limitation, not an equivalence exclusion.
