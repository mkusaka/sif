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
