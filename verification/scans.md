# V1, exact and aligned matching

**Existing bug: unguarded `i32` score overflow for extremely long inputs.** For
example, under the default scheme a text and query of 82,595,525 consecutive
`a`s have a V1 score of `26 * 82,595,525 + 10 = 2,147,483,660`, above `i32::MAX`.
Public Rust matchers do not enforce the length hypotheses below; the ordinary
build retains the existing overflow behavior (panic with overflow checks and
wrap without them). Go's 64-bit `int` can hold this score. This change does not
choose a new policy for these inputs.

## Contracts

| Kernel | Checked by Verus |
| --- | --- |
| `greedy_window`, `v1_scan`, `v1_scored` | An ordered witness exists iff the scan succeeds. Forward V1 minimizes end, then maximizes start at that end; backward V1 maximizes start, then minimizes end at that start. The shortening scan must succeed, and the span admits the witness but cannot end one rune earlier. The V1 scoring caller is verified. |
| `calculate_score` | With a minimal feasible end and bounded length and bonuses, every pattern index access and `i32` update is in bounds. The score equals the recursive hit/gap and chunk-bonus rule. Optional positions are strictly increasing, in the span, and one per matching pattern rune. |
| `exact_scan`, `exact_scored`, `boundary_ok`, `boundary_score` | The scan terminates, including on candidate restarts and jumps. `next` may conservatively stop at a nonmatch, but must not pass a position where the first character in scan order can match; `None` certifies the entire remainder. `log_without_head` shows that a jump preserves the ordered occurrence log. As before, the scan finds an occurrence iff one satisfies the boundary policy, and chooses the first with maximum starting bonus through the first threshold hit (or through exhaustion). Boundary matches obey the separator conditions and underscore deductions. Exact scoring is composed with the occurrence proof. |
| `prefix_span`, `suffix_span`, `equal_span`, `aligned_scan`, `aligned_score`, `equal_scored`, `equal_score` | The trimmed span fits exactly the corresponding alignment policy; success requires and is guaranteed by equality at every aligned pair, including optional normalization of the equal matcher's pattern. Successful prefix/suffix scores follow the same recursive scorer; equal scores are linear in pattern length. |
| `fuzzy_index`, `folded_subsequence` | For a nonempty pattern, the finder succeeds iff there is a subsequence under the byte/rune finder predicate. The returned scope starts at the first head hit minus its optional predecessor and ends after the last tail hit; it contains **every** feasible alignment. The folded scan succeeds iff the pattern is a subsequence under its predicate, with ASCII uppercase computed according to the case flag. |
| `prefilterable`, `fold_char`, `class_bonus` | The rune-prefilter gate checks the ASCII fold flag or the non-ASCII stability predicate as appropriate. Folding applies lowercase before normalization, each only when enabled. Every scheme cell obeys the character-transition bonus rule, stays in `0..=10`, and gives at least 8 after a separator. |

The V1, exact, aligned, and prefilter executable bodies are in
`crates/sif-algo/src/scan_bodies.rs`. `lemmas_pv1.rs` defines increasing-index
witnesses, minimum prefix endpoints, their reflection, the ordered contiguous
occurrence log, and the score rule. These are ghost code; production uses the
shared loops and no Verus dependency. No new trusted assumptions were added;
iterator, slice, ASCII uppercase, and vector operations use vstd specs.

## Remaining non-verified calls and conditions

- `fuzzy_match_v1_inner` bypasses the scan for an empty pattern. Its scan
  callbacks read the original pattern slice and fold `Chars::get` within the
  `Chars::len` supplied to `v1_scored`. The subsequent span/predecessor/pattern
  indexing and scoring witness are proved. A mere subsequence is **not** a
  sufficient scoring precondition: a trailing rune after the earliest full
  alignment would let the scorer index one past the pattern. The verified V1,
  exact, and aligned callers discharge the stronger minimal-end condition.
- `exact_match` checks `0 < m <= n` before `exact_scored`. Its callbacks use the
  same folded `Chars` input and physical pattern order. `separator` is exactly
  the `White`, `NonWord`, or `Delimiter` class test; `underscore` tests the raw
  rune. The winning bonus is the one at the physical match start, in either
  scan direction. Boundary acceptance in the real scheme implies a starting
  bonus of at least 8, so using the winning rather than transient bonus for
  boundary scoring does not change Go behavior. The proof of termination uses
  the lexicographic variant `(n - (i - p), n - i)`. A miss moves the candidate
  start by one; a full hit resets `i` to the candidate start before the common
  increment. This matters: skipping overlapping candidates misses the
  higher-bonus second `aa` in case-insensitive `xaAa`. Only with `p == 0` can
  `next` jump. Its contract uses scan-order coordinates and the folded equality
  relation *without* separator tests; adding the boundary policy cannot create
  a hit in the skipped interval. The adapter reflects backward byte/rune
  offsets before returning them. Byte storage is ASCII, and the forward fuzzy
  scope includes one predecessor unless its start is zero. The decoded-text
  adapter jumps only when the same fold gate as `ascii_fuzzy_index` admitted
  the raw-rune prefilter (a bypass gives the full scope). The fold preimages
  are checked against the actual Unicode tables by
  `exact_rune_jump_gate_covers_non_ascii_fold_preimages`.
- `prefix_match`, `suffix_match`, and `equal_match` pass whitespace counts
  obtained by scanning only the text, so each is at most `Chars::len`.
  The equal counts can overlap on all-white text; `equal_span` handles this.
  The prefix/equal wrappers handle their distinct empty-pattern policies before
  the shared bodies; suffix uses the zero-length scored span. The folded text
  callbacks are bounded by that same `Chars::len`. The equal callback applies
  normalization (not case conversion) to each pattern rune if enabled.
- `Scheme::new` selects white and delimiter scores from 8 through 10. Its
  private bonus table is filled by `class_bonus`; `bonus_at(0)` uses the
  bounded white score and other indices use the table. Readers, case
  conversion, classification, normalization, and comparison callbacks are
  read-only. The class/bonus callbacks given to each composed matcher describe
  the same classes as its scorer. The numeric hypotheses are
  `26*n + 10 <= i32::MAX` for the V1 front door, `26*m + 20 <= i32::MAX` for the
  exact front door, and `26*m + 10 <= i32::MAX` for aligned/equal. Here `n` is
  text length and `m` is pattern length. These are sufficient bounds, not
  checked limits (see the bug above).
- `ascii_fuzzy_index` supplies the actual byte-slice length or
  `rune_fuzzy_index` supplies the rune-slice length. The byte closures call
  `memchr`/`memrchr` or the two-byte SIMD search on the suffix at `from`, then
  convert a returned suffix offset to an absolute index. The rune closures
  delegate to the [verified first/last rune finders](text.md) with the same
  lower bound. Their chunk masks and directional extremality discharge the
  rune-side callback contracts. The fold gate selects a compatible predicate
  or bypasses the prefilter. Its Unicode table premises
  are not inferred by Verus. For an empty pattern the internal `fuzzy_index`
  helper still returns `None`; matchers handle emptiness first.
- `folded_ascii_subsequence` supplies its existing acceptance predicate for
  raw/ASCII-case-pair, foldable lowercase, and normalization hits. The proof
  does not claim that the Unicode fold tables implement that predicate's
  intended relationship to V2's folding; the Unicode guard tests exercise it.
  `prefilterable` and `fold_char` take pure scalar callbacks, with no indexing
  preconditions.

## Contract mutation checks

With one executable mutation at a time, `--verify-function` rejected all of:

| Kernel | Rejected change |
| --- | --- |
| `greedy_window` | Use an inclusive rather than exclusive forward end. |
| `v1_scan` | Use zero instead of the shortened forward start. |
| `fuzzy_index` | Drop the predecessor from the scope. |
| `calculate_score` | Always apply the opening gap penalty. |
| `exact_scan` | Skip the full-hit restart so that overlapping starts are lost; separately, advance one more position than `next` certifies. |
| `exact_scored` (jump contract) | Start the delegated search at `i + 1` instead of `i` when it fits; Verus cannot certify the extra skipped position. |
| `prefix_span` | Reject an exact fit. |
| `suffix_span` | Return the untrimmed end. |
| `equal_span` | Accept any noninverted window. |
| `aligned_scan` | Reject equal folded pairs instead of differing pairs. |
| `v1_scored`, `aligned_score`, `exact_scored` | Return zero instead of each computed score (separate runs). |
| `boundary_ok` | Omit the right-hand constraint. |
| `boundary_score` | Omit the right underscore deduction. |
| `equal_score` | Omit the extra first-rune bonus. |
| `folded_subsequence` | Return true on the first missing needle. |
| `equal_scored` | Pass zero instead of the scheme's white bonus. |
| `class_bonus` | Use the boundary score instead of the camel-case/digit score. |
| `fold_char` | Apply normalization on the wrong flag. |
| `prefilterable` | Require the stability pass even in the case-sensitive branch and reject all insensitive patterns. |

## Performance and tests

Compared optimized AArch64 assembly from the same compiler, counting only
instructions (not labels, alignment or unwind directives). Static counts
before → after: `ascii_fuzzy_index` 499 → 490; V1 scanning wrapper 398 → 413
(with 18 → 9 call sites); scoring 286 → 278; exact wrapper 361 → 373;
prefix/suffix plus their shared aligned wrapper 378 → 347; equal 269 → 241;
folded feasibility prefilter 190 → 198. The V1 proof uses a consuming range
iterator, including a reversed range for shortening: the ordinary forward
miss loop keeps one text-index increment instead of three, and rune access
inlines on the shortening path. Exact's mismatch path has the same restart
arithmetic; boundary rejection does not compute the discarded bonus. Those figures predate
exact candidate jumps; see the [instruction-count measurements](../docs/performance.md#round-five-exact-candidate-jumps).
The retained scalar exact loop is a test oracle for both representations, both
scan directions, boundary mode, case and normalization, and matches adjacent
to or beyond SIMD chunk boundaries. The IR exhaustion assertion checks that a
`None` candidate leaves no loop, call, or text load. The folded proof uses a slice iterator and `any`, not per-rune indexing: the
ordinary case-sensitive no-hit inner cycle retains the same loads, tests and
branches. These are code-generation checks, not timing claims or a speed
claim for every path.

The existing Go-derived tests were retained. New tests enumerate small V1
witnesses and scopes independently, exercise overlaps, missing needles and
threshold exits, and check scoring, trimming, folding, and separator cases.
The original proof round agreed with Go on 60 filter cases across V1, exact,
boundary, prefix, suffix and equal, each over 11,110 ASCII/mixed-case/accented
lines. For candidate jumps, the scalar oracle compares 4,791,312 exact
results, including score and span. All six ignored IR assertions pass with
Rust 1.101.0.

## Remaining nontrivial adapter code

- Scheme construction and character classification are now verified in the
  [glyph area](pglyph.md). `Scheme::bonus`/`bonus_at` and the matcher callbacks
  that access `Chars` still rely on reviewed index and projection conventions.
- `try_skip`, `try_skip_backwards`, `ascii_fuzzy_index`: platform byte searches
  and storage/Unicode-fold eligibility dispatch remain outside Verus. The
  `rune_fuzzy_index` adapter now discharges its first/last contracts using the
  shared rune scans.
- `folded_ascii_subsequence` and `rune_prefilterable`: the loops and
  policy gates are proved; Unicode category, case mapping, and normalization
  inside their predicates are supplied as read-only callbacks.
- `fuzzy_match_v1`/`fuzzy_match_v1_inner`, `exact_match_naive`/
  `exact_match_boundary`/`exact_match`, `prefix_match`, `suffix_match`,
  `aligned_match`, and `equal_match`: these adapters still construct `Query`
  and `Match`, bypass empty queries or the prefilter, fetch `Chars` whitespace
  counts, or connect the `Scheme` callbacks. The actual scans, selection,
  window checks and scoring calls are verified. `Query::fold` delegates to the
  verified flag composition and uses the external Unicode table routines.

No `fuzzy_match_v2*`, `fill_v2_row`, or `backtrace` body was changed.
