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
