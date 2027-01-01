use regex::Regex;
use sif_core::{
    AnsiState,
    ansi::{
        extract_color as extract, interpret_code, next_ansi_escape_sequence as next,
        parse_ansi_code as parse,
    },
};
use sif_tui::{Attr, Color};

const BENCH: &str = concat!(
    "\x1b[38;5;81m\x1b[01;31m\x1b[Kkernel/\x1b[0m\x1b[38:5:81mbpf/",
    "\x1b[0m\x1b[38:5:81mpreload/\x1b[0m\x1b[38:5:81miterators/",
    "\x1b[0m\x1b[38:5:149mMakefile\x1b[m\x1b[K\x1b[0m"
);
const SEEDS: &[&str] = &[
    "\x1b[0mhello world",
    "\x1b[1mhello world",
    "椙\x1b[1m椙",
    "椙\x1b[1椙m椙",
    "\x1b[1mhello \x1b[mw\x1b7o\x1b8r\x1b(Bl\x1b[2@d",
    "\x1b[1mhello \x1b[Kworld",
    "hello \x1b[34;45;1mworld",
    "hello \x1b[34;45;1mwor\x1b[34;45;1mld",
    "hello \x1b[34;45;1mwor\x1b[0mld",
    "hello \x1b[34;48;5;233;1mwo\x1b[38;5;161mr\x1b[0ml\x1b[38;5;161md",
    "hello \x1b[38;5;38;48;5;48;1mwor\x1b[38;5;48;48;5;38ml\x1b[0md",
    "hello \x1b[32;1mworld",
    "hello world",
    "hello \x1b[0;38;5;200;48;5;100mworld",
    BENCH,
];

fn oracle() -> Regex {
    Regex::new(r"(?:\x1b[\\\[()][0-9;:]*[a-zA-Z@]|\x1b\][0-9][;:][[:print:]]+(?:\x1b\\|\x07)|\x1b.|[\x0e\x0f]|.\x08|\n)").unwrap()
}
fn check(reg: &Regex, mut s: &str) {
    loop {
        let expected = reg.find(s).map(|m| m.range());
        assert_eq!(next(s.as_bytes()), expected, "{s:?}");
        let Some(m) = expected else {
            break;
        };
        s = &s[m.end..];
    }
}

#[test]
fn next_ansi_escape_sequence() {
    let reg = oracle();
    for s in SEEDS.iter().copied().chain([
        "\x1b椙",
        "椙\x08",
        "\n\x08",
        "X\x08",
        "",
        "\x1b]4;3;rgb:aa/bb/cc\x07 ",
        "\x1b]4;3;rgb:aa/bb/cc\x1b\\ ",
    ]) {
        check(&reg, s);
    }
}

fn random(state: &mut u64, n: u32) -> u32 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
    (*state >> 32) as u32 % n
}

#[test]
fn next_ansi_escape_sequence_fuzz_modified() {
    let reg = oracle();
    let mut state = 1;
    for text in SEEDS {
        for _ in 0..=1000 {
            let mut chars: Vec<_> = text.chars().collect();
            for _ in 0..=random(&mut state, text.len() as u32) {
                if chars.is_empty() {
                    break;
                }
                let i = random(&mut state, chars.len() as u32) as usize;
                match random(&mut state, 4) {
                    0 => {
                        chars.remove(i);
                    }
                    1 => chars[i] = ['\x0e', '\x0f', '\x1b'][random(&mut state, 3) as usize],
                    2 => loop {
                        if let Some(c) = char::from_u32(random(&mut state, 0x10ffff)) {
                            chars[i] = c;
                            break;
                        }
                    },
                    _ => {
                        chars[i] = char::from_u32(random(&mut state, 0x10ffff))
                            .unwrap_or(char::REPLACEMENT_CHARACTER)
                    }
                }
            }
            check(&reg, &chars.into_iter().collect::<String>());
        }
    }
}

#[test]
fn next_ansi_escape_sequence_fuzz_random() {
    let reg = oracle();
    let mut state = 1;
    for _ in 0..100_000 {
        let len = random(&mut state, 50);
        let s: String = (0..len)
            .map(|_| {
                loop {
                    if let Some(c) = char::from_u32(random(&mut state, 0x10ffff)) {
                        break c;
                    }
                    if random(&mut state, 10) == 0 {
                        break char::REPLACEMENT_CHARACTER;
                    }
                }
            })
            .collect();
        check(&reg, &s);
    }
}

#[test]
fn extract_color() {
    let mut state = None;
    let rgb = (1 << 24) | (180 << 16) | (190 << 8) | 254;
    let mut check = |reset,
                     src: &str,
                     expected: &[(i32, i32, i32, i32, bool)],
                     last: Option<(i32, i32, Attr)>| {
        if reset {
            state = None;
        }
        let (out, offsets, next) = extract(src.as_bytes(), state.as_ref(), None);
        assert_eq!(&*out, b"hello world");
        assert_eq!(offsets.len(), expected.len());
        for (o, &(b, e, fg, bg, bold)) in offsets.iter().zip(expected) {
            assert_eq!(o.offset, [b, e]);
            assert_eq!(
                (o.color.fg.0, o.color.bg.0, o.color.attr),
                (fg, bg, if bold { Attr::BOLD } else { Attr::UNDEFINED })
            );
        }
        if let Some(last) = last {
            let s = next.as_ref().unwrap();
            assert_eq!((s.fg.0, s.bg.0, s.attr), last);
        }
        state = next;
    };
    check(false, "hello world", &[], None);
    check(true, "\x1b[0mhello world", &[], None);
    check(true, "\x1b[1mhello world", &[(0, 11, -1, -1, true)], None);
    check(
        true,
        "\x1b[1mhello \x1b[mw\x1b7o\x1b8r\x1b(Bl\x1b[2@d",
        &[(0, 6, -1, -1, true)],
        None,
    );
    check(
        true,
        "\x1b[1mhello \x1b[Kworld",
        &[(0, 11, -1, -1, true)],
        None,
    );
    check(
        true,
        "hello \x1b[34;45;1mworld",
        &[(6, 11, 4, 5, true)],
        None,
    );
    check(
        true,
        "hello \x1b[34;45;1mwor\x1b[34;45;1mld",
        &[(6, 11, 4, 5, true)],
        None,
    );
    check(
        true,
        "hello \x1b[34;45;1mwor\x1b[0mld",
        &[(6, 9, 4, 5, true)],
        None,
    );
    check(
        true,
        "hello \x1b[34;48;5;233;1mwo\x1b[38;5;161mr\x1b[0ml\x1b[38;5;161md",
        &[
            (6, 8, 4, 233, true),
            (8, 9, 161, 233, true),
            (10, 11, 161, -1, false),
        ],
        None,
    );
    check(
        true,
        "hello \x1b[38;5;38;48;5;48;1mwor\x1b[38;5;48;48;5;38ml\x1b[0md",
        &[(6, 9, 38, 48, true), (9, 10, 48, 38, true)],
        None,
    );
    check(
        false,
        "hello \x1b[32;1mworld",
        &[(6, 11, 2, -1, true)],
        Some((2, -1, Attr::BOLD)),
    );
    check(
        false,
        "hello world",
        &[(0, 11, 2, -1, true)],
        Some((2, -1, Attr::BOLD)),
    );
    check(
        false,
        "hello \x1b[0;38;5;200;48;5;100mworld",
        &[(0, 6, 2, -1, true), (6, 11, 200, 100, false)],
        Some((200, 100, Attr::UNDEFINED)),
    );
    check(
        true,
        "\x1b[1mhello \x1b[22;1;38:2:180:190:254mworld",
        &[(0, 6, -1, -1, true), (6, 11, rgb, -1, true)],
        Some((rgb, -1, Attr::BOLD)),
    );
    check(
        false,
        "\x1b]133;A\x1b\\hello \x1b]133;C\x1b\\world",
        &[(0, 11, rgb, -1, true)],
        None,
    );
}

#[test]
fn ansi_code_string_conversion() {
    let base = AnsiState::default();
    let blue = AnsiState {
        fg: Color(4),
        bg: Color(4),
        ..base.clone()
    };
    let blink = AnsiState {
        fg: Color(0),
        bg: Color(0),
        attr: Attr::BLINK,
        ..base.clone()
    };
    let rev = AnsiState {
        fg: Color(2),
        attr: Attr::REVERSE,
        ..base.clone()
    };
    let dim = AnsiState {
        fg: Color(1),
        bg: Color(1),
        attr: Attr::DIM | Attr::ITALIC,
        lbg: Color(0),
        ..base.clone()
    };
    let ul = AnsiState {
        fg: Color(1),
        ul: Color(100),
        ..base
    };
    for (code, prev, expected) in [
        ("m", None, ""),
        ("m", Some(&blink), ""),
        ("0m", Some(&blue), ""),
        (";m", Some(&blue), ""),
        (";;m", Some(&blue), ""),
        ("31m", None, "31;49m"),
        ("41m", None, "39;41m"),
        ("92m", None, "92;49m"),
        ("102m", None, "39;102m"),
        ("31m", Some(&blue), "31;44m"),
        ("1;2;31m", Some(&rev), "1;2;7;31;49m"),
        ("38;5;100;48;5;200m", None, "38;5;100;48;5;200m"),
        ("38:5:100:48:5:200m", None, "38;5;100;48;5;200m"),
        ("48;5;100;38;5;200m", None, "38;5;200;48;5;100m"),
        (
            "48;5;100;38;2;10;20;30;1m",
            None,
            "1;38;2;10;20;30;48;5;100m",
        ),
        (
            "48;5;100;38;2;10;20;30;7m",
            Some(&dim),
            "2;3;7;38;2;10;20;30;48;5;100m",
        ),
        ("4:3m", None, "4:3;39;49m"),
        ("4:2m", None, "4:2;39;49m"),
        ("4:4m", None, "4:4;39;49m"),
        ("4:5m", None, "4:5;39;49m"),
        ("4:1m", None, "4;39;49m"),
        ("4;58;5;100m", None, "4;39;49;58;5;100m"),
        ("4;58;2;255;0;128m", None, "4;39;49;58;2;255;0;128m"),
        ("4:3;58;2;255;0;0m", None, "4:3;39;49;58;2;255;0;0m"),
        ("59m", Some(&ul), "31;49m"),
    ] {
        let s = interpret_code(format!("\x1b[{code}").as_bytes(), prev);
        assert_eq!(
            s.to_string(),
            if expected.is_empty() {
                String::new()
            } else {
                format!("\x1b[{expected}")
            },
            "{code}"
        );
    }
}

#[test]
fn parse_ansi_code() {
    for (input, rest, n, sep) in [
        ("123", "", 123, None),
        ("1a", "", -1, None),
        ("1a;12", "12", -1, Some(b';')),
        ("12;a", "a", 12, Some(b';')),
        ("-2", "", -1, None),
        ("4:3", "3", 4, Some(b':')),
        ("4:3;31", "3;31", 4, Some(b':')),
        ("38:2:255:0:0", "2:255:0:0", 38, Some(b':')),
        ("58:5:200", "5:200", 58, Some(b':')),
        ("4;38:2:0:0:0", "38:2:0:0:0", 4, Some(b';')),
    ] {
        assert_eq!(
            parse(input.as_bytes()),
            (n, sep, rest.as_bytes()),
            "{input}"
        );
    }
}

#[test]
fn interpret_code_underline_styles() {
    let s = |code: &str| interpret_code(format!("\x1b[{code}m").as_bytes(), None);
    assert!(!s("4:0").attr.intersects(Attr::UNDERLINE));
    assert!(s("4:1").attr.intersects(Attr::UNDERLINE));
    let curly = s("4:3");
    assert!(curly.attr.intersects(Attr::UNDERLINE));
    assert_eq!(curly.attr.underline_style(), Attr::UL_STYLE_CURLY);
    assert!(!curly.attr.intersects(Attr::ITALIC));
    let double = s("4:2;31");
    assert!(double.attr.intersects(Attr::UNDERLINE));
    assert_eq!(double.fg, Color(1));
    assert!(!double.attr.intersects(Attr::DIM));
    assert!(s("4").attr.intersects(Attr::UNDERLINE));
    let dim = s("4;2");
    assert!(dim.attr.intersects(Attr::UNDERLINE));
    assert!(dim.attr.intersects(Attr::DIM));
}

#[test]
fn interpret_code_underline_color() {
    let s = |code| interpret_code(code, None);
    for code in [&b"\x1b[58:2:255:0:0m"[..], b"\x1b[58:5:200m"] {
        assert_eq!((s(code).fg, s(code).bg), (Color::DEFAULT, Color::DEFAULT));
    }
    let combined = s(b"\x1b[58:2:255:0:0;38:2:0:255:0m");
    assert_eq!(combined.fg, Color(1 << 24 | 255 << 8));
    assert_eq!(combined.bg, Color::DEFAULT);
}

#[test]
fn hyperlink_serialization_keeps_supplied_bytes() {
    use sif_core::ansi::Url;
    use std::sync::Arc;

    let link = b"\x1b]8;id=\xfe;https://example.org/\xff\x1b\\";
    let state = AnsiState {
        url: Some(Arc::new(Url {
            params: b"id=\xfe".to_vec(),
            uri: b"https://example.org/\xff".to_vec(),
        })),
        ..AnsiState::default()
    };
    let mut bytes = Vec::new();
    state.write_ansi(&mut bytes);
    assert!(bytes.starts_with(link));
    // Like Go, the untrusted input parser rejects malformed OSC payloads.
    assert!(interpret_code(link, None).url.is_none());
}

#[test]
fn interpret_code_hyperlink_control_char() {
    let link = interpret_code(b"\x1b]8;id=1;https://x.com\x1b\\", None)
        .url
        .unwrap();
    assert_eq!(link.uri, b"https://x.com");
    assert_eq!(link.params, b"id=1");
    for code in [
        &b"\x1b]8;;https://x.com\x18\rFAKE\x1b\\"[..],
        b"\x1b]8;id=\x1b[5n;https://x.com\x1b\\",
        "\x1b]8;;https://x.com\u{009b}5n\x07".as_bytes(),
        b"\x1b]8;;https://x.com\x7f\x07",
        b"\x1b]8;;https://x.com\x9b5n\x07",
    ] {
        assert!(interpret_code(code, None).url.is_none(), "{code:?}");
    }
    assert!(
        interpret_code("\x1b]8;;file:///tmp/파일\x07".as_bytes(), None)
            .url
            .is_some()
    );
}

#[test]
fn sequence_boundaries() {
    for (text, expected) in [
        // A backspace removes the whole rune before it, but not a line break.
        ("ab\x08", Some(1..3)),
        ("xxxxxx界\x08", Some(6..10)),
        ("\u{1f44d}\x08", Some(0..5)),
        ("\x08", None),
        ("\n\x08", Some(0..1)),
        // OSC needs a number, a separator, something printable and an end.
        ("x\x1b]0;a\x07y", Some(1..7)),
        ("x\x1b]0:a\x1b\\y", Some(1..8)),
        ("x\x1b]10;ab\x07y", Some(1..9)),
        ("x\x1bX0;ab\x07", Some(1..3)),
        ("x\x1b];ab\x07", Some(1..3)),
        ("x\x1b]0;\x01b\x07", Some(1..3)),
        ("x\x1b]0;\x07", Some(1..3)),
        ("x\x1b]0;ab", Some(1..3)),
        // Only the end of a link may lack its backslash.
        ("x\x1b]8;;\x1bX", Some(1..7)),
        ("x\x1b]8;;a\x1bX", Some(1..3)),
        // Other sequences are an escape and a rune.
        ("x\x1bé", Some(1..4)),
        ("x\x1b界y", Some(1..5)),
        ("x\x1b", None),
        ("x\x1b\ny", Some(2..3)),
    ] {
        let found = next(text.as_bytes());
        assert_eq!(found, expected, "{text:?}");
    }
    let found = next(b"a\xff\x08");
    assert_eq!(found, Some(1..3));
}

#[test]
fn each_attribute_alone_makes_a_state_colored() {
    for code in ["31", "41", "58;5;3", "1"] {
        let state = interpret_code(format!("\x1b[{code}m").as_bytes(), None);
        assert!(state.colored(), "{code}");
    }
    assert!(!AnsiState::default().colored());
    let linked = interpret_code(b"\x1b]8;;http://a\x1b\\", None);
    assert!(linked.colored());
    assert_eq!(linked, linked.clone(), "the same link");
    let other = interpret_code(b"\x1b]8;;http://a\x1b\\", None);
    assert_ne!(linked, other, "another link with the same address");
}

#[test]
fn links_and_line_clears_keep_the_previous_style() {
    let red_on_blue = interpret_code(b"\x1b[31;44m", None);
    let linked = interpret_code(b"\x1b]8;id=1;http://a\x07", Some(&red_on_blue));
    assert_eq!(
        (linked.fg, linked.bg, linked.lbg),
        (Color(1), Color(4), Color::DEFAULT)
    );
    let url = linked.url.as_ref().unwrap();
    assert_eq!(
        (&*url.params, &*url.uri),
        (b"id=1".as_slice(), b"http://a".as_slice())
    );
    assert_eq!(
        interpret_code(b"\x1b]8;;\x1b\\", Some(&linked)),
        red_on_blue
    );

    for clear in [b"\x1b[K".as_slice(), b"\x1b[0K"] {
        let state = interpret_code(clear, Some(&red_on_blue));
        assert_eq!(
            (state.fg, state.bg, state.lbg),
            (Color(1), Color(4), Color(4))
        );
        assert_eq!(interpret_code(clear, None), AnsiState::default());
    }
    for other in [b"\x1b[1K".as_slice(), b"\x1b[2J", b"\x1b(B", b"\n"] {
        assert_eq!(interpret_code(other, Some(&red_on_blue)), red_on_blue);
    }
}

#[test]
fn rgb_components_outside_a_byte_spill_over() {
    for (code, expected) in [
        ("38;2;1;2;3", 0x1010203),
        ("38;2;256;0;0", 1 << 24),
        ("38;2;1;256;0", 0x1010000),
        ("38;2;0;1;257", 0x1000101),
    ] {
        let state = interpret_code(format!("\x1b[{code}m").as_bytes(), None);
        assert_eq!(state.fg, Color(expected), "{code}");
    }
}

#[test]
fn attributes_are_set_and_reset_one_by_one() {
    let styles = Attr::UNDERLINE | Attr::UL_STYLE_CURLY;
    let all = Attr::BOLD
        | Attr::DIM
        | Attr::ITALIC
        | Attr::BLINK
        | Attr::REVERSE
        | Attr::STRIKE_THROUGH
        | styles;
    let attr = |code: &str, previous: Attr| {
        let previous = AnsiState {
            attr: previous,
            ..AnsiState::default()
        };
        interpret_code(format!("\x1b[{code}m").as_bytes(), Some(&previous)).attr
    };
    for (on, off, bits) in [
        ("1", "22", Attr::BOLD | Attr::DIM),
        ("2", "22", Attr::BOLD | Attr::DIM),
        ("3", "23", Attr::ITALIC),
        ("4", "24", styles),
        ("4:3", "4:0", styles),
        ("5", "25", Attr::BLINK),
        ("7", "27", Attr::REVERSE),
        ("9", "29", Attr::STRIKE_THROUGH),
    ] {
        let set = attr(on, Attr::UNDEFINED);
        assert!(set != Attr::UNDEFINED && set.intersects(bits), "{on}");
        assert_eq!(attr(on, set), set, "{on} twice");
        let rest = attr(off, all);
        assert!(!rest.intersects(bits), "{off}");
        assert_eq!(rest | bits, all, "{off} changes nothing else");
        assert_eq!(attr(on, rest) & rest, rest, "{on} keeps the others");
    }
    for (sub, style) in [
        (1, Attr::UNDEFINED),
        (2, Attr::UL_STYLE_DOUBLE),
        (3, Attr::UL_STYLE_CURLY),
        (4, Attr::UL_STYLE_DOTTED),
        (5, Attr::UL_STYLE_DASHED),
    ] {
        // A new style replaces the old one.
        assert_eq!(
            attr(&format!("4:{sub}"), all),
            attr("24", all) | Attr::UNDERLINE | style
        );
    }
    assert_eq!(attr("0", all), Attr::UNDEFINED);
    assert_eq!(attr("", all), Attr::UNDEFINED);
}

#[test]
fn colors_are_set_and_reset_one_by_one() {
    let colors = |code: &str| {
        let previous = interpret_code(b"\x1b[38;5;20;48;5;21;58;5;22m", None);
        let state = interpret_code(format!("\x1b[{code}m").as_bytes(), Some(&previous));
        [state.fg.0, state.bg.0, state.ul.0]
    };
    for (code, expected) in [
        ("1", [20, 21, 22]),
        ("39", [-1, 21, 22]),
        ("49", [20, -1, 22]),
        ("59", [20, 21, -1]),
        ("30", [0, 21, 22]),
        ("37", [7, 21, 22]),
        ("40", [20, 0, 22]),
        ("47", [20, 7, 22]),
        ("90", [8, 21, 22]),
        ("97", [15, 21, 22]),
        ("100", [20, 8, 22]),
        ("107", [20, 15, 22]),
        ("58;5;7", [20, 21, 7]),
        ("29;98;108", [20, 21, 22]),
        // An incomplete or unknown color specification resets the color.
        ("38;5", [-1, 21, 22]),
        ("48;2;1;2", [20, -1, 22]),
        ("38;7;32", [2, 21, 22]),
    ] {
        assert_eq!(colors(code), expected, "{code}");
    }
}

#[test]
fn removing_a_sequence_can_join_invalid_bytes() {
    // The offsets count both bytes, as in Go.
    let (text, spans, _) = extract(b"\x1b[31ma\xc7\x0e\xbd", None, None);
    assert_eq!(*text, *"a\u{1fd}".as_bytes());
    assert_eq!(spans.last().unwrap().offset, [0, 3]);
}

#[test]
fn a_cleared_line_marks_the_next_row_with_its_background() {
    let (text, spans, state) = extract(b"\x1b[44ma\x1b[K\nbc\x1b[m\nd", None, None);
    assert_eq!(*text, *b"a\nbc\nd");
    assert!(state.is_none());
    let found: Vec<_> = spans
        .iter()
        .map(|span| {
            let state = &span.color;
            let marker = state.attr.intersects(Attr::FULL_BG);
            (span.offset, state.bg.0, state.lbg.0, marker)
        })
        .collect();
    assert_eq!(
        found,
        [
            ([0, 1], 4, -1, false),
            ([1, 1], 4, 4, false),
            ([2, 2], 4, 4, true),
            ([2, 4], 4, -1, false),
        ]
    );
    // Without the clear there is no marker, but a new span on each row.
    let (_, spans, _) = extract(b"\x1b[44ma\nb", None, None);
    let offsets: Vec<_> = spans.iter().map(|span| span.offset).collect();
    assert_eq!(offsets, [[0, 1], [2, 3]]);
}
