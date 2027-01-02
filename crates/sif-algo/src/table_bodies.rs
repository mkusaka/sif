verified_kernel! {
    #[inline]
    fn ascii_pair(case_sensitive: bool, b: u8) -> [pair: (char, char)]
    requires []
    ensures [
        pair.0 as u32 == b as u32,
        pair.1 as int == if !case_sensitive && b'a' <= b <= b'z' { b as int - 32 } else { b as int },
    ] {
        let upper = if !case_sensitive && b >= b'a' && b <= b'z' {
            b - 32
        } else {
            b
        };
        (b as char, upper as char)
    }
}

verified_kernel! {
    #[inline]
    fn first_rune_pair(s: &[char], a: char, b: char, from: usize) -> [hit: Option<usize>]
    requires []
    ensures [
        hit.is_some() ==> from <= hit.unwrap() < s.len()
            && (s[hit.unwrap() as int] == a || s[hit.unwrap() as int] == b),
        forall|j: int| from <= j < s.len() && (#[trigger] s[j] == a || s[j] == b)
            ==> hit.is_some() && hit.unwrap() <= j,
    ] {
        let Some(tail) = s.get(from..) else { return None; };
        let mut i = 0;
        verified_for!(c in tail.iter(), seen, invariant [
            from <= s.len(),
            tail@ == s@.subrange(from as int, s.len() as int),
            i == seen.index@,
            forall|j: int| from <= j < from as int + i ==> #[trigger] s[j] != a && s[j] != b,
        ] {
            kernel_proof! { assert(*c == s@[from as int + i]); }
            if *c == a || *c == b {
                return Some(from + i);
            }
            i += 1;
        });
        None
    }
}

verified_kernel! {
    #[inline]
    fn last_rune_pair(s: &[char], a: char, b: char, from: usize) -> [hit: Option<usize>]
    requires []
    ensures [
        hit.is_some() ==> from <= hit.unwrap() < s.len()
            && (s[hit.unwrap() as int] == a || s[hit.unwrap() as int] == b),
        forall|j: int| from <= j < s.len() && (#[trigger] s[j] == a || s[j] == b)
            ==> hit.is_some() && j <= hit.unwrap(),
    ] {
        let Some(tail) = s.get(from..) else { return None; };
        let mut i = s.len();
        verified_for!(c in tail.iter().rev(), seen, invariant [
            from <= s.len(),
            tail@ == s@.subrange(from as int, s.len() as int),
            from <= i <= s.len(),
            s.len() as int - i == seen.index@,
            forall|j: int| i <= j < s.len() ==> #[trigger] s[j] != a && s[j] != b,
        ] {
            i -= 1;
            kernel_proof! { assert(*c == s@[i as int]); }
            if *c == a || *c == b {
                return Some(i);
            }
        });
        None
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
                $find(s, a, alternate, from)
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
                $find(s, needle, needle, from)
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
