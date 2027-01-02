use super::*;
use crate::result::RankedItem;

#[test]
fn rank_key_keeps_all_lanes_in_priority_order() {
    let cases = [
        [0; 4],
        [1, 0, 0, 0],
        [u16::MAX, 0, 0, 0],
        [0, 1, 0, 0],
        [0, u16::MAX, 0, 0],
        [0, 0, 1, 0],
        [0, 0, u16::MAX, 0],
        [0, 0, 0, 1],
        [0x0123, 0x4567, 0x89ab, 0xcdef],
        [u16::MAX; 4],
    ];
    for points in cases {
        let key = RankedItem {
            points,
            ..RankedItem::default()
        }
        .sort_key();
        assert_eq!(
            key.to_le_bytes().as_slice(),
            points.map(u16::to_le_bytes).as_flattened()
        );
        for other in cases {
            let other_key = RankedItem {
                points: other,
                ..RankedItem::default()
            }
            .sort_key();
            assert_eq!(
                key.cmp(&other_key),
                points.iter().rev().cmp(other.iter().rev())
            );
        }
    }
}

#[test]
fn radix_pass_is_stable_and_skips_uniform_digits() {
    let src = [
        0xffff, 0x00ff, 0x0100, 0xffff, 0x0100, 0x00ff, 0x8001, 0x0001,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, p)| RankedItem {
        chunk: (i % 2) as u32,
        item: i as u32,
        points: [p; 4],
    })
    .collect::<Vec<_>>();
    let sentinel = RankedItem {
        item: u32::MAX,
        ..RankedItem::default()
    };
    for byte in 0..8 {
        let digit = |r: &RankedItem| r.points[byte / 2].to_le_bytes()[byte % 2];
        let mut histogram = [0; 256];
        for r in &src {
            histogram[digit(r) as usize] += 1;
        }
        assert_eq!(radix_count(&src, (byte * 8) as u32), histogram);
        let mut expected = src.clone();
        expected.sort_by_key(digit);
        let mut dst = vec![sentinel; src.len()];
        assert!(radix_pass(&src, &mut dst, (byte * 8) as u32));
        assert_eq!(dst, expected);
    }
    // At this shift both digits are zero despite different keys and payloads.
    let mut dst = [sentinel; 2];
    assert!(!radix_pass(&src[1..3], &mut dst, 63));
    assert_eq!(dst, [sentinel; 2]);
}

#[test]
fn field_bounds_match_one_based_ordinals_at_extremes() {
    let values = [i64::MIN, -4, -3, -2, -1, 0, 1, 2, 3, 4, i64::MAX];
    for n in [0, 1, 3, i64::MAX] {
        let ordinal = |i: i64| {
            if i >= 0 {
                i128::from(i)
            } else {
                i128::from(n) + 1 + i128::from(i)
            }
        };
        for begin in values {
            assert_eq!(i128::from(explicit_ordinal(begin, n)), ordinal(begin));
            for end in values {
                let (lo, hi, prefix) = field_bounds(begin, end, n);
                let a = if begin == 0 { 1 } else { ordinal(begin) };
                let z = if end == 0 {
                    i128::from(n)
                } else {
                    ordinal(end)
                };
                assert!(0 <= lo && hi <= n);
                for j in [0, 1, 2, n - 1] {
                    if (0..n).contains(&j) {
                        let p = i128::from(j) + 1;
                        assert_eq!((lo..hi).contains(&j), (a..=z).contains(&p));
                    }
                }
                let prefix_expected =
                    if begin == end && begin != 0 && !(1..=i128::from(n)).contains(&a) {
                        0
                    } else {
                        (a - 1).max(0)
                    };
                assert_eq!(i128::from(prefix), prefix_expected);
            }
        }
    }
}

#[test]
fn bitmap_operations_touch_only_the_requested_bit() {
    let initial = [0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210, 0];
    let bit_at = |a: &[u64; 3], i: usize| a[i / 64].to_le_bytes()[i % 64 / 8] >> (i % 8) & 1 == 1;
    for i in 0..192 {
        for set in [false, true] {
            let mut changed = initial;
            bitmap_write(&mut changed, i, set);
            for j in 0..192 {
                let expected = if i == j { set } else { bit_at(&initial, j) };
                assert_eq!(bit_at(&changed, j), expected, "write {i}, read {j}");
                assert_eq!(bitmap_test(&changed, j), expected, "write {i}, read {j}");
            }
        }
    }
}

#[test]
fn list_viewport_clamps_to_offsets_that_show_the_cursor() {
    for count in 0..=10i32 {
        for visible in 1..=12 {
            for cursor in 0..count.max(1) {
                let allowed: Vec<i32> = (0..=(count - visible).max(0))
                    .filter(|&i| i <= cursor && cursor < i + visible)
                    .collect();
                let min = allowed[0];
                let max = *allowed.last().unwrap();
                for offset in -3..=14 {
                    let closest = *allowed.iter().min_by_key(|&&i| i.abs_diff(offset)).unwrap();
                    assert_eq!(
                        list_viewport(offset, cursor, count, visible),
                        (closest, min, max)
                    );
                }
            }
        }
    }
    let last = i32::MAX - 1;
    assert_eq!(list_viewport(0, last, i32::MAX, 1), (last, last, last));
}
