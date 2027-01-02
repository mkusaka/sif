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
