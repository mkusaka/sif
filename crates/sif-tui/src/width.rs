//! Width policy for the light renderer and the input parser's graphic predicate.

mod graphic;

pub(crate) use sif_util::width::{decode, rune_width, truncate_bytes as truncate};

pub(crate) fn is_graphic(c: char) -> bool {
    crate::kernels::graphic_member(graphic::GRAPHIC, u32::from(c))
}

#[cfg(test)]
#[test]
fn graphic_lookup_includes_endpoints_but_not_gaps() {
    use crate::kernels::graphic_member;
    let ranges = graphic::GRAPHIC;
    assert!(!graphic_member(&[], 0));
    for (i, &(lo, hi)) in ranges.iter().enumerate() {
        assert!(graphic_member(ranges, lo));
        assert!(graphic_member(ranges, hi));
        if i == 0 && lo > 0 || i > 0 && ranges[i - 1].1 + 1 < lo {
            assert!(!graphic_member(ranges, lo - 1));
        }
    }
    assert!(!graphic_member(ranges, u32::MAX));
    assert!(is_graphic('é'));
    assert!(!is_graphic('\n'));
}
