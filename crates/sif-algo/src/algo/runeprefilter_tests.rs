//! Differential and whole-Unicode checks for the rune-array prefilter.

use super::{tests::random, *};
use crate::{
    normalize::normalize_unchecked,
    normalize_runes,
    runeindex::{index_ascii_rune, index_rune, last_index_ascii_rune, last_index_rune},
};
use sif_util::chars::{runes_to_chars, to_chars};

fn scalars(start: u32) -> impl Iterator<Item = char> {
    (start..=0x10ffff).filter_map(char::from_u32)
}

#[test]
fn unicode_tables_match_go_15() {
    // Regenerate with: go run verification/go-unicode/main.go
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    let update = |hash: u64, n: u32| (hash ^ u64::from(n)).wrapping_mul(0x0100_0000_01b3);
    let (mut lower, mut upper, mut class) = (OFFSET, OFFSET, OFFSET);
    for c in scalars(0) {
        lower = update(lower, to_lower(c) as u32);
        upper = update(upper, to_upper(c) as u32);
        let id = match category(c) {
            Some(Lower) => 1,
            Some(Upper) => 2,
            Some(Number) => 3,
            Some(CharClass::Letter) => 4,
            None => 0,
            Some(other) => panic!("unexpected category {other:?} for {c:?}"),
        };
        class = update(class, id);
    }
    assert_eq!(lower, 0x6cb4_860d_cb97_926d);
    assert_eq!(upper, 0x7369_3492_3ace_8e04);
    assert_eq!(class, 0x50f5_dca2_2293_bf9b);
}

fn fold_for_test(scheme: &Scheme, r: char, normalize: bool) -> char {
    let r = if scheme.class(r) == Upper {
        to_lower(r)
    } else {
        r
    };
    if normalize { normalize_rune(r) } else { r }
}

#[test]
fn test_may_fold_to_ascii_is_superset() {
    let scheme = Scheme::default();
    for r in scalars(128) {
        for normalize in [true, false] {
            assert!(
                !fold_for_test(&scheme, r, normalize).is_ascii() || may_fold_to_ascii(r),
                "{r:?} folds to ASCII (normalize={normalize}) without being flagged"
            );
        }
    }
}

const MAJOR: [(&str, u32, u32); 15] = [
    ("Cyrillic", 0x0400, 0x04ff),
    ("Greek", 0x0370, 0x03ff),
    ("Hebrew", 0x0590, 0x05ff),
    ("Arabic", 0x0600, 0x06ff),
    ("Thai", 0x0e00, 0x0e7f),
    ("Devanagari", 0x0900, 0x097f),
    ("CJK", 0x4e00, 0x9fff),
    ("Hangul", 0xac00, 0xd7a3),
    ("kana", 0x3040, 0x30ff),
    ("box drawing", 0x2500, 0x257f),
    ("emoji", 0x1f300, 0x1faff),
    ("Greek Extended", 0x1f00, 0x1fff),
    ("General Punctuation", 0x2000, 0x206f),
    ("Currency Symbols", 0x20a0, 0x20cf),
    ("CJK Symbols", 0x3000, 0x303f),
];

#[test]
fn test_may_fold_to_ascii_excludes_major_scripts() {
    for (name, lo, hi) in MAJOR {
        for r in (lo..=hi).filter_map(char::from_u32) {
            assert!(
                !may_fold_to_ascii(r),
                "{name} {r:?} should not be flagged foldable"
            );
        }
    }
}

#[test]
fn test_index_ascii_rune_matches_reference() {
    let mut rng = random(3);
    let alphabet = [
        'a', 'A', 'e', 'E', '/', '1', '\u{0165}', 'é', '一', '한', '🎉', '\u{0141}', '\u{2f65}',
    ];
    for trial in 0..20_000 {
        let n = rng(24);
        let runes: Vec<_> = (0..n).map(|_| alphabet[rng(alphabet.len())]).collect();
        let b = b"aeAE/1"[rng(6)];
        let cs = rng(2) == 0;
        let from = if n == 0 { 0 } else { rng(n) };
        let matches = |i: &usize| {
            let c = runes[*i] as u32;
            c == b.into() || (!cs && b.is_ascii_lowercase() && c == u32::from(b - 32))
        };
        assert_eq!(
            index_ascii_rune(&runes, cs, b, from),
            (from..n).find(matches),
            "trial {trial}, {runes:?}, cs={cs}, {b}, {from}"
        );
        assert_eq!(
            last_index_ascii_rune(&runes, cs, b, from),
            (from..n).rev().find(matches),
            "trial {trial}, {runes:?}, cs={cs}, {b}, {from}"
        );
    }
}

#[test]
fn fuzzy_prefilter_keeps_one_predecessor_and_the_last_suffix_hit() {
    for text in [
        to_chars("--a-b--b-zzzz"),
        runes_to_chars("界界a界b界界b界".chars().collect::<Vec<_>>()),
    ] {
        assert_eq!(
            ascii_fuzzy_index(&text, &['a', 'b'], true, false),
            Some(1..8)
        );
        assert_eq!(ascii_fuzzy_index(&text, &['a'], true, false), Some(1..3));
    }
    // The final uppercase rune extends the scope only in ignore-case mode.
    let case = to_chars("--a-b--B");
    assert_eq!(
        ascii_fuzzy_index(&case, &['a', 'b'], true, false),
        Some(1..5)
    );
    assert_eq!(
        ascii_fuzzy_index(&case, &['a', 'b'], false, false),
        Some(1..8)
    );
    // An accent elsewhere in the input cannot change where an uncased CJK rune matches.
    let mixed = to_chars("é界丁界zzz");
    assert_eq!(
        ascii_fuzzy_index(&mixed, &['界', '界'], true, false),
        Some(0..4)
    );
    let repeated = to_chars("--a-a");
    assert_eq!(
        ascii_fuzzy_index(&repeated, &['a', 'a', 'a'], true, false),
        None
    );
}

#[test]
fn folded_prefilter_rejects_missing_and_out_of_order_runes() {
    let query = Query {
        case_sensitive: false,
        normalize: true,
        forward: true,
        with_pos: false,
        pattern: &['a', 'e'],
    };
    for (text, expected) in [("ÅxÉ", true), ("Åxï", false), ("ÉxÅ", false)] {
        assert_eq!(
            folded_ascii_start(to_chars(text).runes().unwrap(), query).is_some(),
            expected,
            "{text:?}"
        );
    }
}

fn compare_v2(scheme: &Scheme, query: Query<'_>, chars: &Chars, slab: &mut Slab) {
    let exp = fuzzy_match_v2_inner(
        scheme,
        query,
        chars,
        slab,
        Disable {
            rune_prefilter: true,
            ..Disable::default()
        },
    );
    let got = fuzzy_match_v2_inner(scheme, query, chars, slab, Disable::default());
    assert_eq!(
        got,
        exp,
        "prefilter mismatch: input={:?}, pattern={:?}, cs={}, norm={}, fwd={}, wp={}",
        chars.to_str(),
        query.pattern,
        query.case_sensitive,
        query.normalize,
        query.forward,
        query.with_pos
    );
}

#[test]
fn test_rune_prefilter_equivalence() {
    let mut rng = random(4);
    let parts = [
        "src",
        "util",
        "conf",
        "a",
        "e",
        "E",
        "A",
        "/",
        "_",
        "1",
        " ",
        "漢字",
        "한글",
        "мир",
        "ελλ",
        "🎉",
        "café",
        "Müller",
        "naïve",
        "ｆｕｌｌ",
        "Å",
        "İ",
        "K",
        "ǰ",
        "ﬀ",
    ];
    let pats = [
        "a",
        "e",
        "conf",
        "src/util",
        "ae",
        "A",
        "E",
        "K",
        "k",
        "i",
        "//",
        "zz",
        "s l",
        "漢",
        "漢字",
        "한",
        "한글",
        "мир",
        "м",
        "ελλ",
        "🎉",
        "é",
        "ß",
        "Å",
        "İ",
        "ｆ",
        "漢a",
        "a漢",
        "한글/src",
        "🎉e",
    ];
    let mut slab = Slab::default();
    let scheme = Scheme::default();
    let (mut engaged, mut bypassed) = (0, 0);
    for _ in 0..30_000 {
        let s: String = (0..=rng(8)).map(|_| parts[rng(parts.len())]).collect();
        let chars = to_chars(s);
        if chars.is_bytes() {
            continue;
        }
        if chars.may_fold_to_ascii() {
            bypassed += 1;
        } else {
            engaged += 1;
        }
        let pat = pats[rng(pats.len())];
        let cs = rng(2) == 0;
        let p = prepare_pattern(pat, cs, false);
        let query = Query {
            pattern: &p,
            case_sensitive: cs,
            normalize: rng(2) == 0,
            forward: rng(2) == 0,
            with_pos: rng(2) == 0,
        };
        compare_v2(&scheme, query, &chars, &mut slab);
    }
    assert!(
        engaged > 0 && bypassed > 0,
        "engaged={engaged}, bypassed={bypassed}"
    );
    let (mut rejected, mut narrowed) = (0, 0);
    for _ in 0..5000 {
        let s: String = (0..=rng(8)).map(|_| parts[rng(parts.len())]).collect();
        let chars = to_chars(s);
        if chars.is_bytes() || chars.may_fold_to_ascii() {
            continue;
        }
        let pat: Vec<_> = pats[rng(pats.len())].chars().collect();
        match ascii_fuzzy_index(&chars, &pat, false, false) {
            None => rejected += 1,
            Some(range) if range.len() < chars.len() => narrowed += 1,
            _ => {}
        }
    }
    assert!(rejected > 0, "prefilter never rejected an item");
    assert!(narrowed > 0, "prefilter never narrowed the scope");
}

#[test]
fn test_rune_prefilter_equivalence_v1() {
    let mut rng = random(5);
    let parts = [
        "src", "conf", "a", "e", "/", "漢字", "한글", "мир", "café", "Å", "🎉",
    ];
    let pats = ["a", "e", "conf", "src", "ae", "zz"];
    let scheme = Scheme::default();
    for trial in 0..20_000 {
        let s: String = (0..=rng(6)).map(|_| parts[rng(parts.len())]).collect();
        let chars = to_chars(s);
        if chars.is_bytes() {
            continue;
        }
        let pat: Vec<_> = pats[rng(6)].chars().collect();
        let query = Query {
            pattern: &pat,
            case_sensitive: rng(2) == 0,
            normalize: rng(2) == 0,
            forward: rng(2) == 0,
            with_pos: rng(2) == 0,
        };
        assert_eq!(
            fuzzy_match_v1_inner(&scheme, query, &chars, false),
            fuzzy_match_v1_inner(&scheme, query, &chars, true),
            "trial {trial}, {:?}, {pat:?}",
            chars.to_str()
        );
    }
}

#[test]
fn test_normalized_keys_are_flagged() {
    for c in scalars(0) {
        assert!(
            normalize_unchecked(c) == c || may_fold_to_ascii(c),
            "normalized key {c:?} must be flagged"
        );
    }
}

#[test]
fn test_normalize_rune_unchanged_by_guard() {
    for r in scalars(0) {
        assert_eq!(normalize_rune(r), normalize_unchecked(r), "{r:?}");
    }
}

#[test]
fn test_rune_prefilterable_guard_is_sound() {
    use std::collections::HashMap;
    let scheme = Scheme::default();
    let mut preimage = HashMap::<_, Vec<_>>::new();
    for r in scalars(0) {
        if scheme.class(r) == Upper {
            let lower = to_lower(r);
            if lower != r {
                preimage.entry(lower).or_default().push(r);
            }
        }
    }
    let clean = to_chars("漢字");
    for r in scalars(128) {
        if rune_prefilterable(&clean, &[r], false) {
            assert!(
                !preimage.contains_key(&r),
                "guard admits {r:?} but {:?} lowercases onto it",
                preimage[&r]
            );
        }
    }
    for (name, lo, hi) in MAJOR
        .into_iter()
        .filter(|(name, _, _)| ["CJK", "Hangul", "kana", "Thai", "emoji"].contains(name))
    {
        for r in (lo..=hi).filter_map(char::from_u32) {
            assert!(
                rune_prefilterable(&clean, &[r], false),
                "{name} {r:?} should be admitted"
            );
        }
    }
}

#[test]
fn folded_ascii_subsequence_admits_every_v2_fold() {
    let scheme = Scheme::default();
    for raw in scalars(128) {
        for case_sensitive in [false, true] {
            let c = if !case_sensitive && scheme.class(raw) == Upper {
                to_lower(raw)
            } else {
                raw
            };
            for normalize in [false, true] {
                let c = if normalize { normalize_rune(c) } else { c };
                if c.is_ascii() {
                    assert!(
                        raw >= MIN_FOLD_CANDIDATE,
                        "{raw:?} folds to {c:?} below the SIMD cutoff"
                    );
                    let pattern = [c, c];
                    let query = Query {
                        case_sensitive,
                        normalize,
                        pattern: &pattern,
                        forward: true,
                        with_pos: false,
                    };
                    assert!(
                        folded_ascii_start(&[raw, '漢', raw], query).is_some(),
                        "{raw:?} -> {c:?}"
                    );
                    assert!(folded_ascii_start(&[raw, '漢'], query).is_none());
                }
            }
        }
    }
}

#[test]
fn folded_candidate_search_matches_scalar_subsequence() {
    let alphabet = ['a', 'A', 'e', 'é', 'É', '漢', 'カ', '\u{bf}', '\u{c0}', 'K'];
    let patterns: &[&[char]] = &[
        &[],
        &['a'],
        &['a', 'a'],
        &['a', 'e'],
        &['e', 'a'],
        &['e', 'k'],
        &['k', 'a'],
        &['e', 'e'],
        &['a', 'a', 'a'],
        &['x', 'e', 'z'],
    ];
    let mut runes = ['x'; 97];
    for offset in 0..8 {
        for &first in &alphabet {
            for &middle in &alphabet {
                for &last in &alphabet {
                    runes[8 + offset] = first;
                    runes[40 + offset] = middle;
                    runes[89 + offset] = last;
                    for &pattern in patterns {
                        for case_sensitive in [false, true] {
                            for normalize in [false, true] {
                                let query = Query {
                                    case_sensitive,
                                    normalize,
                                    pattern,
                                    forward: true,
                                    with_pos: false,
                                };
                                let accept = |c, p, u| folded_ascii_hit(query, c, p, u);
                                let expected = folded_subsequence_scalar(
                                    &runes,
                                    pattern,
                                    case_sensitive,
                                    accept,
                                )
                                .then(|| {
                                    pattern.first().map_or(0, |&p| {
                                        let u = if case_sensitive {
                                            p
                                        } else {
                                            p.to_ascii_uppercase()
                                        };
                                        runes.iter().position(|&c| accept(c, p, u)).unwrap()
                                    })
                                });
                                assert_eq!(
                                    folded_subsequence(&runes, pattern, case_sensitive, accept),
                                    expected,
                                    "{first:?} {middle:?} {last:?} / {pattern:?} at {offset} cs={case_sensitive} norm={normalize}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn folded_candidate_search_preserves_v2_spans_scores_and_positions() {
    let mut rng = random(7);
    let parts = ['a', 'A', 'e', 'é', 'É', '漢', 'カ', '/', 'x', 'K'];
    let patterns = ["a", "aa", "ae", "ee", "ka", "aeae", "xe", "zqx"];
    let scheme = Scheme::default();
    let mut slab = Slab::default();
    for trial in 0..4000 {
        let mut runes = vec!['x'; 64 + rng(96)];
        for part in runes.chunks_mut(6) {
            let i = rng(part.len());
            part[i] = parts[rng(parts.len())];
        }
        runes[1] = 'é';
        let text = runes_to_chars(runes);
        let pattern: Vec<_> = patterns[trial % patterns.len()].chars().collect();
        compare_v2(
            &scheme,
            Query {
                pattern: &pattern,
                case_sensitive: rng(2) == 0,
                normalize: rng(2) == 0,
                forward: rng(2) == 0,
                with_pos: rng(2) == 0,
            },
            &text,
            &mut slab,
        );
    }
}

#[test]
fn test_non_ascii_pattern_prefilter_engages() {
    let mut rng = random(6);
    let parts = ["漢字", "한글", "src", "conf", "/", "мир", "🎉"];
    let pats = ["漢", "漢字", "한글", "мир", "🎉", "é", "ß"];
    let (mut engaged, mut rejected, mut narrowed, mut bypassed) = (0, 0, 0, 0);
    for _ in 0..5000 {
        let s: String = (0..=rng(6)).map(|_| parts[rng(parts.len())]).collect();
        let chars = to_chars(s);
        if chars.is_bytes() {
            continue;
        }
        let pat: Vec<_> = pats[rng(7)].chars().collect();
        if !rune_prefilterable(&chars, &pat, false) {
            bypassed += 1;
            continue;
        }
        engaged += 1;
        match ascii_fuzzy_index(&chars, &pat, false, false) {
            None => rejected += 1,
            Some(range) if range.len() < chars.len() => narrowed += 1,
            _ => {}
        }
    }
    assert!(
        engaged > 0 && rejected > 0,
        "engaged={engaged}, rejected={rejected}, narrowed={narrowed}"
    );
    assert!(bypassed > 0, "cased and foldable patterns should bypass");
}

#[test]
fn test_index_rune_matches_reference() {
    let alphabet = [
        'a',
        'e',
        'N',
        '/',
        '\0',
        '\u{ae00}',
        '\u{ac00}',
        '\u{d55c}',
        '\u{4e00}',
        '\u{6587}',
        '\u{9fff}',
        '\u{3040}',
        '\u{0e00}',
        '\u{1f389}',
        '\u{1f300}',
        '\u{0100}',
        '\u{0165}',
        '\u{00e9}',
    ];
    let mut rng = random(7);
    for trial in 0..30_000 {
        let n = rng(20);
        let runes: Vec<_> = (0..n).map(|_| alphabet[rng(alphabet.len())]).collect();
        let needle = alphabet[rng(alphabet.len())];
        let from = if n == 0 { 0 } else { rng(n) };
        let matches = |i: &usize| runes[*i] == needle;
        assert_eq!(
            index_rune(&runes, needle, from),
            (from..n).find(matches),
            "trial {trial}, {runes:?}, {needle:?}, {from}"
        );
        assert_eq!(
            last_index_rune(&runes, needle, from),
            (from..n).rev().find(matches),
            "trial {trial}, {runes:?}, {needle:?}, {from}"
        );
    }
}

fn prepare_pattern(pat: &str, case_sensitive: bool, normalize: bool) -> Vec<char> {
    let runes: Vec<_> = pat
        .chars()
        .map(|c| if case_sensitive { c } else { to_lower(c) })
        .collect();
    if normalize {
        normalize_runes(&runes)
    } else {
        runes
    }
}

#[test]
fn fuzz_rune_prefilter() {
    let scheme = Scheme::default();
    let mut slab = Slab::new(200 * 1024, 4096);
    let mut check = |input: &str, pat: &str| {
        if input.len() > 512 || pat.is_empty() || pat.len() > 32 {
            return;
        }
        let chars = to_chars(input);
        if chars.is_bytes() {
            return;
        }
        for case_sensitive in [false, true] {
            for normalize in [false, true] {
                let p = prepare_pattern(pat, case_sensitive, normalize);
                for forward in [true, false] {
                    for with_pos in [false, true] {
                        let q = Query {
                            pattern: &p,
                            case_sensitive,
                            normalize,
                            forward,
                            with_pos,
                        };
                        compare_v2(&scheme, q, &chars, &mut slab);
                        assert_eq!(
                            fuzzy_match_v1_inner(&scheme, q, &chars, false),
                            fuzzy_match_v1_inner(&scheme, q, &chars, true),
                            "v1 input={input:?}, pattern={pat:?}"
                        );
                        assert_eq!(
                            exact_match(&scheme, q, &chars, false, false),
                            exact_match(&scheme, q, &chars, false, true),
                            "exact input={input:?}, pattern={pat:?}"
                        );
                    }
                }
            }
        }
    };
    for s in [
        "한글/src/util.go",
        "漢字/conf",
        "café/binutils",
        "мир/test",
        "🎉/a",
        "ＡＢＣ.txt",
        "Ångström",
        "ǰ/ß/İ",
        "a漢b한c",
        "Āā",
    ] {
        for p in ["a", "conf", "漢", "한글", "мир", "ß", "É", "a漢"] {
            check(s, p);
        }
    }
    let mut rng = random(8);
    let alphabet = [
        'a', 'A', 'İ', 'ǰ', 'ß', 'ẞ', '/', 'K', '漢', '한', 'м', 'М', '🎉', 'Ａ', 'É', 'é', ' ',
    ];
    for _ in 0..10_000 {
        let s: String = (0..rng(130))
            .map(|_| {
                if rng(4) == 0 {
                    char::from_u32(rng(0x11_0000) as u32).unwrap_or('�')
                } else {
                    alphabet[rng(alphabet.len())]
                }
            })
            .collect();
        let p: String = (0..=rng(10))
            .map(|_| alphabet[rng(alphabet.len())])
            .collect();
        check(&s, &p);
    }
}

#[test]
fn test_empty_rune_mode_chars() {
    let mut slab = Slab::default();
    let scheme = Scheme::default();
    let empty: Box<[char]> = Box::default();
    for runes in [
        Vec::new().into_boxed_slice(),
        empty,
        Box::from(['a']),
        Box::from(['一']),
    ] {
        let chars = runes_to_chars(runes);
        assert!(!chars.is_bytes());
        for pat in ["a", "漢", "ab"] {
            let p: Vec<_> = pat.chars().collect();
            let q = Query {
                pattern: &p,
                case_sensitive: false,
                normalize: true,
                forward: true,
                with_pos: true,
            };
            compare_v2(&scheme, q, &chars, &mut slab);
            assert_eq!(
                fuzzy_match_v1_inner(&scheme, q, &chars, false),
                fuzzy_match_v1_inner(&scheme, q, &chars, true)
            );
            assert_eq!(
                exact_match(&scheme, q, &chars, false, false),
                exact_match(&scheme, q, &chars, false, true)
            );
            for matcher in [prefix_match as Algo, suffix_match, equal_match] {
                let on = matcher(&scheme, false, true, true, &chars, &p, true, &mut slab);
                let off = matcher(&scheme, false, true, true, &chars, &p, true, &mut slab);
                assert_eq!(on, off);
            }
        }
    }
}

#[test]
fn test_may_fold_to_ascii_out_of_range() {
    for codepoint in [
        -1, -0x10000, 0, 'a' as i32, 0x7f, 0xbf, 0xff62, 0x10ffff, 0x110000,
    ] {
        // Out-of-Unicode values are rejected before they can enter a Rust char.
        let rune = char::from_u32(codepoint as u32);
        assert!(
            !rune.is_some_and(may_fold_to_ascii),
            "{codepoint} should never be flagged"
        );
    }
}
