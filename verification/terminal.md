# Terminal, ANSI, tokens and input

## Findings to carry forward

- **The requested unconditional scroll-off property is false in the Go algorithm.** With
  three single-row items, a three-row viewport, the cursor on item 2 (zero-based),
  and a margin of one, the only allowed full-page offset is zero. The cursor has
  no row after it. Moving the offset to one would provide the margin by leaving a
  blank row, but skips the last full page. The port preserves the Go policy.
  The wrapped passes are proved to terminate and stay within the offset bounds
  from the *measured* item count, not an independent physical line count. The viewport
  theorem bounds the cursor's item position; it does not assert that earlier
  wrapped items leave an actual screen row for it.
- **A huge `--gap` overflowed row counts.** It misplaced the cursor and the
  scrollbar, and aborted with `--scroll-off`. `Decorations` now bounds the gap at
  `MAX_GAP` (16383), the limit assumed by the list contracts. Negative values
  such as `--gap=-1` are still accepted, as in Go: the single-row formula retains
  that policy, but the wrapped adapter's contract does not apply to them.
- **An absolute fit theorem is false for undersized terminals.** Fixed borders
  do not shrink. For a one-row parent and a top and bottom border, `fit_axis`
  returns a content extent of −1. The individual window constructor clamps its
  dimensions; this does not establish that all actual windows fit the parent.
- **ANSI compatibility intentionally consumes some otherwise ordinary bytes.**
  `ESC q` consumes `q`, and a backspace consumes the preceding rune unless the
  preceding byte is LF. The verified scanner describes those exceptions. An OSC
  can also contain ordinary bytes in its payload. `ColorOffset`'s full-background
  markers are zero-width, distinct from the nonempty interval theorem. The
  no-ANSI/no-nth fast path copies its match ranges unchanged and cannot promise
  disjointness for arbitrary overlapping caller-supplied ranges.
- **General shell quoting/splitting is not an identity.** The production Fish
  quoting of a single quote fails in the shellwords parser: that parser does not
  treat a backslash inside single quotes like Fish. Environment or command
  expansion can also change a word. The canonical POSIX single-word fast path
  in the production scanner now has a [formal round-trip proof](popts.md).
  The existing ordinary test exercises both the Fish counterexample and
  the default POSIX parser.

## Contracts

| Kernel | Checked by Verus |
| --- | --- |
| `constrain_list`, `visible_items`, `wrapped_margin`, `single_row_margin` | The full offset adjustment terminates. Positive-height nonempty lists have a clamped cursor and an offset at or before it, less than the viewport height away in **item slots**, with wrapped passes staying inside their measured viewport. The one-row calculation chooses an offset that meets both margins whenever one is compatible with the full-page clamp, and retains an already satisfactory offset. A zero-height viewport leaves the cursor unchanged. |
| `preview_offset`, `preview_move`, `preview_bar`, `preview_share` | The body offset clamps to the body or the header boundary if empty; a scroll step wraps by a positive body length or clamps. A nonzero scrollbar span has a nonempty bar wholly inside its track and reaches both track endpoints exactly. |
| `preview_expression`, `preview_expression_result` | Sum the components before the first divisor, with the one-based origin adjustment and the existing signed wrapping arithmetic. Consume no component after that divisor. Apply its signed quotient, if nonzero, before clamping to an `i32` screen offset. |
| `inward_size`, `fit_axis`, `inline_rows`, `split_axis` | Clamp a resolved size to the requested minimum and available budget when they fit. Proportionally shrink all four resolved spacings while retaining fixed borders and preserving the required content extent when possible. An inline section only uses its bounded content plus its divider. Splitting a parent axis produces adjacent, disjoint half-open spans whose union is the parent. |
| `split_awk`, `awk_start`, `awk_end`, `split_offsets`, `field_fragment` | AWK tokens partition the text after its ASCII leading whitespace run, splitting at every subsequent whitespace-to-non-whitespace transition and nowhere else. Splitting at supplied literal or regex match ends partitions the whole byte slice, in order, including zero-width matches and the caller's final-empty policy. Each prefix is the initial skip plus all prior field lengths reported by the sink, wrapped to `i32` as in production. |
| `rune_field_spans`, `first_rune_separator`, `rune_separator_mask`, `skip_awk_runes` | The rune partition uses the same ASCII space/tab/LF rule, with no missing or extra boundaries. A one-rune literal retains the separator and emits the final empty field when required. The fixed-size mask has one exact bit per lane and the scan returns the earliest hit, or the input length. Each span's start is its absolute scalar prefix. |
| `ansi_escape`, `ansi_utf8_width`, `ansi_backspace`, `ansi_osc_end`, `sgr_number` | Report a nonempty, in-bounds span for the first actionable control, including the Go backspace and unrecognized-ESC behavior; printable bytes preceding it are left alone except for the erased backspace operand. UTF-8 framing checks canonical multibyte ranges. The SGR number is the signed wrapping decimal of the prefix before the first separator, or −1 for empty/invalid syntax, and always consumes input on nonempty slices. |
| `ansi_candidate_byte`, `ansi_candidate_scalar`, `ansi_block_has_controls`, `ansi_candidate_prefix` | The block filter detects whether a 16-byte block contains any byte at most 27. Only such blocks can contain candidate bytes; the scalar locator resolves false positives and checks the tail. The result is exactly the first LF, SO, SI, backspace or ESC, or the slice length. The caller still decides whether that candidate is actionable in context. |
| `mark_match_or_nth`, `mark_ansi`, `color_run`, `color_spans` | Marking touches exactly the designated cells and preserves the other fields. Maximal equal cell runs yield ordered, disjoint nonempty paint spans covering precisely the union of paintable cells, excluding the sentinel. Zero-width full-background markers are not included in that union. |
| `atoi`, `digits`, `csi_end`, `string_end`, `mouse_frame`, `offset_reply` | Decimal input either equals the mathematical signed `i32` value or produces the original fallback on malformed/out-of-range input. Digit and framing loops terminate and identify the first matching boundary. Successful mouse and cursor-report frames consume positive lengths within the input slice, with checked numeric parsing even for enormous fields. |
| `word_begin`, `word_end` | Given a match start inside the corresponding query fragment, the returned cursor is in bounds and the associated deletion range is valid, including the cursor after a forward deletion. |

The [glyph/event follow-up](pglyph.md) verifies the byte-level key decoder,
RGB and palette classification, and click-history updates. The
[view proofs](pview.md) cover SGR interpretation, ANSI extraction, list motion,
selection, query edits and additional preview/layout logic. Terminal I/O and
complete event classification are still outside the proofs.

## Call sites and trust boundaries

- `State::constrain`: `count` is the `Merger` length converted to `i32`, which is
  unchecked. Row counts come from the list window and are reduced by embedded
  header/prompt rows; the stated capacity bound is 65536. With wrapped/multiline
  items the proof assumes `0 <= gap <= 16383`, and bounded results from
  `CachedLineCounts`; the upper bound is enforced by `Decorations`, the lower one is not. The adapter's
  positive-limit result counts at least one row, and uses the supplied budget
  (or at most one content row for a zero/negative budget), plus the gap. The
  no-wrap `Chars::num_lines` path can return the negative budget as its clipped
  result; the contract explicitly allows this. A cached entry computed at a
  smaller budget has the same upper bound. We do *not* contract the overflow
  flag to be equivalent to the current limit: inserting an unclipped height
  plus gap can cache a result that does not fit that limit. The cache, row
  wrapping, and `Merger` lookups are not in Verus. The single-row path allows
  a nonpositive gap; a positive gap always selects the multi-row adapter.
- `PreviewScroll`: constructors return nonnegative header/body counts and
  `header + body` is the source line count when representable. Scrollbar callers
  pass a nonnegative/clamped offset, and `bottom > header` comes from a positive
  body track. `scroll_preview_by` first gets a clamped offset and checks for a
  scrollable body. Its signed step must fit `i32` before the clamp, and before
  cycle translation by the header; extraordinary source sizes/steps can violate
  those existing arithmetic conditions. Preview step counts and conversions of
  `lines.len()` are not checked by Verus. `evaluate_scroll_offset` supplies a
  nonnegative body height: its header size is either zero or strictly below
  the window height. The adapter streams the existing regex matches and the
  existing `parse_int` result; their lexical semantics are not assumed by the
  proof. The fold does not ask for later matches after the divisor.
- `fit_layout` supplies nonnegative terminal axes and fixed borders, and
  resolves size options to nonnegative integer components bounded by `i64::MAX`.
  Percentage evaluation remains the existing `f64` arithmetic/cast (not a
  real-arithmetic model of floating point). The proof of a nonnegative residual
  is conditional on fixed borders fitting, and all reserved minimum and border
  extents must fit `i32`. `calculate_size` supplies nonnegative allocations; a
  tiny layout can have a negative computed base, outside the stated theorem.
  `split_axis` callers supply the clamped preview size and available extent;
  when a configured minimum exceeds the extent, the existing layout can pass
  a larger span and the nonoverlap theorem does not apply. The view proof
  covers the horizontal stick-right column when the parent grants that extra
  column; the relocation of `Next` still has no complete fit theorem.
- Token sinks start empty. `TokenOutput` appends exactly the supplied byte
  fragment (or its existing decoded rune representation), records the supplied
  prefix, and returns `Chars::len`; the proof deliberately does not identify byte
  length with rune length. Literal `find_iter` yields ordered, nonoverlapping
  matches; adding `sep.len()` gives their nondecreasing ends. Regex ends are
  nondecreasing in the decoded view and mapped back through a nondecreasing
  origins table. Empty literal splitting still uses `utf8_chunks` independently.
- `OscSearch` implements the proved scanner's callback boundary with
  `memchr::memchr2(7, 27, tail)`. The only fact used is its documented first-match
  contract; the scanner test covers both terminators. The ordinary-byte skip
  checks exact candidates using the existing `as_chunks` slice contract; it
  does not discard lookbehind for backspace or reinterpret OSC payloads. No
  `assume_specification` or unchecked Verus declarations were added. Callback
  contracts are conditional interface requirements; production adapters are
  not claimed to be verified.
- `color_offsets` takes range endpoints from match/nth calculation and ANSI
  offsets. Valid styled spans must satisfy `0 <= begin <= end <= max_col`;
  `max_col` is the greatest end (or zero), and `cols` has exactly one additional
  sentinel. `Output::emit` is the real output callback: it appends precisely
  `[start,end)` when the group is active and nonempty, independent of their
  styling values. A marker at the last column still emits with a zero-width span.
  The direct matches-only fast path requires ordering/disjointness of its own
  input for that property. For callers constructing arbitrary `Item` offsets,
  the public function does not validate negative or reversed ranges in advance.
- Forward/backward query matches use nonempty production regexes on exactly
  the suffix/prefix at an already valid cursor; their only reported position
  is the count of chars before that match. This supplies `matched < fragment
  length`. Regex compilation and the broader editing state machine are not
  modeled; buffer edits have their own contracts in [view](pview.md). The
  input framing and `atoi` kernels have no caller preconditions.

## Checks

Temporarily changed the real bodies and observed failed verification:

- Input: `atoi` base nine, `csi_end` final byte excluded, `string_end` BEL
  excluded, `digits` shortened by one, `mouse_frame` length extended by one,
  `offset_reply` omitted the `R` from its reported length.
- Tokenizer: leading LF omitted, AWK split within whitespace, byte slice began
  at zero instead of the requested start, AWK dispatched a shortened field,
  offset split dispatched a shortened final field. The last two runs reported
  violated call contracts before their follow-up solver checks timed out.
- Preview/layout: allowed one extra body line, used the entire scrollbar track
  as the start budget, divided using total rather than numerator, added the
  expression's fractional displacement, subtracted the addend, subtracted the
  direction step, ignored occupied width, omitted spacing from the fitted
  residual, overlapped the split spans, and failed to account for the divider.
- Query: skipped the +1 after a matched character, separately in each direction.
- ANSI/color: allowed UTF-16 surrogate encodings, searched only three bytes for
  backspace, extended a BEL frame, returned an empty escape, used base nine for
  SGR digits, set the match rather than nth bit, cleared an ANSI assignment,
  grouped differences in background, and included the color sentinel.
- List: disallowed a clipped first item, moved outside the low bound, allocated
  one fewer row after the cursor, and omitted clamping to the last item.
- ANSI block skip: substituted a different control byte, reduced by maximum,
  shifted the reported scalar and block hits, and advanced the scanner one
  extra byte. Each mutation was checked against its own kernel contract.

ARM64 Rust 1.101 `-O` assembly spot check of standalone wrappers around the
before/after bodies (static instruction counts, not timing): CSI 58 → 32,
leading digits 14 → 13, terminal integer 143 → 36, SGR 59 → 44. The ordinary-byte
loop of the ANSI scanner has the same instruction count; overall scanner static
code grew (299 → 344 including inlined UTF-8 checks), removing real calls into
`from_utf8` and `Utf8Chunks::next`. The assembly harness used the same opaque
call to the OSC separator search in both builds; the production scanner retains
`memchr2`. These checks do not measure the full list, tokenizer, or rendering
call chains. The separate `kernel_ir` suite passed all three tests under Ohm.

No Go test assertion was removed or weakened. Core and TUI ordinary tests,
including the existing randomized ANSI scanner oracles, ran alongside 75
filter-mode comparisons with the reference binary (literal, regex, AWK and
empty delimiters; ANSI, Unicode and malformed byte inputs).

## Remaining unverified logic

The inventory below includes entry points that still wrap checked kernels but
also retain independent logic. The listed reasons describe the actual boundary,
not a claim that further extraction is impossible.

### `crates/sif-core/src/terminal/actions_change.rs`

Live bindings/options and event requests; the next-value helpers use unmodeled option iterators and string parsing.

- `next_value`, `do_change_action`, `apply_change`, `change_label`, `change_nth`, `change_with_nth`, `rotate_action_argument`

### `crates/sif-core/src/terminal/actions_exec.rs`

Placeholder expansion, process creation and event-loop mutations.

- `do_exec_action`, `capture`

### `crates/sif-core/src/terminal/actions_input.rs`

The real query/yank edits call the [view kernels](pview.md). Regex and Unicode match offsets, history, and event dispatch remain outside.

- `del_char`, `rubout`, `find_last_match`, `find_first_match`, `copy_slice`, `do_input_action`

### `crates/sif-core/src/terminal/actions_list.rs`

Focus changes and bulk selection version/cache updates involve merger snapshots. `move_page` now uses the [view kernels](pview.md) and the existing cached-row measurement contract.

- `do_list_action`, `set_raw`, `move_page`

### `crates/sif-core/src/terminal/actions_misc.rs`

Dispatch, mouse hit-testing and resize read mutable windows and terminal state. There is no rectangle-state invariant for these callbacks.

- `new`, `toggle`, `restore`, `do_misc_action`, `mouse_action`, `mouse_binding`, `move_prompt_cursor`
- `drag_preview`

### `crates/sif-core/src/terminal/actions_preview.rs`

Pane transitions, scheduling and following flags depend on asynchronous previews and mutable renderer state. The offset step and measured page computation have separate contracts.

- `do_preview_action`, `change_preview_window`, `flush_preview`, `update_preview_window`, `toggle_preview`, `update_layout`, `set_preview_offset`
- `scroll_preview_by`, `scroll_preview_page`

### `crates/sif-core/src/terminal/bench_support.rs`

Benchmark harness constructs complete terminal/executor state; it is not a separate production kernel.

- `new`, `render`, `wrap`, `expand`

### `crates/sif-core/src/terminal/event_loop.rs`

Worker permits, channels, locks, deadlines, and terminal I/O are not modeled. Binding and request queues have no proved transition invariant.

- `new`, `send`, `stop`, `wait_until`, `set_reading`, `run_spinner`, `drop`
- `suspend_process_group`, `same_override`, `eq`, `from`, `start_server`, `run_loop`, `init_terminal`
- `start_timers`, `read_keys`, `render_loop`, `notify_exit`, `start_signals`, `render_batch`, `redraw_label`
- `render_exit`, `run`, `process_iteration`, `receive_batch`, `prepare_batch`, `drain_more`, `finish_iteration`
- `req`, `snapshot_query`, `limited_input`, `search_pending`, `resume_list`, `actions_for`, `apply_input`
- `do_actions`, `do_action`, `apply_action`, `allow_action`, `dispatch_action`, `run_pending`, `finalize_input`
- `check_query`, `do_event`, `key_match`

### `crates/sif-core/src/terminal/exec.rs`

Process I/O, signals, fd lifetimes, OS strings and environment lookup/formatting; no verified model of side effects or placeholder expansion.

- `kill`, `register`, `wait`, `drop`, `run`, `take_printer`, `environ`
- `run_become`, `is_optional_window_env`, `environ_impl`, `add_click_header_word`, `add_click_footer_word`, `push_env`, `capture_pipe`
- `start_capture`, `finish_capture`, `drain_capture`, `cancel_background`, `dispatch_async`, `capture`, `close_tui`
- `redraw_screen`, `full_redraw`, `capture_line`, `capture_lines`, `capture_async`, `execute_command`, `environment_includes_live_input_and_clicked_words`
- `captured_output_preserves_bytes_and_trims_only_first_line`, `background_removes_files_and_reaps_child_before_releasing_slot`

### `crates/sif-core/src/terminal/interrupt.rs`

Cross-thread cancellation and platform signal delivery.

- `register`, `take`, `drop`, `classify`, `a_late_signal_worker_uses_the_execution_state_at_delivery`

### `crates/sif-core/src/terminal/layout.rs`

Floating-point resolution, role/border selection, and window lifecycle are outside the integer axis contracts. The [view proofs](pview.md) compose preview bands and content insets when they fit. Complete rectangle fit is not true unconditionally for tiny terminals or intentional edge overhangs.

- `get`, `get_mut`, `content`, `content_mut`, `input_id`, `new`, `ansi_label_printer`
- `draw`, `border_lines`, `border_columns`, `resolve_input_border_shape`, `input_border_faces_list`, `no_separator_for`, `evaluate_height`
- `initial_height_fn`, `calculate_size`, `primary_opts`, `visible_header_lines`, `extra_lines`, `adaptive_height`, `separator_length`
- `separated_by_border`, `border_facing_input`, `min_preview_size`, `input_height`, `compute_preview_size`, `fit_layout`, `window_layout`
- `has_header_window`, `has_header_lines_window`, `determine_header_lines_shape`, `measure_layout`, `copy_layout`, `adaptive_height_fn`, `update_adaptive_layout`
- `visible_header_lines_in_list`, `visible_input_lines_in_list`, `no_separator_line`, `needs_list_row`, `force_rerender_list`, `inline_meta_for`, `place_inline_section`
- `place_inline_stack`, `resize_windows`, `create_section_windows`, `update_preview_activity`, `max_fit_and_pad`, `print_label_at`, `print_label`

### `crates/sif-core/src/terminal/list.rs`

Merger ownership, timed wait/track state, and actual Chars/grapheme row measurement and caching are not modeled. The view contracts cover cursor moves and the run/singles selection map, not physical-row or draw-cache consistency.

- `new`, `single`, `as_ref`, `current_item`, `current_index`, `current_owned_item`, `is_current_item_match`
- `is_item_match`, `visit_lines`, `item_runes`, `get_scrollbar`, `num_item_lines`, `lines`, `bar_col`
- `wrap_cols`, `line_measure`, `clear_num_lines_cache`, `avg_num_lines`, `search_input`, `change_header`, `change_footer`
- `output`, `filter_selected`, `select_item`, `select_item_changed`, `deselect_item`, `deselect_item_changed`, `toggle_item`
- `current_focus`, `update_focus`, `unblock_track`, `unblock_wait`, `cancel_wait`, `list_held`, `wait_feedback`
- `constrain`, `vmove`, `vset`, `prompt_lines`, `max_items`, `section_lines`, `track_key_for`
- `block_wait`, `input`, `with_rendering_paused`, `update_count`, `update_header`, `update_progress`, `update_list`

### `crates/sif-core/src/terminal/mod.rs`

Shared terminal state and lifecycle, renderer, options, processes and channels. Query/spinner helpers additionally depend on string and display-width policy.

- `enabled`, `force`, `set`, `add`, `submit`, `is_terminal_event`, `key`
- `request`, `trim_query`, `may_trigger_preview`, `make_spinner`, `parse_spinner`, `new`, `with_tty`
- `defer_activation`, `start`, `request_quit`, `wait_for_commands`, `has_exited`, `lock`, `unlock`
- `relock`, `deref`, `test_terminal`, `deref_mut`

### `crates/sif-core/src/terminal/placeholder.rs`

Regex placeholder recognition, command quoting of OS bytes, and filesystem temp-file materialization.

- `parse_placeholder`, `has_preview_flags`, `exercise_placeholder_parser`, `as_ref`, `params`, `replace_placeholder_in_initial_command`, `replace_placeholder`
- `placeholder_params`, `placeholder_job`, `build_plus_list`, `trim_space`

### `crates/sif-core/src/terminal/preview.rs`

Preview processes, stream collection and invalidation use unspecified I/O; pane layout/variant choices use float options and mutable renderer ownership.

- `cancel`, `canceled`, `from_secondary`, `select`, `new`, `get`, `get_mut`
- `primary`, `split_mut`, `take_primary`, `secondary_preview`, `iter`, `iter_mut`, `ids`
- `index`, `index_mut`, `key`, `init`, `opts_for`, `active_opts`, `active_opts_mut`
- `cancel_preview`, `discard`, `has_previewer`, `should_run`, `has_preview_window`, `display`, `border_shape`
- `minimum_size`, `create_window`, `drag_position`, `drag_size`, `run`, `run_with`, `kill_command`
- `stop`, `preview_context`, `print_previews`, `print_preview_labels`, `preview_results_ready`, `need_preview_window`, `has_preview_window_on_right`
- `enqueue`, `refresh_preview`, `create_preview_windows`, `begin_preview_drag`

### `crates/sif-core/src/terminal/preview_render.rs`

Image/sixel and escape rendering need terminal pixel/grapheme metrics, callbacks, external regexes, and a model of window output. The later view proofs cover measured paging, header fit and the inner line-height loop; the outer subline stream and offset expression lexer remain unchecked.

- `make_image_border`, `find_pass_through`, `wrap_pass_through`, `is_safe_pass_through`, `is_image_pass_through`, `has_visible_content`, `contains_image`
- `image_columns`, `image_rows`, `extract_pass_throughs`, `has_text`, `parse_preview_line`, `parse_int`, `split_on_ind`
- `constrain`, `scrollable`, `scrollbar`, `preview_header_size`, `measure_preview_scroll`, `preview_page_lines`, `preview_line_height`
- `preview_text_lines`, `word_wrap_ansi_line`, `evaluate_scroll_offset`, `width`, `height`, `x`, `y`
- `move_to`, `move_and_clear`, `fill`, `cfill`, `pass_through`, `redraw_spinner`, `link_begin`
- `link_end`, `draw`, `render_preview_text`, `print_preview_wrap_sign`, `measure`, `preview_scroll`, `update_preview_scroll`
- `render_preview_spinner`, `render_preview_area`, `render_preview_scrollbar`, `print_preview`, `print_preview_delayed`

### `crates/sif-core/src/terminal/render.rs`

Display-width adapters, mutable renderer/window effects and draw caches remain outside the proofs; no proved frame or cache consistency invariant. See [view](pview.md) for trimming and ellipsis contracts.

- `new`, `display_width`, `display_width_with_prefix`, `display_width_without_escapes`, `trim_right`, `trim_right_from`, `display_width_with_limit`
- `trim_left`, `trim_left_reusing`, `overflow`, `process_tabs_str`, `process_tabs`, `trim_message`, `cell_width`
- `scalar_count`, `decode_runes`, `can_span_multi_lines`, `item_lines`, `line_measure`, `parse_prompt`, `move_to`
- `match_for_display`, `with_window`, `print_colored_string`, `print`, `print_spans`, `print_highlighted`, `draw_highlighted`
- `frozen_offsets`, `trim`, `print_header_impl`, `draw_section`, `in_list_window`, `mark_empty_line`, `mark_other_line`
- `render_bar`, `render_empty_line`, `gutter`, `render_gap_line`, `print_bar`, `print_item`, `draw_gutter`
- `draw_bar`, `update_prompt_offset`, `place_cursor`, `draw_rows`, `print_prompt`, `info_message`, `print_info_impl`
- `print_header`, `draw_header`, `print_footer`, `header_indent`, `header_indent_impl`, `print_list`, `flush`
- `print_info`, `print_all`

### `crates/sif-core/src/terminal/selection.rs`

The run/singles map, its mutations, and materialization are checked in [view](pview.md). Snapshot identity, the retain callback, and the final sorted iterator over real item references remain adapter responsibilities.

### `crates/sif-core/src/terminal/status.rs`

Shared state projection, object formatting and invalid input byte decoding remain outside the [JSON string theorem](pview.md).

- `dump_item`, `try_lock`, `dump_status`, `write_item`, `status_json`

### `crates/sif-core/src/ansi.rs`

SGR transitions, stripping and span ordering are checked in [view](pview.md). The non-SGR adapter still handles link acceptance, Arc identity and state changes; link serialization and actual callback effects are outside the proofs. `first` is the memchr adapter.

### `crates/sif-core/src/tokenizer.rs`

The decoded AWK and single-scalar literal paths pass rune spans to the existing
field-range selector. Multi-scalar literals use the verified offset splitter
and `memmem` on one encoding; the sink counts scalars between adjacent match
ends. Valid UTF-8 needles cannot match across scalar boundaries, which is the
adapter's slicing condition. Regex and raw byte needles retain the encoded
path. The ordinary parity test checks both storage modes, malformed input,
selected text and prefixes, and the resulting scores, offsets and positions.

Regex/Unicode origin mapping and empty-literal decode are outside the byte partition theorem. Range parsing and printing are covered by [the options proofs](popts.md). `push_field` and `next_end` are reviewed adapters. The [view field theorem](pview.md) connects join and append to the exact slices used by transform; the `Chars` ownership adapter remains unchecked.

- `is_full`, `is_awk`, `regex_matches`, `tokenize`
- `tokenize_decoded_fields`, `push_field`, `next_end`, `tokenize_impl`, `get_last_delimiter`, `strip_last_delimiter`, `join_tokens`
- `transform`

### `crates/sif-core/src/shellwords.rs`

See the shell-dialect counterexample. The [canonical POSIX case](popts.md)
is verified; the general scanner combines quote state with String,
environment lookups and optional subprocess substitution.

- `fmt`, `source`, `getenv`, `substitute`, `finish_word`, `parse`, `parse_with_envs`
- `replace_env`, `shell_run`

### `crates/sif-tui/src/light.rs`

Real terminal mode/cursor management, raw bytes, terminal I/O and termios resources. Height/reserve/position calculations are not connected to a verified renderer state.

- `invalidate`, `row`, `size`, `raw_size`, `write_raw`, `new_light_renderer`, `theme`
- `set_ambiguous_width`, `with_output`, `text`, `csi`, `set_sgr`, `invalidate_sgr`, `flush`
- `smcup`, `rmcup`, `update_terminal_size`, `max_height`, `make_space`, `reserve_height`, `move_to`
- `origin`, `hand_over`, `enable_modes`, `disable_modes`, `restore_terminal`, `default_theme`, `init`
- `resize`, `zoom`, `pause`, `resume`, `clear`, `refresh_windows`, `refresh`
- `close`, `pass_through`, `need_scrollbar_redraw`, `should_emit_resize_event`, `bell`, `hide_cursor`, `show_cursor`
- `top`, `max_x`, `max_y`, `new_window`, `drop`, `env_int`

### `crates/sif-tui/src/light_unix.rs`

Platform-specific syscalls, tty theme detection and fd handles are not modeled.

- `default_theme`, `stderr_rdev`, `termios`, `make_raw`, `restore`, `size`, `open_test_pty`

### `crates/sif-tui/src/light/input.rs`

The [event kernels](pglyph.md) prove bounds and classification for ready
frames, including UTF-8/Alt and click history. Mouse button interpretation,
reply multiplexing and deadline/I/O transitions remain outside the proof;
there is no full `get_char` buffer/cursor theorem.

- `cancel`, `stop`, `new`, `bench_parse`, `wait_readable`, `getch`, `get_bytes_internal`
- `get_bytes`, `esc_sequence`, `mouse_sequence`, `check_offset`, `query_offset`, `read_available`
- `read_rest`, `cancel_handle`, `get_char`, `same_geometry`, `still_arriving`
- `incomplete_escape`, `find_reply`, `query_terminal`
- `query_startup`, `query_startup_for`, `find_offset`

### `crates/sif-tui/src/light/window.rs`

Cursor mutation, glyph/color formatting, tab expansion, renderer methods,
and raw terminal effects are not proved end to end. The [event kernels](pglyph.md)
cover the next-row rule, the wrap transition, and the numeric SGR classification.

- `new`, `draw_h_line`, `outer_horizontal`, `vertical`, `draw_frame`, `fill_text`, `set_bg`
- `top`, `left`, `width`, `height`, `x`, `y`, `enclose_x`
- `enclose_y`, `draw_border`, `draw_h_border`, `draw_h_separator`, `paint_section_frame`, `refresh`, `finish_fill`
- `move_to`, `move_and_clear`, `print`, `cprint`, `fill`, `cfill`, `link_begin`
- `link_end`, `erase`, `erase_maybe`, `set_wrap_sign`, `csi_color`

### `crates/sif-core/src/result.rs`

- `color_offsets`: styling, link/marker emission, the matches-only fast path,
  and the Item ANSI adapter remain outside the shared cell-marking and
  run-to-span contracts.
