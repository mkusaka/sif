use sif_util::AmbiguousWidth::{Narrow, Wide};
use sif_util::width::{graphemes, step, string_width, truncate_bytes};

#[test]
fn unicode_width_and_segmentation() {
    for (text, expected) in [
        (
            "a\u{301}\r\n\t",
            &[(&b"a\xcc\x81"[..], 1), (b"\r\n", 0), (b"\t", 0)][..],
        ),
        (
            "🇦🇧🇨🇩🇪",
            &[
                ("🇦🇧".as_bytes(), 2),
                ("🇨🇩".as_bytes(), 2),
                ("🇪".as_bytes(), 2),
            ],
        ),
        (
            "각가각",
            &[
                ("각".as_bytes(), 2),
                ("가".as_bytes(), 2),
                ("각".as_bytes(), 2),
            ],
        ),
        ("👩🏾‍💻", &[("👩🏾‍💻".as_bytes(), 2)]),
        (
            "🌑\u{fe0e}▶\u{fe0f}",
            &[("🌑\u{fe0e}".as_bytes(), 1), ("▶\u{fe0f}".as_bytes(), 2)],
        ),
        ("\u{600}कः", &[("\u{600}कः".as_bytes(), 3)]),
        ("⸺⸻", &[("⸺".as_bytes(), 3), ("⸻".as_bytes(), 4)]),
    ] {
        assert!(
            graphemes(text.as_bytes(), Narrow).eq(expected.iter().copied()),
            "{text:?}"
        );
        assert_eq!(
            string_width(text, Narrow),
            expected.iter().map(|(_, w)| w).sum()
        );
    }
    assert_eq!(string_width("─Ω\u{301}", Narrow), 2);
    assert_eq!(string_width("─Ω\u{301}", Wide), 4);
}

#[test]
fn hangul_lv_and_lvt_have_distinct_grapheme_boundaries() {
    use unicode_segmentation::UnicodeSegmentation;

    let mut text = String::new();
    for codepoint in 0xac00..=0xd7a3 {
        text.clear();
        text.push(char::from_u32(codepoint).unwrap());
        // GB7 joins a following V after an LV syllable, but not after LVT.
        text.push('ᅡ');
        assert!(
            graphemes(text.as_bytes(), Narrow)
                .map(|(g, _)| g)
                .eq(text.graphemes(true).map(str::as_bytes)),
            "Hangul syllable U+{codepoint:04X}"
        );
    }
}

#[test]
fn step_preserves_invalid_bytes() {
    let input = b"a\xf0\x9f\xcc\x81";
    let (a, rest, width) = step(input, Narrow).unwrap();
    assert_eq!((a, width), (&b"a"[..], 1));
    let (bad1, rest, width) = step(rest, Narrow).unwrap();
    assert_eq!((bad1, width), (&b"\xf0"[..], 1));
    let (bad2, rest, width) = step(rest, Narrow).unwrap();
    assert_eq!((bad2, width), (&b"\x9f\xcc\x81"[..], 1));
    assert_eq!(step(rest, Narrow), None);
}

#[test]
fn truncation_keeps_whole_clusters_within_the_limit() {
    let text = "a界\r\n\u{2500}b".as_bytes();
    for (limit, ambiguous, kept, width) in [
        (-1, Narrow, "", 0),
        (0, Narrow, "", 0),
        (1, Narrow, "a", 1),
        (2, Narrow, "a", 1),
        (3, Narrow, "a界", 3),
        (4, Narrow, "a界", 3),
        (5, Narrow, "a界\r\n", 5),
        (6, Narrow, "a界\r\n\u{2500}", 6),
        (6, Wide, "a界\r\n", 5),
        (9, Wide, "a界\r\n\u{2500}b", 8),
    ] {
        assert_eq!(
            truncate_bytes(text, limit, ambiguous),
            (kept.as_bytes(), width),
            "{limit} {ambiguous:?}"
        );
    }
}
