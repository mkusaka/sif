// ir-assert's test-only wrapper uses an asm symbol reference and an exported name.
#![allow(unsafe_code)]

use ir_assert::assert_ir;

#[path = "../src/kernels.rs"]
mod kernels;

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

#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn slab_split_has_no_allocation_or_panic() {
    assert_ir!(
        no_panic & calls.len().eq(0) & allocas.len().eq(0),
        kernels::score_split,
    );
}
