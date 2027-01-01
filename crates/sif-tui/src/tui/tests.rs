use super::*;

#[test]
fn preview2_scrollbar() {
    let c = |color, attr| ColorAttr { color, attr };
    for (border, scrollbar, want) in [
        (ColorAttr::new(), ColorAttr::new(), c(Color::RED, Attr::DIM)),
        (
            c(Color::UNDEFINED, Attr::UNDERLINE),
            ColorAttr::new(),
            c(Color::GREEN, Attr::UNDERLINE),
        ),
        (
            ColorAttr::plain(Color::BLUE),
            ColorAttr::new(),
            c(Color::BLUE, Attr::DIM),
        ),
        (
            c(Color::BLUE, Attr::DIM),
            c(Color::RED, Attr::UNDERLINE),
            c(Color::RED, Attr::UNDERLINE),
        ),
    ] {
        let mut theme = ColorTheme {
            preview_border: c(Color::GREEN, Attr::DIM),
            preview_scrollbar: c(Color::RED, Attr::DIM),
            preview2_border: border,
            preview2_scrollbar: scrollbar,
            ..EMPTY_THEME
        };
        init_theme(
            &mut theme, &DARK256, false, false, false, false, false, false,
        );
        assert_eq!(
            theme.preview2_scrollbar, want,
            "border {border:?}, scrollbar {scrollbar:?}"
        );
    }
}

#[test]
fn highlight_bg_undefined_in_base_themes() {
    for (name, theme) in [
        ("NoColorTheme", NO_COLOR_THEME),
        ("EmptyTheme", EMPTY_THEME),
        ("Default16", DEFAULT16),
        ("Dark256", DARK256),
        ("Light256", LIGHT256),
    ] {
        for (field, attr) in [
            ("MatchBg", theme.match_bg),
            ("CurrentMatchBg", theme.current_match_bg),
            ("SelectedMatchBg", theme.selected_match_bg),
        ] {
            assert!(
                !attr.is_color_defined(),
                "{name}.{field} should be undefined: {attr:?}"
            );
        }
    }
}

#[test]
fn highlight_bg_inheritance() {
    let undefined = ColorAttr::new();
    let yellow = ColorAttr::plain(Color::YELLOW);
    let blue = ColorAttr::plain(Color::BLUE);
    let disabled = ColorAttr::plain(Color::DEFAULT);
    for (match_bg, current_match_bg, selected_match_bg, want_current, want_selected) in [
        (
            undefined,
            undefined,
            undefined,
            Color::UNDEFINED,
            Color::UNDEFINED,
        ),
        (
            yellow,
            undefined,
            undefined,
            Color::UNDEFINED,
            Color::YELLOW,
        ),
        (yellow, blue, blue, Color::BLUE, Color::BLUE),
        (
            yellow,
            undefined,
            disabled,
            Color::UNDEFINED,
            Color::DEFAULT,
        ),
    ] {
        let mut theme = ColorTheme {
            match_bg,
            current_match_bg,
            selected_match_bg,
            ..EMPTY_THEME
        };
        init_theme(
            &mut theme, &DARK256, false, false, false, false, false, false,
        );
        assert_eq!(
            (theme.current_match_bg.color, theme.selected_match_bg.color),
            (want_current, want_selected),
            "{match_bg:?}/{current_match_bg:?}/{selected_match_bg:?}"
        );
    }
}

#[test]
fn wrap_line() {
    let lines = super::wrap_line("hello world", 0, 7, 8, 2);
    assert_eq!(lines.len(), 2);
    assert_eq!(
        (lines[0].text.as_slice(), lines[1].text.as_slice()),
        (b"hello w".as_slice(), b"orld".as_slice())
    );

    let lines = super::wrap_line("hello", 0, 5, 8, 2);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, b"hello");
    assert_eq!(lines[0].display_width, 5);

    let lines = super::wrap_line("hello", 3, 5, 8, 2);
    assert_eq!(lines.len(), 2);
    assert_eq!(
        (lines[0].text.as_slice(), lines[1].text.as_slice()),
        (b"he".as_slice(), b"llo".as_slice())
    );

    let lines = super::wrap_line("", 0, 10, 8, 2);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].text.is_empty());
    assert_eq!(lines[0].display_width, 0);

    let lines = super::wrap_line("abcdefghij", 0, 5, 8, 2);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].text, b"abcde");
    assert_eq!(lines[1].text, b"fgh");
    assert_eq!(lines[2].text, b"ij");

    let lines = super::wrap_line("\there", 0, 10, 4, 2);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].display_width, 8);

    let lines = super::wrap_line("漢漢漢漢", 0, 5, 8, 2);
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].text, "漢漢".as_bytes());
    assert_eq!(lines[1].text, "漢".as_bytes());
    assert_eq!(lines[2].text, "漢".as_bytes());
    assert_eq!(wrapped_line_count("漢漢漢漢", 0, 5, 8, 2), lines.len());
}

#[test]
fn wrap_clusters_with_ambiguous_width() {
    let lines = wrap_line_with("a·👩‍👧e\u{301}".as_bytes(), 0, 4, 8, 1, AmbiguousWidth::Wide);
    assert_eq!(
        lines,
        [
            WrappedLine {
                text: "a·".as_bytes().to_vec(),
                display_width: 3
            },
            WrappedLine {
                text: "👩‍👧e\u{301}".as_bytes().to_vec(),
                display_width: 3
            },
        ]
    );
}

#[test]
fn hex_to_color() {
    for (expr, rgb) in [
        ("#ff0000", (255, 0, 0)),
        ("#010203", (1, 2, 3)),
        ("#102030", (16, 32, 48)),
        ("#ffffff", (255, 255, 255)),
    ] {
        let color = super::hex_to_color(expr);
        assert!(color.is_24(), "{expr}");
        assert_eq!(
            (color.0 >> 16 & 255, color.0 >> 8 & 255, color.0 & 255),
            rgb,
            "{expr}"
        );
    }
}
