// ir-assert's test-only wrapper uses an asm symbol reference and an exported name.
#![allow(unsafe_code)]

use ir_assert::assert_ir;

#[allow(dead_code, unused_imports)]
#[path = "../src/kernels.rs"]
mod kernels;

#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn ascii_prefix_and_rune_count_have_no_calls_or_panic_paths() {
    assert_ir!(
        no_panic & calls.len().eq(0) & allocas.len().eq(0),
        kernels::ascii_prefix,
        kernels::count_runes,
    );
}

#[test]
#[ignore = "rebuilds with LLVM IR; run with the pinned compiler"]
fn ascii_rune_blocks_do_not_check_each_lane() {
    // The scalar tail may be unrolled. Allow its branches, but not a second
    // unrolled loop of scalar loads and tests in place of the vector reduction.
    assert_ir!(
        no_panic & calls.len().eq(0) & allocas.len().eq(0) & instructions.len().le(65),
        kernels::runes_are_ascii,
    );
}
