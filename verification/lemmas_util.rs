use vstd::prelude::*;

verus! {

// Lowercase runs have inclusive ends and can leave holes between runs.
pub open spec fn disjoint_lowercase_runs(table: &[(u32, u32, u32, i32)]) -> bool {
    (forall|i: int| 0 <= i < table.len() ==> (#[trigger] table[i]).0 <= table[i].1)
    && (forall|i: int, j: int| 0 <= i < j < table.len() ==>
        (#[trigger] table[i]).1 < (#[trigger] table[j]).0)
}

// A packed width run ends at the next run's start (exclusive). The last
// covers every remaining code point.
pub open spec fn ordered_width_runs(table: &[u32]) -> bool {
    forall|i: int, j: int| 0 <= i < j < table.len() ==>
        ((#[trigger] table[i]) >> 7u32) < ((#[trigger] table[j]) >> 7u32)
}

}
