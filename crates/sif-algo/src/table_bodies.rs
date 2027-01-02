verified_kernel! {
    #[inline]
    fn ascii_pair(case_sensitive: bool, b: u8) -> [pair: (char, char)]
    requires []
    ensures [
        pair.0 as u32 == b as u32,
        pair.1 as int == if !case_sensitive && b'a' <= b <= b'z' { b as int - 32 } else { b as int },
    ] {
        let upper = if !case_sensitive && b.is_ascii_lowercase() {
            b - 32
        } else {
            b
        };
        (b as char, upper as char)
    }
}

verified_constants! {
    // Below this cutoff, the case and normalization tables cannot turn a
    // non-ASCII rune into an ASCII needle. See the checks on both tables.
    pub(crate) const MIN_FOLD_CANDIDATE: char = '\u{c0}';
}

verified_kernel! {
    #[inline(always)]
    fn rune_candidate<const FOLD: bool>(c: char, a: char, b: char) -> [hit: bool]
    requires []
    ensures [hit == crate::lemmas_ptext::rune_candidate(c, a, b, FOLD)] {
        (c == a) | (c == b) | (FOLD & (c >= MIN_FOLD_CANDIDATE))
    }
}

verified_kernel! {
    #[inline]
    fn first_rune_pair_scalar<const FOLD: bool>(s: &[char], a: char, b: char, from: usize) -> [hit: Option<usize>]
    requires []
    ensures [
        hit.is_some() ==> from <= hit.unwrap() < s.len()
            && crate::lemmas_ptext::rune_candidate(s[hit.unwrap() as int], a, b, FOLD),
        forall|j: int| from <= j < s.len() && crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD)
            ==> hit.is_some() && hit.unwrap() <= j,
    ] {
        let tail = s.get(from..)?;
        verified_for!(item in tail.iter().enumerate(), seen, invariant [
            from <= s.len(),
            tail@ == s@.subrange(from as int, s.len() as int),
            forall|j: int| from <= j < from as int + seen.index@ ==> !crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD),
        ] {
            let (i, c) = item;
            kernel_proof! { assert(i == seen.index@ && *c == s@[from as int + i]); }
            if rune_candidate::<FOLD>(*c, a, b) {
                return Some(from + i);
            }
        });
        None
    }
}

verified_kernel! {
    #[inline]
    fn last_rune_pair_scalar<const FOLD: bool>(s: &[char], a: char, b: char, from: usize) -> [hit: Option<usize>]
    requires []
    ensures [
        hit.is_some() ==> from <= hit.unwrap() < s.len()
            && crate::lemmas_ptext::rune_candidate(s[hit.unwrap() as int], a, b, FOLD),
        forall|j: int| from <= j < s.len() && crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD)
            ==> hit.is_some() && j <= hit.unwrap(),
    ] {
        let tail = s.get(from..)?;
        let mut i = s.len();
        verified_for!(c in tail.iter().rev(), seen, invariant [
            from <= s.len(),
            tail@ == s@.subrange(from as int, s.len() as int),
            from <= i <= s.len(),
            s.len() as int - i == seen.index@,
            forall|j: int| i <= j < s.len() ==> !crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD),
        ] {
            i -= 1;
            kernel_proof! { assert(*c == s@[i as int]); }
            if rune_candidate::<FOLD>(*c, a, b) {
                return Some(i);
            }
        });
        None
    }
}

verified_kernel! {
    #[inline(always)]
    fn rune_chunk_hits<const FOLD: bool>(chunk: &[char; 8], a: char, b: char) -> [mask: u16]
    requires []
    ensures [
        mask < 256,
        forall|i: u16| i < 8 ==> (#[trigger] (mask >> i) & 1 == 1) ==
            crate::lemmas_ptext::rune_candidate(chunk@[i as int], a, b, FOLD),
    ] {
        // An eight-bit lane mask in a widened integer lets LLVM compare two
        // four-rune vectors and defer the bit packing until one of them hits.
        let mask = (rune_candidate::<FOLD>(chunk[0], a, b) as u16)
            | (rune_candidate::<FOLD>(chunk[1], a, b) as u16) << 1
            | (rune_candidate::<FOLD>(chunk[2], a, b) as u16) << 2
            | (rune_candidate::<FOLD>(chunk[3], a, b) as u16) << 3
            | (rune_candidate::<FOLD>(chunk[4], a, b) as u16) << 4
            | (rune_candidate::<FOLD>(chunk[5], a, b) as u16) << 5
            | (rune_candidate::<FOLD>(chunk[6], a, b) as u16) << 6
            | (rune_candidate::<FOLD>(chunk[7], a, b) as u16) << 7;
        kernel_proof! {
            use crate::lemmas_ptext::{rune_hit_mask, unpack_rune_hit_mask};
            let lanes = Seq::new(8, |i: int| crate::lemmas_ptext::rune_candidate(chunk@[i], a, b, FOLD));
            assert(mask == rune_hit_mask(lanes));
            unpack_rune_hit_mask(lanes, mask);
        }
        mask
    }
}

verified_kernel! {
    #[inline]
    fn first_rune_pair<const FOLD: bool>(s: &[char], a: char, b: char, from: usize) -> [hit: Option<usize>]
    requires []
    ensures [
        hit.is_some() ==> from <= hit.unwrap() < s.len()
            && crate::lemmas_ptext::rune_candidate(s[hit.unwrap() as int], a, b, FOLD),
        forall|j: int| from <= j < s.len() && crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD)
            ==> hit.is_some() && hit.unwrap() <= j,
    ] {
        let tail = s.get(from..)?;
        let (chunks, rest) = tail.as_chunks::<8>();
        let mut base = from;
        verified_for!(chunk in chunks.iter(), seen, invariant [
            base as int == from as int + 8 * seen.index@,
            from as int + 8 * chunks.len() + rest.len() == s.len(),
            forall|k: int| 0 <= k < chunks.len() ==> (#[trigger] chunks@[k])@ ==
                s@.subrange(from as int + 8*k, from as int + 8*k + 8),
            forall|j: int| from <= j < base ==> !crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD),
        ] {
            let mask = rune_chunk_hits::<FOLD>(chunk, a, b);
            let end = base + 8;
            kernel_proof! { assert(chunk@ == s@.subrange(base as int, end as int)); }
            if mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                kernel_proof! {
                    vstd::std_specs::bits::axiom_u16_trailing_zeros(mask);
                    assert(lane < 16 && (mask >> lane) & 1 == 1);
                    assert(lane < 8) by (bit_vector)
                        requires lane < 16, (mask >> lane) & 1 == 1, mask < 256;
                    assert((mask >> lane as u16) & 1 == 1);
                    assert forall|j: int| base <= j < base as int + lane
                        implies !crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD) by {
                        let k = (j - base) as u16;
                        assert(chunk@[k as int] == s@[j] && (mask >> k) & 1 == 0);
                    }
                }
                return Some(base + lane);
            }
            kernel_proof! {
                assert forall|j: int| base <= j < end implies !crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD) by {
                    let k = (j - base) as u16;
                    assert(chunk@[k as int] == s@[j] && (mask >> k) & 1 == 0);
                }
            }
            base = end;
        });
        let hit = first_rune_pair_scalar::<FOLD>(rest, a, b, 0);
        kernel_proof! {
            assert(rest@ == s@.subrange(base as int, s.len() as int));
            assert forall|j: int| from <= j < s.len() && crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD)
                implies hit.is_some() && base as int + hit.unwrap() <= j by {
                assert(rest@[j - base] == s@[j]);
            }
        }
        Some(base + hit?)
    }
}

verified_kernel! {
    #[inline]
    fn last_rune_pair<const FOLD: bool>(s: &[char], a: char, b: char, from: usize) -> [hit: Option<usize>]
    requires []
    ensures [
        hit.is_some() ==> from <= hit.unwrap() < s.len()
            && crate::lemmas_ptext::rune_candidate(s[hit.unwrap() as int], a, b, FOLD),
        forall|j: int| from <= j < s.len() && crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD)
            ==> hit.is_some() && j <= hit.unwrap(),
    ] {
        let tail = s.get(from..)?;
        let (chunks, rest) = tail.as_chunks::<8>();
        // A hit in the right-edge remainder beats one in any full chunk.
        let mut base = s.len() - rest.len();
        let hit = last_rune_pair_scalar::<FOLD>(rest, a, b, 0);
        kernel_proof! {
            assert(rest@ == s@.subrange(base as int, s.len() as int));
            assert forall|j: int| base <= j < s.len() && crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD)
                implies hit.is_some() && j <= base as int + hit.unwrap() by {
                assert(rest@[j - base] == s@[j]);
            }
        }
        if let Some(i) = hit {
            return Some(base + i);
        }
        verified_for!(chunk in chunks.iter().rev(), seen, invariant [
            base as int == from as int + 8 * (chunks.len() - seen.index@),
            from <= base <= s.len(),
            from as int + 8 * chunks.len() <= s.len(),
            forall|k: int| 0 <= k < chunks.len() ==> (#[trigger] chunks@[k])@ ==
                s@.subrange(from as int + 8*k, from as int + 8*k + 8),
            forall|j: int| base <= j < s.len() ==> !crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD),
        ] {
            let start = base - 8;
            let mask = rune_chunk_hits::<FOLD>(chunk, a, b);
            kernel_proof! { assert(chunk@ == s@.subrange(start as int, base as int)); }
            if mask != 0 {
                let zeros = mask.leading_zeros();
                kernel_proof! { vstd::std_specs::bits::axiom_u16_leading_zeros(mask); }
                let lane = (15 - zeros) as usize;
                kernel_proof! {
                    assert((mask >> lane as u16) & 1 != 0);
                    assert((mask >> lane as u16) & 1 == 1) by (bit_vector)
                        requires (mask >> lane as u16) & 1 != 0;
                    assert(lane < 8) by (bit_vector)
                        requires lane < 16, (mask >> lane as u16) & 1 == 1, mask < 256;
                    assert forall|j: int| start as int + lane < j < base
                        implies !crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD) by {
                        let k = (j - start) as u16;
                        assert(chunk@[k as int] == s@[j] && (mask >> k) & 1 == 0);
                    }
                }
                return Some(start + lane);
            }
            kernel_proof! {
                assert forall|j: int| start <= j < base implies !crate::lemmas_ptext::rune_candidate(#[trigger] s[j], a, b, FOLD) by {
                    let k = (j - start) as u16;
                    assert(chunk@[k as int] == s@[j] && (mask >> k) & 1 == 0);
                }
            }
            base = start;
        });
        None
    }
}

verified_kernel! {
    // Exact matching uses logical positions in reversed scan order.
    #[inline]
    fn next_folded_candidate(s: &[char], a: char, b: char, from: usize, forward: bool)
        -> [hit: Option<usize>]
    requires [from <= s.len()]
    ensures [
        hit.is_some() ==> from <= hit.unwrap() < s.len() && crate::lemmas_ptext::rune_candidate(
            s[crate::lemmas_ptext::rune_scan_index(hit.unwrap() as int, s.len() as int, forward)], a, b, true),
        forall |j: int| from <= j < s.len() && crate::lemmas_ptext::rune_candidate(
            #[trigger] s[crate::lemmas_ptext::rune_scan_index(j, s.len() as int, forward)], a, b, true)
            ==> hit.is_some() && hit.unwrap() <= j,
    ] {
        if forward {
            first_rune_pair::<true>(s, a, b, from)
        } else {
            let n = s.len();
            let prefix = &s[..n - from];
            let last = last_rune_pair::<true>(prefix, a, b, 0);
            kernel_proof! {
                assert forall |j: int| from <= j < n && crate::lemmas_ptext::rune_candidate(
                    #[trigger] s[n - 1 - j], a, b, true)
                    implies last.is_some() && n - 1 - last.unwrap() <= j by {
                    assert(prefix@[n - 1 - j] == s@[n - 1 - j]);
                }
            }
            let last = last?;
            Some(n - 1 - last)
        }
    }
}

macro_rules! ascii_scan {
    ($name:ident, $find:ident, $order:tt) => {
        verified_kernel! {
            #[inline]
            fn $name(s: &[char], case_sensitive: bool, b: u8, from: usize) -> [hit: Option<usize>]
            requires []
            ensures [
                hit.is_some() ==> from <= hit.unwrap() < s.len()
                    && crate::lemmas_ptext::ascii_match(s[hit.unwrap() as int], case_sensitive, b),
                forall|j: int| from <= j < s.len()
                    && #[trigger] crate::lemmas_ptext::ascii_match(s[j], case_sensitive, b)
                    ==> hit.is_some() && hit.unwrap() $order j,
            ] {
                let (a, alternate) = ascii_pair(case_sensitive, b);
                $find::<false>(s, a, alternate, from)
            }
        }
    };
}
ascii_scan!(index_ascii_rune, first_rune_pair, <=);
ascii_scan!(last_index_ascii_rune, last_rune_pair, >=);

macro_rules! scalar_scan {
    ($name:ident, $find:ident, $order:tt) => {
        verified_kernel! {
            #[inline]
            fn $name(s: &[char], needle: char, from: usize) -> [hit: Option<usize>]
            requires []
            ensures [
                hit.is_some() ==> from <= hit.unwrap() < s.len() && s[hit.unwrap() as int] == needle,
                forall|j: int| from <= j < s.len() && #[trigger] s[j] == needle
                    ==> hit.is_some() && hit.unwrap() $order j,
            ] {
                $find::<false>(s, needle, needle, from)
            }
        }
    };
}
scalar_scan!(index_rune, first_rune_pair, <=);
scalar_scan!(last_index_rune, last_rune_pair, >=);

verified_kernel! {
    #[inline]
    fn interval_entry<A, B>(table: &[(u32, u32, A, B)], cp: u32) -> [hit: Option<usize>]
    requires [crate::lemmas_ptext::disjoint_ranges(table@)]
    ensures [
        hit.is_some() ==> hit.unwrap() < table.len()
            && table[hit.unwrap() as int].0 <= cp <= table[hit.unwrap() as int].1,
        forall|j: int| 0 <= j < table.len() && (#[trigger] table[j]).0 <= cp <= table[j].1
            ==> hit == Some(j as usize),
    ] {
        if table.is_empty() {
            return None;
        }
        // Same conditional-move-friendly search as slice::partition_point.
        let mut size = table.len();
        let mut base = 0;
        kernel_while!([size > 1] invariant [
            1 <= size,
            base as int + size <= table.len(),
            crate::lemmas_ptext::disjoint_ranges(table@),
            forall|j: int| 0 <= j < base ==> (#[trigger] table[j]).0 <= cp,
            forall|j: int| base as int + size <= j < table.len() ==> cp < (#[trigger] table[j]).0,
        ] decreases [size] {
            let half = size / 2;
            let mid = base + half;
            let before = table[mid].0 <= cp;
            kernel_proof! {
                if before {
                    assert forall|j: int| 0 <= j < mid implies (#[trigger] table@[j]).0 <= cp by {
                        assert(table@[j].0 <= table@[j].1 < table@[mid as int].0);
                    }
                } else {
                    assert forall|j: int| mid <= j < table.len() implies cp < (#[trigger] table@[j]).0 by {
                        if mid < j { assert(table@[mid as int].0 <= table@[mid as int].1 < table@[j].0); }
                    }
                }
            }
            base = if before { mid } else { base };
            size -= half;
        });
        let end = base + (table[base].0 <= cp) as usize;
        if end == 0 {
            return None;
        }
        let i = end - 1;
        kernel_proof! {
            assert forall|j: int| 0 <= j < i implies (#[trigger] table@[j]).1 < cp by {
                assert(table@[j].1 < table@[i as int].0 <= cp);
            }
        }
        if cp <= table[i].1 { Some(i) } else { None }
    }
}

verified_kernel! {
    #[inline]
    fn paged_byte(pages: &[u8; 257], data: &[[u8; 256]; 10], cp: u32) -> [mapped: u8]
    requires [
        forall|j: int| 0 <= j < 257 ==> #[trigger] pages@[j] < 10,
        forall|j: int| 0 <= j < 256 ==> #[trigger] data@[0]@[j] == 0,
        pages@[256] == 0,
    ]
    ensures [
        cp >= 0x10000 ==> mapped == 0,
        cp < 0x10000 ==> mapped == data@[pages@[(cp as int / 256) as int] as int]@[(cp as int % 256) as int],
    ] {
        let page = pages[(cp >> 8).min(256) as usize];
        let index = cp & 255;
        kernel_proof! {
            assert((cp >> 8u32) == cp / 256u32) by (bit_vector);
            assert(index == cp % 256u32) by (bit_vector) requires index == cp & 255u32;
        }
        data[page as usize][index as usize]
    }
}

verified_kernel! {
    #[inline]
    fn normalize_at(pages: &[u8; 257], data: &[[u8; 256]; 10], r: char) -> [mapped: char]
    requires [
        forall|j: int| 0 <= j < 257 ==> #[trigger] pages@[j] < 10,
        forall|j: int| 0 <= j < 256 ==> #[trigger] data@[0]@[j] == 0,
        pages@[256] == 0,
    ]
    ensures [
        mapped == crate::lemmas_ptext::normalized(pages@, data@, r),
    ] {
        let b = paged_byte(pages, data, r as u32);
        if b == 0 { r } else { b as char }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_hits_are_directional_and_bound_to_the_suffix() {
        let s = ['A', 'q', 'a', 'A'];
        assert_eq!(ascii_pair(false, b'a'), ('a', 'A'));
        assert_eq!(ascii_pair(false, b'A'), ('A', 'A'));
        assert_eq!(ascii_pair(true, b'a'), ('a', 'a'));
        assert_eq!(ascii_pair(false, 0xff), ('ÿ', 'ÿ'));
        assert_eq!(first_rune_pair::<false>(&s, 'a', 'A', 1), Some(2));
        assert_eq!(last_rune_pair::<false>(&s, 'a', 'A', 1), Some(3));
        assert_eq!(index_ascii_rune(&s, false, b'a', 0), Some(0));
        assert_eq!(last_index_ascii_rune(&s, true, b'a', 0), Some(2));
        assert_eq!(index_rune(&s, 'A', 1), Some(3));
        assert_eq!(last_index_rune(&s, 'q', 2), None);
        assert_eq!(last_index_rune(&s, 'A', usize::MAX), None);
    }

    #[test]
    fn chunked_rune_search_matches_scalar_loops() {
        let alphabet = ['a', 'A', '界'];
        // Put every ternary eight-lane block between two miss regions. Vary
        // `from` to exercise each alignment, both tails and an empty suffix.
        let mut runes = ['x'; 25];
        for mut word in 0..3_u32.pow(8) {
            for rune in &mut runes[8..16] {
                *rune = alphabet[(word % 3) as usize];
                word /= 3;
            }
            for (a, b) in [
                ('a', 'A'),
                ('界', '界'),
                ('a', '界'),
                ('日', '日'),
                ('x', '界'),
            ] {
                for from in (0..=runes.len() + 1).chain([usize::MAX]) {
                    assert_eq!(
                        first_rune_pair::<false>(&runes, a, b, from),
                        first_rune_pair_scalar::<false>(&runes, a, b, from),
                        "first: {runes:?}, ({a}, {b}), {from}"
                    );
                    assert_eq!(
                        last_rune_pair::<false>(&runes, a, b, from),
                        last_rune_pair_scalar::<false>(&runes, a, b, from),
                        "last: {runes:?}, ({a}, {b}), {from}"
                    );
                }
            }
        }
    }

    #[test]
    fn chunked_fold_candidates_match_scalar_extrema() {
        let alphabet = ['\u{bf}', '\u{c0}', 'A'];
        let mut runes = ['x'; 25];
        for mut word in 0..3_u32.pow(8) {
            for rune in &mut runes[8..16] {
                *rune = alphabet[(word % 3) as usize];
                word /= 3;
            }
            for from in 0..=runes.len() {
                let hit = |&c: &char| matches!(c, 'a' | 'A') || c >= '\u{c0}';
                let first = runes[from..].iter().position(hit).map(|i| from + i);
                let last = runes[..runes.len() - from].iter().rposition(hit);
                assert_eq!(next_folded_candidate(&runes, 'a', 'A', from, true), first);
                assert_eq!(
                    next_folded_candidate(&runes, 'a', 'A', from, false),
                    last.map(|i| runes.len() - 1 - i)
                );
            }
        }
    }

    #[test]
    fn tables_handle_endpoints_holes_and_the_sentinel_page() {
        let table = [(2, 4, (), ()), (7, 9, (), ())];
        for (cp, hit) in [
            None,
            None,
            Some(0),
            Some(0),
            Some(0),
            None,
            None,
            Some(1),
            Some(1),
            Some(1),
            None,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(interval_entry(&table, cp as u32), hit);
        }
        assert_eq!(interval_entry::<(), ()>(&[], 0), None);
        let mut pages = [0; 257];
        let mut data = [[0; 256]; 10];
        pages[0xff] = 9;
        data[9][0x21] = b'A';
        assert_eq!(paged_byte(&pages, &data, 0xff21), b'A');
        assert_eq!(paged_byte(&pages, &data, 0x1ff21), 0);
        assert_eq!(paged_byte(&pages, &data, u32::MAX), 0);
        assert_eq!(normalize_at(&pages, &data, 'Ａ'), 'A');
        assert_eq!(normalize_at(&pages, &data, 'Ｚ'), 'Ｚ');
    }
}
