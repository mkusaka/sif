verified_kernel! {
    #[inline]
    fn mouse_sub(value: i32, offset: i32) -> [local: i32]
    requires []
    ensures [
        i32::MIN <= value as int - offset <= i32::MAX ==> local == value as int - offset,
        value as int - offset < i32::MIN ==> local as int == value as int - offset + 0x1_0000_0000int,
        value as int - offset > i32::MAX ==> local as int == value as int - offset - 0x1_0000_0000int,
    ] {
        value.wrapping_sub(offset)
    }
}

verified_kernel! {
    #[inline]
    fn modifier(c: u8) -> [index: Option<usize>]
    requires []
    ensures [
        index.is_some() <==> b'1' <= c <= b'9',
        index.is_some() ==> index.unwrap() < 8,
        b'1' <= c <= b'8' ==> index.unwrap() as int + b'1' == c,
        c == b'9' ==> index == Some(2usize),
    ] {
        match c {
            b'1'..=b'8' => Some((c - b'1') as usize),
            b'9' => Some(2),
            _ => None,
        }
    }
}

verified_kernel! {
    #[inline]
    fn window_contains(origin: i32, extent: i32, coordinate: i32) -> [contains: bool]
    requires [extent >= 0, origin as int + extent <= i32::MAX]
    ensures [contains <==> 0 <= coordinate as int - origin < extent] {
        let end = origin + extent;
        origin <= coordinate && coordinate < end
    }
}

verified_kernel! {
    #[inline]
    fn clear_columns(width: i32, x: i32) -> [columns: usize]
    requires [0 <= width, width as int - x <= i32::MAX]
    ensures [
        x >= width ==> columns == 0,
        x < width ==> x as int + columns == width && columns > 0,
    ] {
        (width - x).max(0) as usize
    }
}

verified_kernel! {
    #[inline]
    fn graphic_member(table: &[(u32, u32)], cp: u32) -> [found: bool]
    requires [crate::lemmas_ptext::graphic_ranges(table@)]
    ensures [found <==> exists|i: int| 0 <= i < table.len() && (#[trigger] table[i]).0 <= cp <= table[i].1] {
        if table.is_empty() {
            return false;
        }
        let mut size = table.len();
        let mut base = 0;
        kernel_while!([size > 1] invariant [
            1 <= size, base as int + size <= table.len(),
            crate::lemmas_ptext::graphic_ranges(table@),
            forall|j: int| 0 <= j < base ==> (#[trigger] table[j]).1 < cp,
            forall|j: int| base as int + size <= j < table.len() ==> cp <= (#[trigger] table[j]).1,
        ] decreases [size] {
            let half = size / 2;
            let mid = base + half;
            let before = table[mid].1 < cp;
            kernel_proof! {
                if before {
                    assert forall|j: int| 0 <= j < mid implies (#[trigger] table@[j]).1 < cp by {
                        assert(table@[j].1 < table@[mid as int].0 <= table@[mid as int].1);
                    }
                } else {
                    assert forall|j: int| mid <= j < table.len() implies cp <= (#[trigger] table@[j]).1 by {
                        if mid < j { assert(table@[mid as int].1 < table@[j].0 <= table@[j].1); }
                    }
                }
            }
            base = if before { mid } else { base };
            size -= half;
        });
        let i = base + (table[base].1 < cp) as usize;
        kernel_proof! {
            if i < table.len() {
                assert forall|j: int| i < j < table.len() implies cp < (#[trigger] table@[j]).0 by {
                    assert(cp <= table@[i as int].1 < table@[j].0);
                }
            }
        }
        i < table.len() && table[i].0 <= cp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_origin_and_offset_wrap_at_both_extremes() {
        assert_eq!(mouse_sub(1, 1), 0);
        assert_eq!(mouse_sub(-1, 1), -2);
        assert_eq!(mouse_sub(i32::MIN, 1), i32::MAX);
        assert_eq!(mouse_sub(i32::MAX, -1), i32::MIN);
    }

    #[test]
    fn only_csi_modifier_digits_map_into_the_navigation_table() {
        for c in 0..=u8::MAX {
            let expected = match c {
                b'1'..=b'8' => Some(usize::from(c - b'1')),
                b'9' => Some(2),
                _ => None,
            };
            assert_eq!(modifier(c), expected);
        }
    }

    #[test]
    fn window_edges_are_half_open_and_only_the_remainder_is_cleared() {
        assert!(!window_contains(-2, 0, -2));
        assert!(!window_contains(-2, 5, -3));
        assert!(window_contains(-2, 5, -2));
        assert!(window_contains(-2, 5, 2));
        assert!(!window_contains(-2, 5, 3));
        assert!(!window_contains(i32::MAX - 2, 2, i32::MAX));
        assert_eq!(clear_columns(5, -2), 7);
        assert_eq!(clear_columns(5, 2), 3);
        assert_eq!(clear_columns(5, 5), 0);
        assert_eq!(clear_columns(5, 6), 0);
    }
}
