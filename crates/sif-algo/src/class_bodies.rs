use super::{
    BONUS_BOUNDARY, MAX_BONUS,
    scans::{CharClass, class_bonus},
    text_search::interval_entry,
};
use CharClass::{Delimiter, Letter, Lower, NonWord, Number, Upper, White};

verified_constants! {
    pub(crate) const CLASS_COUNT: usize = 7;
    pub(crate) const CLASSES: [CharClass; CLASS_COUNT] = [White, NonWord, Delimiter, Lower, Upper, Letter, Number];
}

verified_kernel! {
    #[inline]
    fn ascii_classes(delimiters: &[u8]) -> [classes: [CharClass; 128]]
    requires []
    ensures [forall|i: int| 0 <= i < 128 ==> #[trigger] classes@[i]
        == crate::lemmas_pglyph::ascii_class(delimiters@, i as u8)] {
        let mut classes = [NonWord; 128];
        let mut i = 0;
        kernel_while!([i < 128] invariant [
            i <= 128,
            forall|j: int| 0 <= j < i ==> #[trigger] classes@[j]
                == crate::lemmas_pglyph::ascii_class(delimiters@, j as u8),
        ] decreases [128 - i] {
            classes[i] = match i as u8 {
                b'a'..=b'z' => Lower,
                b'A'..=b'Z' => Upper,
                b'0'..=b'9' => Number,
                b' ' | b'\t'..=b'\r' => White,
                b if delimiters.contains(&b) => Delimiter,
                _ => NonWord,
            };
            i += 1;
        });
        classes
    }
}

verified_kernel! {
    #[inline]
    fn class_bonuses(white: i16, delimiter: i16) -> [bonuses: [[i16; CLASS_COUNT]; CLASS_COUNT]]
    requires [
        crate::matching::BONUS_BOUNDARY <= white <= crate::matching::MAX_BONUS,
        crate::matching::BONUS_BOUNDARY <= delimiter <= crate::matching::MAX_BONUS,
    ]
    ensures [forall|p: int, c: int| 0 <= p < CLASS_COUNT && 0 <= c < CLASS_COUNT ==>
        #[trigger] bonuses@[p]@[c] == crate::lemmas_pv1::class_bonus_rule(CLASSES@[p], CLASSES@[c], white, delimiter)] {
        let mut bonuses = [[0; CLASS_COUNT]; CLASS_COUNT];
        let mut p = 0;
        kernel_while!([p < CLASS_COUNT] invariant [
            p <= CLASS_COUNT,
            crate::matching::BONUS_BOUNDARY <= white <= crate::matching::MAX_BONUS,
            crate::matching::BONUS_BOUNDARY <= delimiter <= crate::matching::MAX_BONUS,
            forall|i: int, j: int| 0 <= i < p && 0 <= j < CLASS_COUNT ==>
                #[trigger] bonuses@[i]@[j] == crate::lemmas_pv1::class_bonus_rule(CLASSES@[i], CLASSES@[j], white, delimiter),
        ] decreases [CLASS_COUNT - p] {
            let mut row = [0; CLASS_COUNT];
            let mut c = 0;
            kernel_while!([c < CLASS_COUNT] invariant [
                p < CLASS_COUNT, c <= CLASS_COUNT,
                crate::matching::BONUS_BOUNDARY <= white <= crate::matching::MAX_BONUS,
                crate::matching::BONUS_BOUNDARY <= delimiter <= crate::matching::MAX_BONUS,
                forall|j: int| 0 <= j < c ==> #[trigger] row@[j]
                    == crate::lemmas_pv1::class_bonus_rule(CLASSES@[p as int], CLASSES@[j], white, delimiter),
            ] decreases [CLASS_COUNT - c] {
                row[c] = class_bonus(CLASSES[p], CLASSES[c], white, delimiter);
                c += 1;
            });
            bonuses[p] = row;
            p += 1;
        });
        bonuses
    }
}

verified_kernel! {
    #[inline]
    fn unicode_category(table: &[(u32, u32, CharClass, CharClass)], c: char) -> [class: Option<CharClass>]
    requires [crate::lemmas_ptext::disjoint_ranges(table@)]
    ensures [
        class.is_some() ==> exists|i: int| 0 <= i < table.len() && (#[trigger] table@[i]).0 <= c as u32 <= table@[i].1,
        forall|i: int| 0 <= i < table.len() && (#[trigger] table@[i]).0 <= c as u32 <= table@[i].1 ==>
            class == Some(if (c as int - table@[i].0) % 2 == 0 { table@[i].2 } else { table@[i].3 }),
    ] {
        let cp = c as u32;
        let i = interval_entry(table, cp)?;
        let (lo, _, class, alternate) = table[i];
        kernel_proof! {
            let offset = (cp - lo) as u32;
            assert(offset & 1u32 == offset % 2u32) by (bit_vector);
        }
        Some(if (cp - lo) & 1 == 0 { class } else { alternate })
    }
}

verified_kernel! {
    #[inline]
    fn unicode_case(table: &[(u32, u32, i32, i32)], c: char, lower: bool) -> [result: char]
    requires [crate::lemmas_ptext::disjoint_ranges(table@), crate::lemmas_pglyph::case_table_valid(table@)]
    ensures [
        (forall|i: int| 0 <= i < table.len() ==> !( (#[trigger] table@[i]).0 <= c as u32 <= table@[i].1 )) ==> result == c,
        forall|i: int| 0 <= i < table.len() && (#[trigger] table@[i]).0 <= c as u32 <= table@[i].1 ==>
            result as int == crate::lemmas_pglyph::case_target(table@[i], c as int, lower),
    ] {
        let cp = c as u32;
        let Some(i) = interval_entry(table, cp) else { return c; };
        let (lo, _, upper_delta, lower_delta) = table[i];
        let delta = if lower { lower_delta } else { upper_delta };
        kernel_proof! {
            use crate::lemmas_pglyph::*;
            assert(case_range_valid(table@[i as int], cp as int, lower));
        }
        let mapped = if delta == 0x110000 {
            // Alternating uppercase/lowercase pairs.
            let d = cp - lo;
            let even = d & !1;
            let parity = lower as u32;
            kernel_proof! {
                assert((d & !1u32) == d - d % 2u32) by (bit_vector);
                assert(even as int == d as int - d as int % 2);
                assert(parity == if lower { 1u32 } else { 0u32 });
                assert(lo as int + even + parity == crate::lemmas_pglyph::case_target(table@[i as int], cp as int, lower));
            }
            lo + even + parity
        } else {
            (cp as i32 + delta) as u32
        };
        kernel_proof! { assert(mapped as int == crate::lemmas_pglyph::case_target(table@[i as int], cp as int, lower)); }
        char::from_u32(mapped).expect("valid Unicode case mapping")
    }
}

verified_kernel! {
    #[inline]
    fn normalize_all(runes: &[char], pages: &[u8; 257], data: &[[u8; 256]; 10]) -> [result: Vec<char>]
    requires [
        forall|j: int| 0 <= j < 257 ==> #[trigger] pages@[j] < 10,
        forall|j: int| 0 <= j < 256 ==> #[trigger] data@[0]@[j] == 0,
        pages@[256] == 0,
    ]
    ensures [
        result@.len() == runes.len(),
        forall|i: int| 0 <= i < runes.len() ==> #[trigger] result@[i] == crate::lemmas_ptext::normalized(pages@, data@, runes@[i]),
    ] {
        let mut result = Vec::with_capacity(runes.len());
        verified_for!(c in runes.iter(), seen, invariant [
            result@.len() == seen.index@,
            forall|i: int| 0 <= i < seen.index@ ==> #[trigger] result@[i] == crate::lemmas_ptext::normalized(pages@, data@, runes@[i]),
            forall|j: int| 0 <= j < 257 ==> #[trigger] pages@[j] < 10,
            forall|j: int| 0 <= j < 256 ==> #[trigger] data@[0]@[j] == 0,
            pages@[256] == 0,
        ] {
            kernel_proof! { assert(*c == runes@[seen.index@]); }
            result.push(super::text_search::normalize_at(pages, data, *c));
        });
        result
    }
}

verified_constants! {
    /// The scoring tables for one invocation, independent of other schemes.
    #[derive(Clone, Debug)]
    pub struct Scheme {
        pub(crate) white: i16,
        pub(crate) initial: CharClass,
        pub(crate) ascii: [CharClass; 128],
        pub(crate) bonuses: [[i16; CLASS_COUNT]; CLASS_COUNT],
    }
}

verified_kernel! {
    // Verus can inspect the contents of array expressions, but not byte strings.
    #[allow(clippy::byte_char_slices)]
    #[inline]
    fn new_scheme(name: &[u8], windows: bool) -> [scheme: Option<Scheme>]
    requires []
    ensures [
        scheme.is_some() == crate::lemmas_pglyph::scheme_config(name@, windows).is_some(),
        scheme.is_some() ==> {
            let (white, delimiter, initial, ds) = crate::lemmas_pglyph::scheme_config(name@, windows).unwrap();
            let s = scheme.unwrap();
            &&& s.white == white && s.initial == initial
            &&& forall|i: int| 0 <= i < 128 ==> #[trigger] s.ascii@[i] == crate::lemmas_pglyph::ascii_class(ds, i as u8)
            &&& forall|p: int, c: int| 0 <= p < CLASS_COUNT && 0 <= c < CLASS_COUNT ==>
                #[trigger] s.bonuses@[p]@[c] == crate::lemmas_pv1::class_bonus_rule(CLASSES@[p], CLASSES@[c], white, delimiter)
        },
    ] {
        let standard: &[u8] = &[b'/', b',', b':', b';', b'|'];
        let unix: &[u8] = &[b'/'];
        let dos: &[u8] = &[b'/', b'\\'];
        let (white, delimiter, initial, delimiters) = match name {
            [b'd', b'e', b'f', b'a', b'u', b'l', b't'] => (MAX_BONUS, BONUS_BOUNDARY + 1, White, standard),
            [b'p', b'a', b't', b'h'] => (BONUS_BOUNDARY, BONUS_BOUNDARY + 1, Delimiter,
                if windows { dos } else { unix }),
            [b'h', b'i', b's', b't', b'o', b'r', b'y'] => (BONUS_BOUNDARY, BONUS_BOUNDARY, White, standard),
            _ => return None,
        };
        kernel_proof! {
            let (_, _, _, ds) = crate::lemmas_pglyph::scheme_config(name@, windows).unwrap();
            assert(delimiters@ =~= ds);
        }
        let ascii = ascii_classes(delimiters);
        let bonuses = class_bonuses(white, delimiter);
        Some(Scheme { white, initial, ascii, bonuses })
    }
}

verified_kernel! {
    #[inline]
    fn scorer_class(scheme: &Scheme, table: &[(u32, u32, CharClass, CharClass)], c: char) -> [class: CharClass]
    requires [crate::lemmas_ptext::disjoint_ranges(table@)]
    ensures [
        (c as int) < 128 ==> class == scheme.ascii@[c as int],
        forall|i: int| c as int >= 128 && 0 <= i < table.len() && (#[trigger] table@[i]).0 <= c as u32 <= table@[i].1
            ==> class == if (c as int - table@[i].0) % 2 == 0 { table@[i].2 } else { table@[i].3 },
        c as int >= 128 && (forall|i: int| 0 <= i < table.len() ==> !((#[trigger] table@[i]).0 <= c as u32 <= table@[i].1)) ==>
            class == if vstd::std_specs::char::is_white_space(c) { White } else { NonWord },
    ] {
        if c.is_ascii() {
            scheme.ascii[c as usize]
        } else if let Some(class) = unicode_category(table, c) {
            class
        } else if c.is_whitespace() {
            White
        } else {
            NonWord
        }
    }
}

macro_rules! rune_find {
    ($name:ident, $ascii:ident, $scalar:ident, $forward:literal) => {
        verified_kernel! {
            #[inline]
            fn $name(runes: &[char], sensitive: bool, needle: char, from: usize) -> [found: Option<usize>]
            requires []
            ensures [crate::lemmas_pv1::find_answer(crate::lemmas_pglyph::rune_hit(runes@, sensitive),
                needle, from, runes.len(), found, $forward)] {
                if needle.is_ascii() {
                    super::runeindex::$ascii(runes, sensitive, needle as u8, from)
                } else {
                    super::runeindex::$scalar(runes, needle, from)
                }
            }
        }
    };
}

rune_find!(first_rune_finder, index_ascii_rune, index_rune, true);
rune_find!(
    last_rune_finder,
    last_index_ascii_rune,
    last_index_rune,
    false
);

use super::scans::fuzzy_index;

verified_kernel! {
    #[inline]
    fn rune_fuzzy_index(runes: &[char], pattern: &[char], case_sensitive: bool) -> [out: Option<std::ops::Range<usize>>]
    requires []
    ensures [
        out.is_none() <==> pattern.len() == 0 || !crate::lemmas_pv1::feasible(crate::lemmas_pv1::key_relation(
            |p: usize| pattern@[p as int], crate::lemmas_pglyph::rune_hit(runes@, case_sensitive)),
            0, runes.len() as int, pattern.len() as int),
        out.is_some() ==> {
            let s = out.unwrap();
            let r = crate::lemmas_pv1::key_relation(|p: usize| pattern@[p as int], crate::lemmas_pglyph::rune_hit(runes@, case_sensitive));
            &&& s.start < s.end <= runes.len()
            &&& forall|a: Seq<int>| a.len() == pattern.len() && #[trigger] crate::lemmas_pv1::alignment(r, 0, runes.len() as int, a)
                ==> s.start <= a[0] && crate::lemmas_pv1::endpoint(a, 0) <= s.end
        },
    ] {
        let first = scan_closure!(|c: char, from: usize| -> [hit: Option<usize>]
            requires [true]
            ensures [crate::lemmas_pv1::find_answer(crate::lemmas_pglyph::rune_hit(runes@, case_sensitive), c, from, runes.len(), hit, true)] {
                first_rune_finder(runes, case_sensitive, c, from)
            });
        let last = scan_closure!(|c: char, from: usize| -> [hit: Option<usize>]
            requires [true]
            ensures [crate::lemmas_pv1::find_answer(crate::lemmas_pglyph::rune_hit(runes@, case_sensitive), c, from, runes.len(), hit, false)] {
                last_rune_finder(runes, case_sensitive, c, from)
            });
        scan_call!(fuzzy_index(runes.len(), pattern, first, last) ghost [
            Ghost(crate::lemmas_pglyph::rune_hit(runes@, case_sensitive)),
            Ghost(crate::lemmas_pv1::key_relation(|p: usize| pattern@[p as int], crate::lemmas_pglyph::rune_hit(runes@, case_sensitive)))
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rune_finders_bound_every_case_pair_and_exact_non_ascii_match() {
        let text = ['x', 'A', 'É', 'a', 'É'];
        assert_eq!(first_rune_finder(&text, false, 'a', 0), Some(1));
        assert_eq!(last_rune_finder(&text, false, 'a', 2), Some(3));
        assert_eq!(first_rune_finder(&text, true, 'a', 0), Some(3));
        assert_eq!(last_rune_finder(&text, false, 'é', 0), None);
        assert_eq!(rune_fuzzy_index(&text, &['a', 'É'], false), Some(0..5));
        assert_eq!(rune_fuzzy_index(&text, &['a', 'É'], true), Some(2..5));
        assert_eq!(rune_fuzzy_index(&text, &['a', 'é'], false), None);
    }

    #[test]
    fn tables_keep_parity_holes_and_transition_scores() {
        assert!(new_scheme(b"Default", false).is_none());
        let windows = new_scheme(b"path", true).unwrap();
        let unix = new_scheme(b"path", false).unwrap();
        assert_eq!(windows.ascii[b'\\' as usize], Delimiter);
        assert_eq!(unix.ascii[b'\\' as usize], NonWord);
        let categories = [(0x100, 0x101, Upper, Lower)];
        assert_eq!(scorer_class(&unix, &categories, 'ā'), Lower);
        assert_eq!(scorer_class(&unix, &categories, '\u{2003}'), White);
        assert_eq!(scorer_class(&unix, &categories, '🧪'), NonWord);
        assert_eq!(scorer_class(&unix, &categories, '/'), Delimiter);
        let ascii = ascii_classes(b"a0 \x2f");
        assert_eq!(ascii[b'a' as usize], Lower);
        assert_eq!(ascii[b'0' as usize], Number);
        assert_eq!(ascii[b' ' as usize], White);
        assert_eq!(ascii[b'/' as usize], Delimiter);
        assert_eq!(ascii[b':' as usize], NonWord);
        for (white, delimiter) in [(10, 9), (8, 9), (8, 8)] {
            let matrix = class_bonuses(white, delimiter);
            for (i, prev) in CLASSES.into_iter().enumerate() {
                for (j, current) in CLASSES.into_iter().enumerate() {
                    assert_eq!(matrix[prev as usize][current as usize], matrix[i][j]);
                    assert_eq!(matrix[i][j], class_bonus(prev, current, white, delimiter));
                }
            }
        }
        assert_eq!(
            unicode_category(&[(0x100, 0x101, Upper, Lower)], 'ā'),
            Some(Lower)
        );
        assert_eq!(
            unicode_case(&[(0x100, 0x101, 0x110000, 0x110000)], 'ā', false),
            'Ā'
        );
        assert_eq!(
            unicode_case(&[(0x100, 0x101, 0x110000, 0x110000)], 'Ā', true),
            'ā'
        );
        assert_eq!(
            unicode_case(&[(0x100, 0x101, 0x110000, 0x110000)], 'Ē', true),
            'Ē'
        );
        let mut pages = [0; 257];
        pages[0xff] = 9;
        let mut data = [[0; 256]; 10];
        data[9][0x21] = b'A';
        assert_eq!(
            normalize_all(&['Ａ', 'x', '𐐀', 'Ａ'], &pages, &data),
            ['A', 'x', '𐐀', 'A']
        );
    }
}
