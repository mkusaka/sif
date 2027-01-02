use sif_util::*;

#[cfg(unix)]
#[test]
fn concurrent_exec_command() {
    let x = Executor::new("sh -e -c");
    std::thread::scope(|s| {
        for command in ["echo primary", "echo secondary"] {
            let x = &x;
            s.spawn(move || {
                let cmd = x.exec_command(command, true).unwrap();
                assert_eq!(cmd.get_args().last().unwrap(), command);
            });
        }
    });
}

#[test]
fn constrain() {
    assert_eq!(sif_util::constrain(-3, -1, 3), -1);
    assert_eq!(sif_util::constrain(2, -1, 3), 2);
    assert_eq!(sif_util::constrain(5, -1, 3), 3);
}

#[test]
fn constrain_integer_extrema() {
    macro_rules! check {
        ($($ty:ty),*) => {$(
            assert_eq!(sif_util::constrain(<$ty>::MIN, 1, 3), 1);
            assert_eq!(sif_util::constrain::<$ty>(2, 1, 3), 2);
            assert_eq!(sif_util::constrain(<$ty>::MAX, 1, 3), 3);
            assert_eq!(sif_util::constrain::<$ty>(2, 3, 1), 3);
        )*};
    }
    check!(
        i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
    );
}

#[test]
fn as_uint16() {
    assert_eq!(sif_util::as_uint16(5), 5);
    assert_eq!(sif_util::as_uint16(-10), 0);
    assert_eq!(sif_util::as_uint16(i32::from(u16::MAX)), u16::MAX);
    assert_eq!(sif_util::as_uint16(i32::MIN), 0);
    assert_eq!(sif_util::as_uint16(i32::from(i16::MIN)), 0);
    assert_eq!(sif_util::as_uint16(i32::from(u16::MAX) + 1), u16::MAX);
}

#[test]
fn runes_width() {
    for (limit, width, overflow) in [(100, 5, None), (3, 4, Some(3)), (0, 1, Some(0))] {
        let actual = sif_util::runes_width(&['h', 'e', 'l', 'l', 'o'], 0, 0, limit);
        assert_eq!(actual, (width, overflow));
    }
    for (input, width) in [("▶", 1), ("▶️", 2)] {
        let chars: Vec<_> = input.chars().collect();
        assert_eq!(sif_util::runes_width(&chars, 0, 0, 100).0, width);
    }
}

#[test]
fn truncate() {
    let (truncated, width) = sif_util::truncate("가나다라마", 7);
    assert_eq!(truncated, ['가', '나', '다']);
    assert_eq!(width, 6);
}

#[test]
fn repeat_to_fill() {
    assert_eq!(sif_util::repeat_to_fill("abcde", 10, 50), "abcde".repeat(5));
    assert_eq!(
        sif_util::repeat_to_fill("abcde", 10, 42),
        "abcde".repeat(4) + "ab"
    );
    for (input, limit, expected) in [
        ("a\u{301}b", 1, "a\u{301}"),
        ("a\u{301}b", 3, "a\u{301}ba\u{301}"),
        ("a\u{301}b", 4, "a\u{301}ba\u{301}b"),
        // No partial repetition is appended at an exact fill, even if the
        // next grapheme costs no cells.
        ("\u{301}a", 0, ""),
        ("\u{301}a", 2, "\u{301}a\u{301}a"),
        ("a一", 2, "a"),
        ("a一", 4, "a一a"),
        ("-👨‍👩‍👧", 1, "-"),
        ("-👨‍👩‍👧", 2, "-"),
        ("-👨‍👩‍👧", 4, "-👨‍👩‍👧-"),
    ] {
        assert_eq!(
            sif_util::repeat_to_fill(input, sif_util::string_width(input), limit),
            expected
        );
    }
}

#[test]
fn string_width() {
    assert_eq!(sif_util::string_width("─"), 1);
    assert_eq!(sif_util::string_width(b"a\r\n\tb\0\x1b\x7f"), 4);
}

#[test]
fn rune_width_respects_the_ambiguous_width_policy() {
    use sif_util::width::{AmbiguousWidth, rune_width};
    for (rune, narrow, wide) in [('─', 1, 2), ('한', 2, 2), ('\u{301}', 0, 0), ('x', 1, 1)] {
        assert_eq!(rune_width(rune, AmbiguousWidth::Narrow), narrow);
        assert_eq!(rune_width(rune, AmbiguousWidth::Wide), wide);
    }
}

#[test]
fn compare_versions() {
    for (a, b, expected) in [
        ("2", "1", 1),
        ("2", "2", 0),
        ("2", "10", -1),
        ("2.1", "2.2", -1),
        ("2.1", "2.1.1", -1),
        ("1.2.3", "1.2.2", 1),
        ("1.2.3", "1.2.3", 0),
        ("1.2.3", "1.2.3.0", 0),
        ("1.2.3", "1.2.4", -1),
        ("1.0.0", "1", 0),
        ("1.0.0", "1.0", 0),
        ("1.0.0", "1.0.0", 0),
        ("1.0", "1.0.0", 0),
        ("1", "1.0.0", 0),
        ("1.0.0", "1.0.0.1", -1),
        ("1.0.0.1.0", "1.0.0.1", 0),
        ("", "3.4.5", -1),
    ] {
        assert_eq!(sif_util::compare_versions(a, b), expected, "{a} vs {b}");
    }
}

#[test]
fn widths_with_controls_and_tabs() {
    let s = "a\r\n\t▶️\t";
    let runes: Vec<_> = s.chars().collect();
    assert_eq!(sif_util::string_width(s), 5);
    assert_eq!(strings_width(s, 1, 4, 3), (7, Some(3)));
    assert_eq!(strings_width(s, 1, 4, 9), (11, Some(6)));
    assert_eq!(strings_width(s, 1, 4, 11), (11, None));
    for limit in -1..=12 {
        assert_eq!(
            strings_width(s, 1, 4, limit),
            sif_util::runes_width(&runes, 1, 4, limit)
        );
    }
    assert_eq!(strings_width(b"\xe2\x82!", 0, 8, 2), (3, Some(2)));
    assert_eq!(sif_util::truncate(b"\xe2\x82!", 2), (vec!['�', '�'], 2));
    assert_eq!(sif_util::repeat_to_fill("\r\na", 3, 1), "\r\na");
}

#[test]
fn lone_cr_and_lf_count_in_middle_and_final_clusters() {
    assert_eq!(
        sif_util::runes_width(&['a', '\r', '\n'], 0, 8, 2),
        (3, Some(1))
    );
    for newline in ['\r', '\n'] {
        let interior = ['a', newline, 'z'];
        let final_cluster = ['a', newline];
        for runes in [&interior[..], &final_cluster[..]] {
            let text: String = runes.iter().collect();
            assert_eq!(sif_util::runes_width(runes, 0, 8, 1), (2, Some(1)));
            assert_eq!(strings_width(text, 0, 8, 1), (2, Some(1)));
        }
    }
}

#[test]
fn utility_edge_cases() {
    assert_eq!(sif_util::constrain(5, 4, 3), 4);
    assert!(sif_util::constrain(0.0, f64::NAN, 10.0).is_nan());
    assert!(sif_util::constrain(0.0f32, -1.0, -0.0).is_sign_negative());
    assert_eq!(to_kebab_case("AHTTPΣİÄZ"), "a-h-t-t-pσiä-z");
    // U+1C89 gained a lowercase mapping in Unicode 16, not Go's Unicode 15.
    assert_eq!(to_kebab_case("\u{1c89}ΩΣ"), "\u{1c89}ωσ");
    assert_eq!(
        sif_util::compare_versions("01.3.9999999999999999999999", "+1.3.0"),
        0
    );
    assert_eq!(sif_util::compare_versions("1. 2.-3", "1.0.0"), -1);
}
