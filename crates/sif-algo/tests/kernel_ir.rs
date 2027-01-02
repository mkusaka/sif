// ir-assert's test-only wrapper uses an asm symbol reference and an exported name.
#![allow(unsafe_code)]

use ir_assert::assert_ir;

#[allow(dead_code, unused_imports)]
#[path = "../src/kernels.rs"]
mod kernels;
#[path = "../src/runeindex.rs"]
mod runeindex;

// Explicitly spell out the specialised direction to compare with the unwrapped
// arithmetic. Neither the branch on direction nor a stack frame should survive.
#[inline(always)]
fn directional_index<const FORWARD: bool>(index: usize, len: usize) -> usize {
    kernels::index_at(index, len, FORWARD)
}

#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn index_direction_has_no_dispatch() {
    assert_ir!(
        no_panic & calls.len().eq(0) & allocas.len().eq(0) & branches.len().eq(0),
        directional_index::<true>,
        directional_index::<false>,
        |index: usize, _len: usize| index,
        |index: usize, len: usize| len - index - 1,
        kernels::reversed_span,
    );
}

#[inline(always)]
fn two_rune_cell(
    hit: bool,
    diag: (i16, i16),
    bonus: i16,
    previous_bonus: i16,
    left: i16,
    in_gap: bool,
) -> ((i16, i16), bool) {
    let mut in_gap = in_gap;
    let cell = kernels::score_cell(hit, diag, bonus, |_| previous_bonus, left, &mut in_gap);
    (cell, in_gap)
}

#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn scoring_and_matrix_address_have_no_dispatch_or_panic() {
    assert_ir!(
        no_panic & calls.len().eq(0) & allocas.len().eq(0),
        two_rune_cell,
        kernels::first_match_score,
        kernels::first_row,
        kernels::matrix_index,
    );
}

#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn slab_split_has_no_allocation_or_panic() {
    assert_ir!(
        no_panic & calls.len().eq(0) & allocas.len().eq(0),
        kernels::score_split,
    );
}

#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn rune_chunk_compares_all_lanes_together() {
    // A scalarized mask needs eight loads and per-lane compares and packing.
    // Leave LLVM room to change its vector packing without allowing that.
    assert_ir!(
        no_panic
            & calls.len().eq(0)
            & allocas.len().eq(0)
            & branches.len().eq(0)
            & instructions.len().le(22),
        kernels::text::rune_chunk_hits::<false>,
    );
    assert_ir!(
        no_panic
            & calls.len().eq(0)
            & allocas.len().eq(0)
            & branches.len().eq(0)
            & instructions.len().le(24),
        kernels::text::rune_chunk_hits::<true>,
    );
}

fn exact_without_candidates(text: &[u8]) -> Option<(usize, usize, i16)> {
    kernels::scans::exact_scan(text.len(), 1, true, |i, _| text[i] == b'x', |_| None, |_| 8)
}

#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn exact_exhaustion_does_not_visit_the_skipped_text() {
    // A no-hit search ends exact matching outright. Re-entering the old
    // per-position loop would leave a load, control flow and indexing checks.
    assert_ir!(
        no_panic
            & calls.len().eq(0)
            & allocas.len().eq(0)
            & branches.len().eq(0)
            & instructions.len().le(4),
        exact_without_candidates,
    );
}

#[allow(clippy::too_many_arguments)]
fn last_row(
    h: &mut [i16],
    c: &mut [i16],
    diag_h: &[i16],
    diag_c: &[i16],
    text: &[char],
    bonuses: &[i16],
    col: usize,
    needle: char,
    forward: bool,
) -> (i16, usize) {
    kernels::fill_v2_row::<true>(h, c, diag_h, diag_c, text, bonuses, col, needle, forward)
}

// Two failure calls are expected: slicing the bonuses on entry, and reading the
// first bonus of a consecutive run. A third would be a check in every cell.
#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn matrix_row_checks_bounds_outside_the_ordinary_cell() {
    assert_ir!(allocas.len().eq(0) & calls.len().le(2), last_row);
}
