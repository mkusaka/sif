verified_kernel! {
    #[inline]
    fn pack_rank(a: u16, b: u16, c: u16, d: u16) -> [key: u64]
    by bit_vector
    requires []
    ensures [
        key as u16 == a,
        (key >> 16) as u16 == b,
        (key >> 32) as u16 == c,
        (key >> 48) as u16 == d,
        key == (a as u64 + 0x1_0000u64 * b as u64 + 0x1_0000_0000u64 * c as u64
            + 0x1_0000_0000_0000u64 * d as u64) as u64,
    ] {
        a as u64 | ((b as u64) << 16) | ((c as u64) << 32) | ((d as u64) << 48)
    }
}

use crate::result::RankedItem;

verified_kernel! {
    #[inline]
    fn radix_bucket(rank: RankedItem, shift: u32) -> [bucket: u8]
    requires [shift < 64]
    ensures [bucket == crate::lemmas_core::radix_digit(rank, shift)] {
        let [a, b, c, d] = rank.points;
        (pack_rank(a, b, c, d) >> shift) as u8
    }
}

verified_kernel! {
    #[inline]
    fn radix_count(src: &[RankedItem], shift: u32) -> [histogram: [usize; 256]]
    requires [shift < 64]
    ensures [
        forall |b: int| 0 <= b < 256 ==> #[trigger] histogram@[b] as int
            == crate::lemmas_core::radix_frequency(src@, shift, b, src.len() as int),
    ] {
        let mut count = [0usize; 256];
        verified_for!(rank in src.iter(), seen, invariant [
            shift < 64,
            forall |b: int| 0 <= b < 256 ==> #[trigger] count@[b] <= seen.index@,
            forall |b: int| 0 <= b < 256 ==> #[trigger] count@[b] as int ==
                crate::lemmas_core::radix_frequency(src@, shift, b, seen.index@),
        ] {
            let bucket = radix_bucket(*rank, shift) as usize;
            count[bucket] += 1;
        });
        count
    }
}

verified_kernel! {
    #[inline]
    fn radix_pass(src: &[RankedItem], dst: &mut [RankedItem], shift: u32) -> [written: bool]
    requires [shift < 64, src.len() > 0, old(dst).len() == src.len()]
    ensures [
        final(dst).len() == src.len(),
        !written ==> final(dst)@ == old(dst)@ && forall |i: int| 0 <= i < src.len() ==>
            #[trigger] crate::lemmas_core::radix_digit(src@[i], shift) ==
                crate::lemmas_core::radix_digit(src@[0], shift),
        written ==> forall |i: int| 0 <= i < src.len() ==> {
            let p = #[trigger] crate::lemmas_core::radix_position(src@, shift, i);
            0 <= p < src.len() && final(dst)@[p] == src@[i]
        },
    ] {
        let mut count = radix_count(src, shift);
        let first = radix_bucket(src[0], shift) as usize;
        if count[first] == src.len() {
            kernel_proof! {
                crate::lemmas_core::radix_uniform(src@, shift, first as int, src.len() as int);
            }
            return false;
        }
        let mut offset = 0;
        kernel_proof! { crate::lemmas_core::radix_cumulative(src@, shift, 0, 0, src.len() as int); }
        verified_for!(cell in count.iter_mut(), columns, invariant [
            columns.seq().len() == 256,
            offset as int == crate::lemmas_core::radix_before(src@, shift, columns.index@, src.len() as int),
            forall |k: int| 0 <= k < columns.index@ ==> *final(#[trigger] columns.seq()[k]) as int
                == crate::lemmas_core::radix_before(src@, shift, k, src.len() as int),
            forall |k: int| columns.index@ <= k < 256 ==> *(#[trigger] columns.seq()[k]) as int
                == crate::lemmas_core::radix_frequency(src@, shift, k, src.len() as int),
        ] {
            kernel_proof! {
                let b = columns.index@;
                crate::lemmas_core::radix_cumulative(src@, shift, b, b + 1, src.len() as int);
                assert(cell == columns.seq()[b]);
            }
            let n = *cell;
            *cell = offset;
            offset += n;
        });
        verified_for!(rank in src.iter(), seen, invariant [
            shift < 64,
            dst.len() == src.len(),
            forall |b: int| 0 <= b < 256 ==> #[trigger] count@[b] as int
                == crate::lemmas_core::radix_before(src@, shift, b, src.len() as int)
                    + crate::lemmas_core::radix_frequency(src@, shift, b, seen.index@),
            forall |i: int| 0 <= i < seen.index@ ==> {
                let p = #[trigger] crate::lemmas_core::radix_position(src@, shift, i);
                0 <= p < src.len() && dst@[p] == src@[i]
            },
        ] {
            let bucket = radix_bucket(*rank, shift) as usize;
            let index = &mut count[bucket];
            kernel_proof! {
                use crate::lemmas_core::{radix_digit, radix_position, radix_position_in_bucket, radix_position_order};
                let i = seen.index@;
                assert(0 <= i < src.len());
                assert(*rank == src@[i]);
                radix_position_in_bucket(src@, shift, i);
                assert(*index as int == radix_position(src@, shift, i));
                assert forall |j: int| 0 <= j < i implies
                    #[trigger] radix_position(src@, shift, j) != radix_position(src@, shift, i) by {
                    if radix_digit(src@[i], shift) < radix_digit(src@[j], shift) {
                        radix_position_order(src@, shift, i, j);
                    } else {
                        radix_position_order(src@, shift, j, i);
                    }
                }
            }
            dst[*index] = *rank;
            *index += 1;
        });
        true
    }
}

verified_kernel! {
    #[inline]
    fn explicit_ordinal(i: i64, n: i64) -> [ordinal: i64]
    requires [0 <= n]
    ensures [ordinal == crate::lemmas_core::ordinal(i, n)] {
        if i < 0 { i + n + 1 } else { i }
    }
}

verified_kernel! {
    // The signed interval may be inverted; callers slice only when it is nonempty.
    #[inline]
    fn field_bounds(begin: i64, end: i64, n: i64) -> [bounds: (i64, i64, i64)]
    requires [0 <= n]
    ensures [
        0 <= bounds.0,
        bounds.1 <= n,
        bounds.2 >= 0,
        forall |j: int| 0 <= j < n ==> (
            (bounds.0 <= j < bounds.1) ==
            #[trigger] crate::lemmas_core::field_selected(begin, end, n, j + 1)
        ),
        // An out-of-range singleton inherits the first token's prefix (if any).
        begin == end && begin != 0 &&
            !(1 <= crate::lemmas_core::ordinal(begin, n) <= n) ==> bounds.2 == 0,
        !(begin == end && begin != 0 && !(1 <= crate::lemmas_core::ordinal(begin, n) <= n)) ==>
            (bounds.2 as int == 0 && crate::lemmas_core::field_start(begin, n) <= 1 ||
             bounds.2 as int + 1 == crate::lemmas_core::field_start(begin, n)),
    ] {
        let (start, end, prefix_index) = if begin == 0 && end == 0 {
            (1, n, 0)
        } else if begin == end {
            let i = explicit_ordinal(begin, n);
            (i, i, if 1 <= i && i <= n { i - 1 } else { 0 })
        } else {
            let start = if begin == 0 { 1 } else { explicit_ordinal(begin, n) };
            let end = if end == 0 { n } else { explicit_ordinal(end, n) };
            (start, end, if start > 0 { start - 1 } else { 0 })
        };
        (start.max(1) - 1, end.min(n), prefix_index)
    }
}

verified_kernel! {
    #[inline]
    fn reverse_index(index: usize, count: usize) -> [reversed: usize]
    requires [index < count]
    ensures [reversed < count, reversed as int + index + 1 == count] {
        count - index - 1
    }
}

verified_kernel! {
    #[inline]
    fn pass_location(index: usize, start: usize, first: usize, width: usize) -> [location: (usize, usize)]
    requires [index as int + start < usize::MAX, width > 0]
    ensures [
        (location.0 == 0) == (index as int + start < first),
        location.0 == 0 ==> location.1 as int == index as int + start && location.1 < first,
        location.0 != 0 ==> location.1 < width &&
            first as int + (width as int * (location.0 as int - 1) + location.1) == index as int + start,
    ] {
        let absolute = index + start;
        if absolute < first {
            (0, absolute)
        } else {
            let rest = absolute - first;
            kernel_proof! {
                vstd::arithmetic::div_mod::lemma_fundamental_div_mod(rest as int, width as int);
            }
            (1 + rest / width, rest % width)
        }
    }
}

verified_kernel! {
    #[inline]
    fn bitmap_test<const N: usize>(bitmap: &[u64; N], i: usize) -> [set: bool]
    requires [i / 64 < N]
    ensures [set == crate::lemmas_core::word_bit(bitmap@[(i / 64) as int], (i % 64) as u32)] {
        let bit = (i % 64) as u32;
        let word = bitmap[i / 64];
        let set = word & (1u64 << bit) != 0;
        kernel_proof! { crate::lemmas_core::bitmap_read_bit(word, bit); }
        set
    }
}

verified_kernel! {
    #[inline]
    fn bitmap_write<const N: usize>(bitmap: &mut [u64; N], i: usize, set: bool) -> [unit: ()]
    requires [i / 64 < N]
    ensures [
        forall |j: int| 0 <= j < N && j != i / 64 ==>
            #[trigger] final(bitmap)@[j] == old(bitmap)@[j],
        forall |j: u32| j < 64 ==>
            #[trigger] crate::lemmas_core::word_bit(final(bitmap)@[(i / 64) as int], j) ==
                if j == (i % 64) as u32 { set }
                else { crate::lemmas_core::word_bit(old(bitmap)@[(i / 64) as int], j) },
    ] {
        let bit = (i % 64) as u32;
        let mask = 1u64 << bit;
        let word = &mut bitmap[i / 64];
        let original = *word;
        *word = if set { original | mask } else { original & !mask };
        kernel_proof! { crate::lemmas_core::bitmap_write_bit(original, bit, set, *word); }
    }
}

verified_kernel! {
    // Initial viewport clamp, before scroll margin adjustments.
    #[inline]
    fn list_viewport(offset: i32, cursor: i32, count: i32, visible: i32) -> [view: (i32, i32, i32)]
    requires [0 <= count, 0 <= cursor, cursor < count || count == 0 && cursor == 0, visible > 0]
    ensures [
        0 <= view.1 <= view.0 <= view.2,
        view.2 <= cursor < view.1 as int + visible,
        count > 0 ==> view.0 <= cursor < view.0 as int + visible,
        visible <= count ==> view.0 as int + visible <= count,
        count <= visible ==> view.0 == 0,
        // Keep the current offset when possible, moving only as far as necessary.
        view.1 <= offset <= view.2 ==> view.0 == offset,
        offset < view.1 ==> view.0 == view.1,
        offset > view.2 ==> view.0 == view.2,
    ] {
        let minimum = (cursor - visible + 1).max(0);
        let maximum = (count - visible).min(cursor).max(0);
        (offset.min(maximum).max(minimum), minimum, maximum)
    }
}

verified_kernel! {
    // Length and start of the scrollbar of a list, where items have `per_line`
    // lines on average. The products do not fit in 32 bits for long lists.
    #[inline]
    fn list_scrollbar(per_line: u32, total: u32, height: u32, offset: u32) -> [bar: (u32, u32)]
    by nonlinear_arith
    requires [per_line <= 0x10000, height <= 0x10000]
    ensures [
        // No bar if everything fits. Otherwise it is visible and within the track.
        height == 0 || total as int * per_line <= height ==> bar == (0u32, 0u32),
        height > 0 && total as int * per_line > height ==>
            1 <= bar.0 && bar.1 as int + bar.0 <= height,
        total == height ==> bar.1 == 0,
    ] {
        let rows = height as u64;
        let lines = total as u64 * per_line as u64;
        if rows == 0 || lines <= rows {
            (0, 0)
        } else {
            let share = rows * rows / lines;
            let length = if share > 1 { share } else { 1 };
            let start = (rows * per_line as u64 - length) * offset as u64 / (lines - rows);
            let last = rows - length;
            if total == height {
                (length as u32, 0)
            } else {
                (length as u32, if start < last { start as u32 } else { last as u32 })
            }
        }
    }
}
