# Text, Unicode, and display proofs

These are additions/replacements for the verified-kernel table. The text and
Unicode loops live in `crates/sif-util/src/text_bodies.rs` and
`crates/sif-algo/src/table_bodies.rs`; the TUI graphic lookup is in the TUI
kernel file. All are compiled in production and by Verus from the same source.

| Kernel | Checked by Verus |
| --- | --- |
| `count_runes` | The SWAR word loop, popcount, and scalar tail together count exactly the bytes outside `0x80..=0xbf`. On valid UTF-8 this equals the decoded scalar count. No UTF-8 precondition is needed for the byte theorem. |
| `scalar_prefix`, `decode_scalar`, `byte_offset`, `decoded_count` | The first scalar satisfies the vstd UTF-8 validity/decoding specification. An invalid start consumes one byte and decodes to U+FFFD. Offsets advance by exactly the chosen number of decodes (or stop at end of input) and are character boundaries on valid UTF-8. Counts and offsets also follow the one-invalid-byte rule on malformed input. |
| `first_rune_pair`, `last_rune_pair`, `index_rune`, `last_index_rune`, `index_ascii_rune`, `last_index_ascii_rune` | First/last occurrence in the suffix, with `None` exactly when none exists; includes out-of-range `from`. The ASCII alternate is uppercase only for a lowercase ASCII needle in insensitive mode. |
| `leading_bytes`, `trailing_bytes`, `leading_runes`, `trailing_runes`, `trimmed_bytes`, `trimmed_runes` | The scans find the maximal whitespace runs (using the Unicode White_Space predicate); trimming is the interval from the first to the last non-whitespace scalar, saturated to `u16`, or zero for all whitespace. |
| `suffix_bytes`, `suffix_runes`, `copy_byte_runes`, `copy_char_runes` | The suffix test returns exactly the start of an exact suffix or `None`. Byte copying widens each byte exactly, and rune copying preserves the destination beyond the available input. |
| `num_byte_lines`, `num_rune_lines`, `split_lines` | Line counting is one plus LF occurrences, clipped at the cap with the original representation-dependent zero-cap edge. The logical line splitter retains each LF in the preceding line and emits the exact original input when uncapped, or a prefix when capped. |
| `width_prefix` | Given a cluster partition, additive widths and a contracted step (which can carry a lookahead state), the result reports the full width if everything fits, or the longest fitting cluster prefix and the width including the first rejected cluster. Production callers are the byte and scalar width helpers, both truncators, and the wrapping width scan. |
| `word_break`, `wrap_logical_line`, `wrap_lines` | Backward search finds the last space or tab. Each logical line is consumed in strictly advancing pieces and preserved in order; all completed wrapped lines concatenate to the input lines, or a prefix when the cap clips them. |
| `decimal_field`, `next_version_field`, `compare_version_fields` | Signed base-10 fields are interpreted as machine `isize`, with invalid, overflowing, or missing fields treated as zero. The answer is the sign of the first differing field on the zero-padded key. Strict key order is transitive and asymmetric; zero comparison is equality of keys. |
| `kebab_case` | Given a lowercase mapping, each input scalar emits exactly its lowercase value, preceded by `-` only for noninitial ASCII uppercase letters. |
| `interval_entry`, `graphic_member`, `paged_byte`, `normalize_at` | Disjoint range lookup returns the unique containing index (case/category) or tests its existence (graphic). Normalization uses the corresponding page and low byte, preserves unmapped scalars, and rejects all supplementary-plane keys via a zero sentinel page. |
| `bitmap_contains`, `cache_trim`, `discard_trim` | The fold bitmap checks precisely the offset bit within its range. Pure trim-cache mutations set the known bit, preserve the fold bit, and store the length in a previously empty slot or clear all nonfold bits on discard. No atomic timing or thread model is used. |

## Call sites and table data

- The `count_runes` contract needs no assumptions about the input, including
  where it sizes the `from_non_ascii` allocation. `slice_right`'s invalid-text
  branch uses `byte_offset` with the **same** byte buffer as was decoded by
  `from_non_ascii`, which consumes one byte per replacement scalar. The
  representation invariant relating the cached runes and bytes, the copies,
  the arena offsets/ownership, and the mutation of the `Chars` enum are not
  proved as a unit. `trim_suffix` feeds its in-bounds prefix length into this
  operation. `trim_trailing_whitespaces` still expects its public `max_index`
  to be at most the text length, as required by `trim_right_end`.
- The line counters require `len < usize::MAX`: an allocated byte or char
  slice has a Rust object-size bound of `isize::MAX`. `copy_runes` preserves
  its preexisting API bounds: `from <= len`, and in byte mode also
  `dest.len() <= len - from`. The V2 path's offset and destination are a
  window of the same input. A public caller supplying a larger byte-mode
  destination still panics; the rune branch copies only what fits.
- The `width_prefix` callers supply one cluster advance at a time: `step`
  for bytes, `Cluster::push` for scalars, and the transition table loop for
  `Chars` wrapping. Each returns a strictly shorter suffix on nonempty
  input and supplies that piece's delta plus its next state. The callback
  contracts are reviewed at these sites, not proved for those inner scanners.
  The width theorem assumes nonnegative widths and representable prefix
  sums. Tabs require positive `tabstop`; the contract of `tab_width` also
  requires the accumulated width plus prefix to be nonnegative and
  representable. The generic public API does not enforce these conditions.
  `wrap_lines` and `wrap_logical_line` require `wrap_cols - wrap_sign_width`
  to be representable and the overflow index to be in the content suffix.
  `width_prefix`'s output index gives the latter when the width callback
  contract holds. `kebab_case`'s callback is the existing deterministic
  Go simple-lowercase mapping, not Rust's contextual string folding.
- Rust constant evaluation checks the actual adjacent range endpoints or
  packed run starts in `unicode.rs`, `util/lowercase.rs`, `width/tables.rs`
  and `width/graphic.rs`. `adjacent_ranges_ordered` lifts these adjacent
  checks to the pairwise order required by the searches.
  It also checks the lowercase strides are positive, the first width run
  starts at 128, packed property IDs are valid, and normalization page
  indices and the zero sentinel row meet the `normalize_at` contract.
  These are checks on the same compiled tables, not checks on a second
  table or a proof of equivalence to the generator. `Prop::for_char` checks
  the ASCII boundary before calling `width_run`. The folding bitmap starts
  at `FOLD_LO` and ends well within the u32 addressable range. The implication
  that every normalization key is flagged is covered by the exhaustive
  `test_normalized_keys_are_flagged` and `test_normalize_rune_unchanged_by_guard`.
- Preexisting `repeat_division` conditions (nonzero pattern width and a
  nonnegative representable repeat count for `String::repeat`) remain.

## Trust and falsification checks

Only four additional standard-library specs are assumed: slice
`as_chunks` (fixed-size pieces followed by the unchanged remainder),
`char::from_u32` (only Unicode scalars), slice `to_vec` (pointwise clones
in order), and `String::with_capacity` (empty content). The ordinary tests
`decoded_prefixes_match_utf8_chunks`, `width_walk_and_wrap_keep_prefixes`,
and `case_emission_sparse_bitmap_and_scalar_copy` exercise those operations
in the production bodies. Word conversion, popcount, Unicode whitespace,
iterators, and the other slice/string operations use existing vstd specs.

Temporary mutations rejected by Verus (all reverted): bad word count and
inverted scalar tail; skip a leading space or return zero on a nonempty
trailing run; discard one side of a trim; read suffix from the left;
miscount LF and treat a non-LF as LF; drop the stored newline; ignore a
version digit, retain the separator, reverse the comparison; accept a
surrogate UTF-8 prefix, offset the decoded codepoint, advance one byte for a
multibyte rune, double-count a decode; reject an exactly fitting width;
ignore tab word breaks; permit a nonadvancing wrap or report it complete
when capped; emit the wrong kebab separator; use the wrong bitmap lane;
write the wrong widened byte or copy zero runes; omit the known bit or
retain the wrong flag; exclude inclusive range and graphic endpoints;
select the wrong normalization slot or change the mapped character;
return the wrong first/last match, change the case delta, omit the
alternate, or ignore the starting offset in either direction.

## Findings and remaining boundaries

**Existing edge cases, preserved:** a first grapheme that is wider than the
line is split by advancing one scalar, not the whole grapheme. For example,
width one splits the woman-scientist ZWJ sequence after the woman scalar.
Word wrapping can also cut after a space within a cluster with combining
marks. The Go loop does this too. A content-width theorem that assumes every
piece is a whole grapheme is therefore false for the existing program. The
line partition theorem and the separate width-prefix theorem do not claim
otherwise. Invalid UTF-8 can undercount the SWAR allocation estimate but
not the scalar decoder. A tab with `tabstop == 0` or an unrepresentably
large accumulated width can still panic, as can the public trim/copy
bounds described above; the proofs do not add runtime checks or change
those API behaviors.

Remaining nontrivial functions in the assigned area without a complete
proof:

- `index_byte_two` / `last_index_byte_two`: delegate entirely to memchr's
  first/last two-byte search. There is no owned scalar path to verify and
  the standalone Verus command does not link that external crate.
- `Chars::{new,set_text,uncached_copy,detached_copy,bytes,ascii_span,runes,
  get,len,to_str,to_bytes,to_runes,prepend,slice_right}`, `to_chars`,
  `from_non_ascii`, `runes_to_chars`, `TextArena::{view,raw,backing}`,
  `ByteSlice::{from,detached,deref}`: the kernels cover the relevant
  offsets, copies, bitmap, cache masks and scans, but not the complete
  representation relation across allocations, arena borrowing, atomic
  cache operations, and UTF-8 views. Direct specs on `Utf8Chunk` and
  `Utf8Chunks` were rejected as unsupported external types; no external
  type shim is used. `prepend` and the constructors still use these std
  transformations and/or iterator/string collection. Display and debug
  impls additionally use unmodeled formatter callbacks.
- `width::Prop::for_char`, `State::{initial,extend}`, `Cluster::{new,push}`,
  `width::{step,graphemes,rune_width,string_width}`, `chars::grapheme_info`,
  and the inner callbacks in `width_overflow`, `runes_width_with`,
  `strings_width_with` and both `truncate` paths: prefix and wrap consumers
  are verified, not a Unicode segmentation or Unicode width conformance
  theorem. Establishing that theorem still needs a shared spec for the
  two transition machines and table-classification invariants; the current
  proofs neither model the Unicode grapheme standard nor discharge the
  callback hypotheses from the real cluster builders. The independent
  `util::string_width_with` sums and `repeat_to_fill_with`'s remaining
  iterator/tail and allocation logic are not lifted into these contracts.
  `newline_width` and `scalars` are unproved adapters over those slices and
  the verified decoder.
- `unicode::{category,to_lower,to_upper,simple_case}`, `util::simple_lowercase`:
  range selection and the real table ordering are checked, but the final
  category parity and case delta/stride arithmetic and Unicode generator
  equivalence are not in the same contract. `normalize_rune`'s cross-crate
  fold guard and `normalize_runes`'s allocation/map are outside the proved
  page lookup. Full Unicode equivalence is tested by the existing digest or
  exhaustive mapping checks rather than trusted in Verus.
- `util::constrain` for ordered non-integer and float implementations uses
  std comparisons, including NaN and signed zeros, not the verified integer
  kernel. `is_tty` is OS-backed.
- `Slab::{new,unbounded,score_limit,scores,scratch}`: backing allocation,
  ownership and `Vec` capacities are not verified; only length decisions
  and score split are covered. `ScanCounters::emit` is backed by tracing.
- `EventBox::{new,wait,coalesce_until,set,set_many,update,try_set,insert,peek,
  watch,unwatch,wait_for}` and `ConcurrentSet::{new,add,remove,for_each}`:
  logic uses mutex/condition-variable state, timing, arbitrary event keys
  and client callbacks. No independent scalar transformation beyond
  standard container operations was found; thread modeling is out of scope.
  `AtExit::{at_exit,run_at_exit_funcs}` queues/invokes opaque callbacks.
- `util_unix::{Executor::new,Executor::exec_command,Executor::quote_entry,
  Executor::quote_entry_bytes,Executor::become,exec_lookup_error,
  syscall_message,command_env,dedup_env,look_path,clean_path,executable,
  executable_fallback,shell_words,kill_command,kill_process_group,
  child_group_id,observe_exit,wait_readable,set_nonblock,read,set_stdin}`:
  process/I/O and host errors are not modeled. Shell parsing/quoting and
  environment/path normalization also contain unproved pure logic: they
  work through unsupported `OsStr`/`Path` representations, callbacks or
  iterators, and have not been recast to byte-slice specifications. The
  child group and executable fallbacks still use OS error/`Pid` APIs.
- `trace::{Recorder::flush,timestamp,record,checkpoint,now,complete,span,
  count,instant,Session::from_env,Session::finish}` and its `Drop` impls:
  timing, thread-local buffers, atomics and I/O are not modeled.

## Code generation and checks

AArch64 release assembly probes with Rust 1.101.0, against the pre-proof
bodies: rune count 122 → 119 static instructions (same vectorized SWAR
loop and scalar popcount); first/last scalar search 19/28 → 17/18 and
ASCII-alternate search 30/39 → 27/28, with no calls in these probes.
Byte offset 82 → 77 (removes both UTF-8 chunk iterator call sites), scalar
width probing 345 → 279, wrap width overflow 244 → 209, wrapped lines
652 → 604, and byte-to-rune truncation 156 → 158 (one fewer direct call).
Scalar decoding keeps the prior ASCII early exit. Its full body is larger
(78 → 93), but no longer calls a separate UTF-8 validator or decodes its
result a second time. String width's combined
assembly is larger (141 → 271), since the overflow-only scalar count now
inlines the first-byte UTF-8 classifier; the ordinary width loop no
longer decodes every accepted cluster a second time and the overflow path
counts without materializing codepoints. These are static instruction
counts, not wall-time or universal performance claims. The three dedicated
LLVM IR checks passed with Rust 1.101.0. Final checks: 235 Verus obligations,
50 ordinary algo tests, 89 util tests, and 53 TUI tests (including integration
and doctest targets); Clippy with `-D warnings` passed on all three crates.

## README sentences to supersede

Remove the exclusions for native word loads/popcount, scalar tails, and
UTF-8 decoding of an individual scalar or offset; keep the limitation about
malformed SWAR estimates. Replace the reviewed leading/trailing
non-overlap claim with the proved projection into `trimmed_len`. Replace the
blanket exclusions for whitespace classification and other table lookups
with the table entries above, while retaining Unicode table generation,
`Chars` representation/ownership, allocation, and thread/cache sampling
as limitations. Update the width text to distinguish the proved generic
prefix consumers and the unproved Unicode callbacks.
