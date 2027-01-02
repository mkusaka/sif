use vstd::prelude::*;

verus! {

// A row numbered by its one-based pattern prefix can earn at most 26 points
// per matched rune plus 10 extra for the doubled first bonus.
pub open spec fn row_ceiling(prefix: int) -> int {
    10 + 26 * prefix
}

pub open spec fn gap_delta(in_gap: bool) -> int {
    if in_gap { -1 } else { -3 }
}

pub open spec fn resets_chunk(raw: int, first: int, previous_run: int) -> bool {
    previous_run == 0 || (raw >= 8 && raw > first)
}

pub open spec fn match_gain(raw: int, first: int, previous_run: int) -> int {
    16 + if resets_chunk(raw, first, previous_run) {
        raw
    } else {
        vstd::math::max(4, vstd::math::max(raw, first))
    }
}

pub open spec fn matrix_slot(row: int, width: int, col: int, f0: int) -> int {
    row * width + (col - f0)
}

#[verifier::nonlinear]
pub proof fn matrix_slots_distinct(width: int, f0: int, r: int, c: int, s: int, d: int)
    requires
        0 < width,
        f0 <= c < f0 + width,
        f0 <= d < f0 + width,
        r != s || c != d,
    ensures matrix_slot(r, width, c, f0) != matrix_slot(s, width, d, f0),
{
    if r < s {
        assert((r + 1) * width <= s * width);
    } else if s < r {
        assert((s + 1) * width <= r * width);
    }
}

}
