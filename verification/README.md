# Verified kernels

Run `verus --crate-type lib verification/main.rs` from the repository root with
Verus `0.2026.12.27.fb52791` and its Rust toolchain (`1.100.1`). The verification
workflow pins and checks the release archive. See [testing](../docs/testing.md).

The executable blocks in `crates/sif-{algo,core,util}/src/kernel_bodies.rs` are
compiled by Cargo and read directly by Verus. The ordinary Rust macro strips
contracts; the verification macro adds contracts and, for the SWAR kernel,
solver hints. There is no Verus build dependency on these crates.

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
| `list_scrollbar` | For a track and lines per item up to 65536 and any list length and offset: no arithmetic overflows, there is no bar if everything fits, and otherwise the bar has at least one row and ends within the track. |

These are local contracts. Verus does **not** establish preconditions at the
call sites, the correctness of the standard library ASCII fast path, native
word loads or popcount, the scalar tail, UTF-8 decoding, whitespace
classification or caching, allocation success, or the rest of the matcher and
its scoring/traceback arithmetic. In particular the SWAR result is a mask,
not a count of decoded runes for invalid UTF-8. Cargo tests exercise the
integration paths and the `Chars` trim-length conversion separately.
Cargo-mutants does not currently generate mutants inside the kernel macro
invocations; this is a tool limitation, not an equivalence exclusion.
