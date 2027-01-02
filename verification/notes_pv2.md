### V2 table rows

| Kernel | Checked by Verus |
| --- | --- |
| `fuzzy_scope` | Given exact first/last-hit search callbacks, a nonempty pattern succeeds exactly when the greedy prefix endpoints exist. The half-open scope includes one predecessor if available and ends immediately after the last tail hit. |
| `scan_v2` | The written prefix contains the folded runes, their scheme bonuses, and the first-row recurrence. `first` records the strictly increasing greedy leftmost embedding of the matched prefix. The count reaches the pattern length iff it is a subsequence of the folded scope. On success `last` is the last occurrence of the final pattern rune in the scanned prefix; on partial success it is the most recent greedy choice. |
| `fill_v2_row`, `fill_matrix_row`, `fill_v2_matrix` | Every written cell is the mathematical left/diagonal recurrence, seeded by the copied first row. The row score and run-length invariant is preserved, including the bound that makes the consecutive chunk's first bonus a valid index. Diagonals lie in the previous written suffix; earlier rows are preserved. The final row returns the leftmost/rightmost maximum according to direction. |
| `backtrace` | The column strictly decreases on continuation, cannot underflow, and never goes left of the written suffix of the current row. The row below is read only in its written suffix and no farther right than the matrix's last column. The result contains exactly one matching position per rune, strictly decreasing, in the scope up through the best column. Both the general and two-row callers discharge the accessor's contract. |
| `best_v2_single`, `scan_v2_two` | Single-rune search returns the directionally preferred best hit in the prefix ending at the first qualifying forward boundary hit, or the whole input if there is none. The fused two-rune loop implements the same two row recurrences with scalar running state, optionally storing the cells for the verified traceback. |
| `v2_allowed`, `v2_matrix_size` | The existing score-budget and 1000-rune guard use saturated input work. The allocation length is exactly `width * m` on success and fits a Rust `i16` allocation. A too-large matrix is rejected before allocation; the verified scan computes this shape only for a complete multi-rune match. |

### Call-site conditions and boundaries

- `fuzzy_match_v2_inner` calls `scan_v2` for nonempty patterns after `v2_allowed` has enforced `V2_MAX_PATTERN`. `Slab::scratch` yields an exact-length workspace or an empty one. `Scratch::new` fills a missing workspace, and `Scratch::take` returns an exact-length strict-fit slice or an independent allocation. Thus first-row scores, run lengths and bonuses have the scope length, and `first` has the pattern length. The remaining `fill_v2_matrix` preconditions come from the complete scan's grid, seed and shape postconditions, the two scratch lengths, and `offset + scope.len() <= input.len()`.
- The rune prepare callback is the existing `Scheme::class` plus the existing uppercase-only lowercase and non-ASCII normalization rules. It returns no replacement when the original rune is retained. Its previous/current class indices are the seven enum discriminants, and `Scheme::new` builds every entry from `0..=MAX_BONUS`; the private table is immutable. The ASCII two-rune callback uses the same table and `u8::to_ascii_lowercase`. The ASCII path is reached only for `Chars::bytes()` (ASCII by construction), and phase 1 excludes non-ASCII patterns there. The positions arrays are either all scope length or all empty according to the same `with_pos` flag. `scope` is a range in the input and its slice length fits the offset calculation.
- The `best_v2_single` callback calls `try_skip` with a suffix and adds its origin to the first relative hit. `try_skip` searches for either the lowercase needle or its uppercase partner only for a case-insensitive lowercase needle; otherwise it searches for the unchanged byte. Its bonus callback uses the initial class at zero and the preceding byte elsewhere, all within the ASCII table. `fuzzy_scope` uses these same byte searches in both directions or `runeindex` searches whose indices are already absolute. Each search callback is called only at an in-scope boundary. The first/last-hit callback contracts are conditional on these native search primitives, not Verus proofs of their implementations. No new trusted `assume_specification` declarations were added.
- The old matrix-offset contract's extra bound on `row * width + col` is obsolete: `matrix_index` subtracts `f0` before adding the column displacement. All live V2 scoring, row, and traceback calls inside the shared bodies now discharge their arithmetic and bounds preconditions in Verus. Requested V2 matrix bytes cannot overflow the `i16` allocation limit; as before, these contracts do not guarantee physical memory availability.
- The whole DP is relationally specified: fixed boundaries and the previous row determine every written cell by its immediate left neighbor. The first row is a copy of the scan's recurrence, not a second executable implementation. The proof never takes an input hypothesis on initial slab contents. Written-suffix membership is shown before each diagonal/traceback read.

### False strengthening found during proof

- **Traceback is not a score certificate.** Default forward matching `ab` against `aab` returns matrix score 36 and positions `[2, 0]`: the matrix's winning diagonal is the second `a` (16), followed by a consecutive `b` (20), but traceback skips that `a` because its cell is below the cell to its left. The returned embedding instead earns `36 - 3 + 16 = 49`. The regression test exercises both the general and fused paths. The embedding and safety claims hold; score attainment is false, not an unproved Verus obligation.
- **Forward single-rune matching is not a global maximum.** With the default scheme `a` in `x/a a` stops at column 2 (bonus 9, score 34), even though column 4 scores 36. Backward matching returns column 4. This is the existing Go cutoff, now specified explicitly and tested. Neither counterexample changes production behavior.

### Remaining nontrivial V2 logic outside Verus

- `Scheme::new`, `Scheme::class`, `Scheme::bonus`: class construction and lookup are incorporated through bounded callback contracts. Unicode category, whitespace, lowercase and normalization data are not represented in the verification crate; the proof specifies the DP relative to the folding and scoring functions supplied by the scheme. It does not independently validate those generated tables.
- `try_skip`, `try_skip_backwards`, `rune_fuzzy_index`: dispatch to native `memchr` or the scalar/SIMD rune searches. The Verus invocation does not link `memchr`; the native SIMD/byte loads are outside Verus. Only the common endpoint/ordering algorithm (`fuzzy_scope`, called through `fuzzy_index`) is proved.
- `rune_prefilterable`, `ascii_fuzzy_index`, `folded_ascii_subsequence`: the prefilter routing and Unicode foldability rejection are not verified. Their end-to-end soundness needs a link between `Chars` foldability metadata, the Unicode category/case tables, the normalization map and the actual values of the three callback implementations. The existing exhaustive/table and differential tests cover this boundary. The streaming folded-ASCII feasibility loop itself still uses the production iterator/predicate rather than a verified indexed loop; no formal theorem about its result is claimed.
- `Scratch::{new,take,deref,deref_mut}` and `fuzzy_match_v2_inner`: ownership/allocator and `Chars` orchestration remain ordinary Rust. The proof does not cover the conversion from a `Chars` representation to the scoped rune scratch, profiling counters, or the choice of a fast path versus V1. `fuzzy_match_v2_single` and `fuzzy_match_v2_two` are adapters around the verified scan bodies and the unverified scheme/search functions listed above. The V1 and exact matching loops and `calculate_score` are not part of V2.

### Negative controls and checks

Each temporary mutation below made Verus reject the modified shared body; all were reverted:

- `fill_v2_row`: reverse the tie direction.
- `fill_matrix_row`: shift the destination/diagonal start by one.
- `fill_v2_matrix`: disable max tracking in the final row.
- `matrix_index`: halve the column displacement.
- `backtrace`: accept a zero score as a possible match.
- `scan_v2`: record zero instead of each greedy column.
- `scan_v2_two`: use the head needle for detecting the first tail hit.
- `best_v2_single`: reverse the tie direction.
- `fuzzy_scope`: omit the predecessor from the scope.
- `v2_allowed`: reject equality with the slab budget.
- `v2_matrix_size`: reject equality with the `i16` allocation limit.

The indexed DP loop hoists the minimum stream length exactly as the previous zip did. In release AArch64 assembly the final-row continuing paths use 25/37/57 instructions for a miss/plain hit/boosted hit both before and after; the interior paths use 15/26/48 before and 15/27/45 after. The difference is the common store-block jump on a plain hit versus fewer instructions for the chunk bonus. No additional per-cell bounds check or call remains on either row loop.

The full Verus run reported 138 verified, zero errors. `sif-algo` passed 51 unit tests and one property test, plus all three `ir-assert` checks and warning-free Clippy on 1.101.0. The final seeded filter differential against Go passed all 624 comparisons.

### Obsolete README text

- Include `v2_bodies.rs` in the list of shared bodies. The statement that all lemmas are specification helpers and one arithmetic injectivity lemma no longer describes the repository.
- Replace the V2 parts of the reviewed **Scoring** and **Offsets** bullets: remove the claims that the V2 diagonal, bonus index, traceback coordinates and `width * m` arithmetic are only reviewed or unproved. Keep the non-V2 call conditions, including `calculate_score` using `gap` with zero.
- Remove V2 matrix construction and traceback from the final list of unverified matcher loops. Keep the caveats for full matcher dispatch, concrete search/classification and physical allocation.
