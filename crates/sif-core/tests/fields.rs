//! Edge cases of splitting records into fields.

use regex::bytes::Regex;
use sif_core::{
    Delimiter, Range,
    tokenizer::{get_last_delimiter, ranges_to_string, strip_last_delimiter, tokenize, transform},
};

fn literal(text: &str) -> Delimiter {
    Delimiter::Literal(text.as_bytes().to_vec())
}

fn regex(pattern: &str) -> Delimiter {
    Delimiter::Regex(Regex::new(pattern).unwrap())
}

fn split(text: &[u8], delimiter: &Delimiter) -> Vec<(Vec<u8>, i32)> {
    tokenize(text, delimiter)
        .iter()
        .map(|token| (token.text.to_bytes().into_owned(), token.prefix_length))
        .collect()
}

fn owned(parts: &[(&[u8], i32)]) -> Vec<(Vec<u8>, i32)> {
    parts
        .iter()
        .map(|&(text, at)| (text.to_vec(), at))
        .collect()
}

#[test]
fn ranges_print_like_their_options() {
    let text = |ranges: &[(i64, i64)]| {
        ranges_to_string(
            &ranges
                .iter()
                .map(|&(begin, end)| Range::new(begin, end))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(text(&[]), "");
    assert_eq!(text(&[(0, 0), (2, 2), (-3, -3)]), "..,2,-3");
    assert_eq!(text(&[(1, 3), (2, -1), (-4, -2)]), "..3,2..,-4..-2");
}

#[test]
fn blank_and_empty_records() {
    let none = owned(&[]);
    assert!(Delimiter::Awk.is_awk() && !literal(" ").is_awk());
    assert_eq!(split(b"", &Delimiter::Awk), none);
    assert_eq!(split(b" \t ", &Delimiter::Awk), none);
    assert_eq!(
        split(b" a  b ", &Delimiter::Awk),
        owned(&[(b"a  ", 1), (b"b ", 4)])
    );
    assert_eq!(split(b"", &literal(":")), owned(&[(b"", 0)]));
    assert_eq!(split(b"a:", &literal(":")), owned(&[(b"a:", 0), (b"", 2)]));
    // A regular expression leaves no empty last field.
    assert_eq!(split(b"", &regex(":+")), none);
    assert_eq!(split(b"a::", &regex(":+")), owned(&[(b"a::", 0)]));
}

#[test]
fn an_empty_delimiter_splits_runes_and_invalid_bytes() {
    let expected: &[(&[u8], i32)] = &[(b"a", 0), ("é".as_bytes(), 1), (b"\xff", 2), (b"\xe2", 3)];
    assert_eq!(split(b"a\xc3\xa9\xff\xe2", &literal("")), owned(expected));
}

#[test]
fn regular_expressions_see_invalid_bytes_as_replacement_runes() {
    let text = b"x\xff\xff:y\xfe:z:";
    assert_eq!(
        split(text, &regex(":")),
        owned(&[(b"x\xff\xff:", 0), (b"y\xfe:", 4), (b"z:", 7)])
    );
    assert_eq!(
        split(text, &regex("\u{fffd}")),
        owned(&[(b"x\xff", 0), (b"\xff", 2), (b":y\xfe", 3), (b":z:", 6)])
    );
    assert_eq!(get_last_delimiter(text, &regex("z:")), b"z:");
}

#[test]
fn empty_matches_advance_by_one_rune() {
    assert_eq!(
        split("aé界\u{1f44d}b".as_bytes(), &regex("")),
        owned(&[
            (b"", 0),
            (b"a", 0),
            ("é".as_bytes(), 1),
            ("界".as_bytes(), 2),
            ("\u{1f44d}".as_bytes(), 3),
            (b"b", 4),
        ])
    );
    assert_eq!(
        split("a\u{1f44d}b".as_bytes(), &regex("")),
        owned(&[(b"", 0), (b"a", 0), ("\u{1f44d}".as_bytes(), 1), (b"b", 2)])
    );
    // No empty match directly after a non-empty one.
    assert_eq!(
        split(b"baac", &regex("a*")),
        owned(&[(b"", 0), (b"baa", 0), (b"c", 3)])
    );
}

#[test]
fn stripping_the_last_delimiter() {
    let strip = |text: &[u8], delimiter: &Delimiter| {
        String::from_utf8_lossy(strip_last_delimiter(text, delimiter)).into_owned()
    };
    for (text, expected) in [
        (b"a b \t\n".as_slice(), "a b"),
        (b"  ", ""),
        ("a\u{a0}\u{3000}".as_bytes(), "a"),
        (b"ab\xff  ", "ab\u{fffd}"),
        (b"ab \xff cd\xfe", "ab \u{fffd} cd\u{fffd}"),
        (b"ab \xff cd  ", "ab \u{fffd} cd"),
        (b"\xff", "\u{fffd}"),
    ] {
        assert_eq!(strip(text, &Delimiter::Awk), expected);
    }
    assert_eq!(strip(b"a::", &literal(":")), "a:");
    assert_eq!(strip(b"a::", &regex(":+")), "a");
    assert_eq!(strip(b"a:b", &literal(":")), "a:b");
    assert_eq!(strip(b"a ", &literal(":")), "a ");
}

#[test]
fn a_range_of_fields_starts_where_its_first_field_does() {
    let tokens = tokenize(b"a:bb:ccc", &literal(":"));
    let at = |begin, end| {
        let token = &transform(&tokens, &[Range::new(begin, end)])[0];
        (token.text.to_str().into_owned(), token.prefix_length)
    };
    assert_eq!(at(0, 0), ("a:bb:ccc".into(), 0));
    assert_eq!(at(2, 3), ("bb:ccc".into(), 2));
    assert_eq!(at(-1, -1), ("ccc".into(), 5));
    assert_eq!(at(-9, 2), ("a:bb:".into(), 0));
    assert_eq!(at(3, 2), (String::new(), 5));
    assert_eq!(at(4, 4), (String::new(), 0));
}
