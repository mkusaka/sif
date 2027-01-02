use super::*;

#[test]
fn color_slots_and_aliases_change_only_the_named_slot() {
    use sif_tui::tui::{Attr, ColorAttr};
    // Field aliases from Go parseTheme. Compare the whole theme to detect collateral changes.
    type ColorSlot = fn(&mut ColorTheme) -> &mut ColorAttr;
    let cases: &[(&[&str], ColorSlot)] = &[
        (&["query", "input", "input-fg"], |theme| &mut theme.input),
        (&["ghost"], |theme| &mut theme.ghost),
        (&["disabled"], |theme| &mut theme.disabled),
        (&["fg"], |theme| &mut theme.fg),
        (&["bg"], |theme| &mut theme.bg),
        (&["list-fg"], |theme| &mut theme.list_fg),
        (&["list-bg"], |theme| &mut theme.list_bg),
        (&["preview-fg"], |theme| &mut theme.preview_fg),
        (&["preview2-fg"], |theme| &mut theme.preview2_fg),
        (&["preview-bg"], |theme| &mut theme.preview_bg),
        (&["preview2-bg"], |theme| &mut theme.preview2_bg),
        (&["current-fg", "fg+"], |theme| &mut theme.current),
        (&["current-bg", "bg+"], |theme| &mut theme.dark_bg),
        (&["alt-bg"], |theme| &mut theme.alt_bg),
        (&["selected-fg"], |theme| &mut theme.selected_fg),
        (&["selected-bg"], |theme| &mut theme.selected_bg),
        (&["nth"], |theme| &mut theme.nth),
        (&["nomatch"], |theme| &mut theme.nomatch),
        (&["gutter"], |theme| &mut theme.gutter),
        (&["alt-gutter"], |theme| &mut theme.alt_gutter),
        (&["hl"], |theme| &mut theme.r#match),
        (&["hl-bg"], |theme| &mut theme.match_bg),
        (&["current-hl", "hl+"], |theme| &mut theme.current_match),
        (&["current-hl-bg", "hl-bg+"], |theme| {
            &mut theme.current_match_bg
        }),
        (&["selected-hl"], |theme| &mut theme.selected_match),
        (&["selected-hl-bg"], |theme| &mut theme.selected_match_bg),
        (&["border"], |theme| &mut theme.border),
        (&["preview-border"], |theme| &mut theme.preview_border),
        (&["preview2-border"], |theme| &mut theme.preview2_border),
        (&["separator"], |theme| &mut theme.separator),
        (&["scrollbar"], |theme| &mut theme.scrollbar),
        (&["preview-scrollbar"], |theme| &mut theme.preview_scrollbar),
        (&["preview2-scrollbar"], |theme| {
            &mut theme.preview2_scrollbar
        }),
        (&["label"], |theme| &mut theme.border_label),
        (&["list-label"], |theme| &mut theme.list_label),
        (&["list-border"], |theme| &mut theme.list_border),
        (&["preview-label"], |theme| &mut theme.preview_label),
        (&["preview2-label"], |theme| &mut theme.preview2_label),
        (&["prompt"], |theme| &mut theme.prompt),
        (&["input-bg"], |theme| &mut theme.input_bg),
        (&["input-border"], |theme| &mut theme.input_border),
        (&["input-label"], |theme| &mut theme.input_label),
        (&["header-border"], |theme| &mut theme.header_border),
        (&["header-label"], |theme| &mut theme.header_label),
        (&["footer-border"], |theme| &mut theme.footer_border),
        (&["footer-label"], |theme| &mut theme.footer_label),
        (&["spinner"], |theme| &mut theme.spinner),
        (&["info"], |theme| &mut theme.info),
        (&["pointer"], |theme| &mut theme.pointer),
        (&["marker"], |theme| &mut theme.marker),
        (&["header", "header-fg"], |theme| &mut theme.header),
        (&["header-bg"], |theme| &mut theme.header_bg),
        (&["footer", "footer-fg"], |theme| &mut theme.footer),
        (&["footer-bg"], |theme| &mut theme.footer_bg),
        (&["gap-line"], |theme| &mut theme.gap_line),
    ];
    for &(names, field) in cases {
        for name in names {
            let mut expected = EMPTY_THEME;
            *field(&mut expected) = ColorAttr {
                color: Color(42),
                attr: Attr::BOLD,
            };
            assert_eq!(
                parse_theme(EMPTY_THEME, &format!("{name}:42:bold")),
                Ok((None, expected)),
                "{name}"
            );
        }
    }
}

#[test]
fn named_colors_and_attributes() {
    use sif_tui::tui::{Attr, ColorAttr, DEFAULT16};
    for (names, color) in [
        (&["black"][..], Color(0)),
        (&["red"][..], Color(1)),
        (&["green"][..], Color(2)),
        (&["yellow"][..], Color(3)),
        (&["blue"][..], Color(4)),
        (&["magenta"][..], Color(5)),
        (&["cyan"][..], Color(6)),
        (&["white"][..], Color(7)),
        (&["bright-black", "gray", "grey"][..], Color(8)),
        (&["bright-red"][..], Color(9)),
        (&["bright-green"][..], Color(10)),
        (&["bright-yellow"][..], Color(11)),
        (&["bright-blue"][..], Color(12)),
        (&["bright-magenta"][..], Color(13)),
        (&["bright-cyan"][..], Color(14)),
        (&["bright-white"][..], Color(15)),
        (&["-1"][..], Color(-1)),
        (&["255"][..], Color(255)),
        (&["#12b4FE"][..], Color(0x112b4fe)),
    ] {
        for name in names {
            let mut expected = EMPTY_THEME;
            expected.fg = ColorAttr::plain(color);
            assert_eq!(
                parse_theme(EMPTY_THEME, &format!("fg:{name}")),
                Ok((None, expected)),
                "{name}"
            );
        }
    }
    for (name, attr) in [
        ("regular", Attr::REGULAR),
        ("bold", Attr::BOLD),
        ("strong", Attr::BOLD),
        ("dim", Attr::DIM),
        ("strip", Attr::STRIP),
        ("italic", Attr::ITALIC),
        ("underline", Attr::UNDERLINE),
        ("blink", Attr::BLINK),
        ("reverse", Attr::REVERSE),
        ("strikethrough", Attr::STRIKE_THROUGH),
        ("underline-double", Attr::UNDERLINE | Attr::UL_STYLE_DOUBLE),
        ("underline-curly", Attr::UNDERLINE | Attr::UL_STYLE_CURLY),
        ("underline-dotted", Attr::UNDERLINE | Attr::UL_STYLE_DOTTED),
        ("underline-dashed", Attr::UNDERLINE | Attr::UL_STYLE_DASHED),
    ] {
        let mut expected = EMPTY_THEME;
        expected.nth.attr = attr;
        assert_eq!(
            parse_theme(EMPTY_THEME, &format!("nth:{name}")),
            Ok((None, expected)),
            "{name}"
        );
    }
    for (name, theme) in [
        ("dark", DARK256),
        ("light", LIGHT256),
        ("base16", DEFAULT16),
        ("16", DEFAULT16),
        ("bw", NO_COLOR_THEME),
        ("no", NO_COLOR_THEME),
    ] {
        assert_eq!(
            parse_theme(EMPTY_THEME, name),
            Ok((Some(theme), theme)),
            "{name}"
        );
    }
    let mut expected = DARK256;
    expected.fg = ColorAttr {
        attr: Attr::REGULAR | Attr::DIM,
        color: Color(1),
    };
    assert_eq!(
        parse_theme(
            EMPTY_THEME,
            "light, fg:blue DARK,\tFG:RED:bold:regular:dim:"
        ),
        Ok((Some(DARK256), expected))
    );
}

#[test]
fn border_spellings_and_preview_overrides() {
    use BorderShape::*;
    for (name, expected, preview_aliases) in [
        ("rounded", Rounded, &["border", "rounded"][..]),
        ("sharp", Sharp, &["sharp"][..]),
        ("bold", Bold, &[][..]),
        ("block", Block, &[][..]),
        ("thinblock", ThinBlock, &[][..]),
        ("double", Double, &[][..]),
        ("dashed", Dashed, &[][..]),
        ("horizontal", Horizontal, &[][..]),
        ("vertical", Vertical, &[][..]),
        ("top", Top, &["border-up"][..]),
        ("bottom", Bottom, &["border-down"][..]),
        ("left", Left, &[][..]),
        ("right", Right, &[][..]),
        ("line", Line, &[][..]),
        ("none", None, &["noborder"][..]),
        ("inline", Inline, &[][..]),
    ] {
        assert_eq!(parse_border(name, false), Ok(expected));
        if expected != Inline {
            let names = [format!("border-{name}")];
            for alias in names
                .iter()
                .map(String::as_str)
                .chain(preview_aliases.iter().copied())
            {
                let mut preview = default_preview_opts("cat");
                preview.border = Undefined;
                parse_preview_window(&mut preview, alias, false).unwrap();
                assert_eq!(
                    preview,
                    PreviewOpts {
                        border: expected,
                        ..default_preview_opts("cat")
                    },
                    "{alias}"
                );
            }
        }
    }
    assert!(parse_border("", false).is_err());
    assert!(parse(&["--list-border="]).is_err());
    let mut preview = default_preview_opts("cat");
    for (spec, expected) in [
        (
            "hidden,cycle,follow,wrap-word,noinfo",
            PreviewOpts {
                hidden: true,
                cycle: true,
                follow: true,
                wrap: true,
                wrap_word: true,
                info: false,
                ..default_preview_opts("cat")
            },
        ),
        (
            "nohidden,nocycle,nofollow,nowrap,info",
            default_preview_opts("cat"),
        ),
        (",:,", default_preview_opts("cat")),
    ] {
        parse_preview_window(&mut preview, spec, false).unwrap();
        assert_eq!(preview, expected, "{spec}");
    }
}

#[test]
fn panel_labels_and_borders_can_be_set_and_cleared_independently() {
    type Panel = fn(&Options) -> (&LabelOpts, BorderShape);
    let cases: &[(&str, Panel)] = &[
        ("border", |opts| (&opts.border_label, opts.border_shape)),
        ("list", |opts| (&opts.list_label, opts.list_border_shape)),
        ("input", |opts| (&opts.input_label, opts.input_border_shape)),
        ("header", |opts| {
            (&opts.header_label, opts.header_border_shape)
        }),
        ("footer", |opts| {
            (&opts.footer_label, opts.footer_border_shape)
        }),
        ("preview", |opts| (&opts.preview_label, opts.preview.border)),
        ("preview2", |opts| {
            (&opts.preview2_label, opts.preview2.border)
        }),
    ];
    for &(panel, get) in cases {
        let border = if panel == "border" {
            "border".into()
        } else {
            format!("{panel}-border")
        };
        let set = [
            format!("--{border}=bold"),
            format!("--{panel}-label=caption"),
            format!("--{panel}-label-pos=-3,bottom"),
        ];
        let mut args: Vec<_> = set.iter().map(String::as_str).collect();
        let opts = parsed(&args);
        let mut expected = LabelOpts {
            label: "caption".into(),
            column: -3,
            bottom: true,
        };
        assert_eq!(get(&opts), (&expected, BorderShape::Bold), "{panel}");
        let unset = [format!("--no-{border}"), format!("--no-{panel}-label")];
        args.extend(unset.iter().map(String::as_str));
        expected.label.clear();
        assert_eq!(
            get(&parsed(&args)),
            (&expected, BorderShape::None),
            "{panel}"
        );
    }
    assert_eq!(
        parsed(&["--header-lines-border=top", "--no-header-lines-border"]).header_lines_shape,
        BorderShape::Undefined
    );
    assert_eq!(
        parsed(&["--style=full:line", "--list-border"]).list_border_shape,
        BorderShape::Rounded
    );
    for (spec, column, bottom) in [
        ("3:bottom", 3, true),
        ("-2:TOP", -2, false),
        ("3,center", 0, false),
        ("bad,-3", -3, false),
    ] {
        let mut label = LabelOpts {
            label: "text".into(),
            column: 42,
            bottom: true,
        };
        parse_label_position(&mut label, spec).unwrap();
        assert_eq!(
            label,
            LabelOpts {
                label: "text".into(),
                column,
                bottom
            },
            "{spec}"
        );
    }
}

#[test]
fn spacing_height_and_popup_geometry() {
    let a = size(1.0, false);
    let b = size(2.5, true);
    let c = size(3.0, false);
    let d = size(49.0, true);
    for (input, sides) in [
        ("1", [a, a, a, a]),
        ("1,2.5%", [a, b, a, b]),
        ("1,2.5%,3", [a, b, c, b]),
        ("1,2.5%,3,49%", [a, b, c, d]),
    ] {
        let opts = parsed(&["--margin", input, "--padding", input]);
        assert_eq!((opts.margin, opts.padding), (sides, sides), "{input}");
    }
    let opts = parsed(&["--margin=1", "--padding=1", "--no-margin", "--no-padding"]);
    assert_eq!(
        (opts.margin, opts.padding),
        ([SizeSpec::default(); 4], [SizeSpec::default(); 4])
    );
    for (spec, size, percent, auto, inverse) in [
        ("0", 0.0, false, false, false),
        ("100%", 100.0, true, false, false),
        ("-25.5%", 25.5, true, false, true),
        ("~-30", 30.0, false, true, true),
        ("~42", 42.0, false, true, false),
    ] {
        assert_eq!(
            parse_height(spec, 11),
            Ok(HeightSpec {
                size,
                percent,
                auto,
                inverse,
                index: 11
            }),
            "{spec}"
        );
    }
    use WindowPosition::*;
    let half = size(50.0, true);
    let full = size(100.0, true);
    let rows = size(20.0, false);
    let wide = size(75.0, true);
    for (input, position, width, height, border) in [
        ("center", Center, half, half, false),
        ("border-native", Center, half, half, true),
        ("top", Up, full, half, false),
        ("bottom", Down, full, half, false),
        ("up,20", Up, full, rows, false),
        ("down:20", Down, full, rows, false),
        ("left,75%", Left, wide, full, false),
        ("right,75%", Right, wide, full, false),
        ("75%", Center, wide, wide, false),
        ("75%,20", Center, wide, rows, false),
        ("top,border-native,75%,20", Up, wide, rows, true),
    ] {
        assert_eq!(
            parse_tmux_options(input, 6),
            Ok(TmuxOptions {
                width,
                height,
                position,
                index: 6,
                border
            }),
            "{input}"
        );
    }
}

#[test]
fn info_and_scheme_names() {
    use Criterion::*;
    for (input, style, prefix) in [
        ("default", InfoStyle::Default, ""),
        ("right", InfoStyle::Right, ""),
        ("hidden", InfoStyle::Hidden, ""),
        ("inline", InfoStyle::Inline, " < "),
        ("inline-right", InfoStyle::InlineRight, ""),
        ("inline:", InfoStyle::Inline, ""),
        ("inline-right:x\ny", InfoStyle::InlineRight, "x y"),
    ] {
        let opts = parsed(&["--info", input]);
        assert_eq!(
            (opts.info_style, opts.info_prefix.as_str()),
            (style, prefix),
            "{input}"
        );
    }
    for (input, scheme, criteria) in [
        ("DEFAULT", "default", vec![Score, Length]),
        ("Path", "path", vec![Score, Pathname, Length]),
        ("HISTORY", "history", vec![Score]),
    ] {
        let opts = parsed(&["--scheme", input]);
        assert_eq!((opts.scheme.as_str(), opts.criteria), (scheme, criteria));
    }
    let opts = parsed(&["--scheme=history", "--tiebreak=chunk,begin,end,index"]);
    assert_eq!(
        (opts.scheme.as_str(), opts.criteria),
        ("history", vec![Score, Chunk, Begin, End])
    );
}

#[test]
fn delimiter_and_nth_effects_match_filter_mode() {
    // Output of fzf --filter= --accept-nth={1}/{2}/{3} for each delimiter and item.
    for (expression, input, expected) in [
        (r"[\d]+", "a42b٣c", "a/b٣c/"),
        (r"\d+", "a42b٣c", "a/b٣c/"),
        (r"\141+", "baac", "b/c/"),
        (r"\1", r"a\1b", "a/b/"),
        (r"\q", r"a\qb", "a/b/"),
        (r"\x61+", "baac", "b/c/"),
        ("(a)+", "baac", "b/c/"),
        (r"\x{61}+", "baac", "b/c/"),
        (r"\Q[ab]\E+", "z[ab]]x", "z/x/"),
        (r"[\Q]", r"a[\Q]b", "a/b/"),
        (r"\!+", "x!!y", "x/y/"),
        (r"(?P<id>a)+", "xaay", "x/y/"),
        (r"(?P:name>a)", "x(?P:name>a)y", "x/y/"),
        (r"a{1001}", "xa{1001}y", "x/y/"),
        (r"[[:digit:]]", "a1٣b", "a/٣b/"),
        (r"[\w]+", "a!b٣c", "/!/٣"),
        (r"[\s]+", "a \tb\u{a0}c", "a/b\u{a0}c/"),
        (r"[\D]+", "1ab2٣3", "1/2/3"),
        (r"[\W]+", "a!٣b!c", "a/b/c"),
        (r"[\S]+", " ab c ", " / / "),
        (r"\s+", "a \tb\u{a0}c", "a/b\u{a0}c/"),
        (r"\S+", " ab ٣ ", " / / "),
        (r"\D+", "1ab2٣3", "1/2/3"),
        (r"\w+", "!ab!٣!c", "!/!٣!/"),
        (r"\W+", "a!٣b!c", "a/b/c"),
        (r"\Qa\b\E+", r"xa\bby", "x/y/"),
        (r"[\Qa\E]", r"x[\Qa\E]y", "x/y/"),
        (r"\pL\d", "xa٣b4c", "xa٣/c/"),
        (r"\p{L}", "1a2", "1/2/"),
        ("[]a]+", "x]ay", "x/y/"),
        (r"[ab]\d", "xa1y٣b2z", "x/y٣/z"),
        ("[[a:]+", "x[a:y", "x/y/"),
        ("[][]+", "x[]y", "x/y/"),
        ("(?P<a_1>a)+", "xaay", "x/y/"),
        ("(?P<a-b>a)", "x(?P<a-b>a)y", "x/y/"),
        ("(?:a)+", "xaay", "x/y/"),
        ("(?is:A)+", "xaay", "x/y/"),
        ("(?ix:a)", "x(?ix:a)y", "x/y/"),
        // Unlike a POSIX or Unicode space class, Go's does not include the vertical tab.
        (r"\s+", "a\x0bb c", "a\x0bb/c/"),
        // Negated classes take a whole character.
        (r"x\S", "xαbxc", "/b/"),
        (r"x\D", "xαbxc", "/b/"),
        (r"x\W", "xαbxc", "/bxc/"),
        ("[+--]", "a,b", "a/b/"),
        ("a{2}", "xaaay", "x/ay/"),
        ("a{2,3}", "xaaaay", "x/ay/"),
        ("a{1000}", "xa{1000}y", "xa{1000}y//"),
    ] {
        for spelling in ["-d", "--delimiter"] {
            let opts = parsed(&[spelling, expression, "--accept-nth={1}/{2}/{3}"]);
            let tokens = tokenize(input.as_bytes(), &opts.delimiter);
            let transform = opts.accept_nth.unwrap()(&opts.delimiter);
            assert_eq!(
                apply_nth(&transform, &tokens, 0),
                expected.as_bytes(),
                "{expression}"
            );
        }
    }
    let opts = parsed(&["-d:", "--accept-nth=<{1}>"]);
    let transform = opts.accept_nth.unwrap()(&opts.delimiter);
    assert_eq!(
        apply_nth(&transform, &tokenize(b"a:b", &opts.delimiter), 0),
        b"<a>"
    );

    let opts = parsed(&["-d:", "-n2..", "--id-nth=-1", "--with-nth=<{-1}>{n}"]);
    assert_eq!(opts.nth, [Range { begin: 2, end: 0 }]);
    assert_eq!(opts.id_nth, [Range { begin: -1, end: 0 }]);
    assert_eq!(opts.with_nth_expr, "<{-1}>{n}");
    let tokens = tokenize(b"a:b:c", &opts.delimiter);
    let transform = opts.with_nth.unwrap()(&opts.delimiter);
    for (index, expected) in [(0, "<c>0"), (-1, "<c>"), (42, "<c>42")] {
        assert_eq!(apply_nth(&transform, &tokens, index), expected.as_bytes());
    }
}

#[test]
fn go_number_syntax_rounding_and_boundaries() {
    for (input, expected) in [
        ("-0x1.9p+4", -25.0),
        ("+0X_2p-1", 1.0),
        ("0x.8p-1", 0.25),
        ("-0x0p0", -0.0),
        ("1_2.5_0e+1", 125.0),
        ("0x1.00000000000008p0", 1.0),
        ("0x1.00000000000008001p0", 1.0000000000000002),
        ("0x1.000000000000080p0", 1.0),
        ("0x1.000000000000081p0", 1.0000000000000002),
        ("0x1.00000000000018p0", 1.0000000000000004),
        ("0x1000000000000000p-60", 1.0),
        ("0x1p-1022", f64::MIN_POSITIVE),
        ("0x1p-1023", f64::from_bits(0x0008_0000_0000_0000)),
        ("0x1p-1074", f64::from_bits(1)),
        ("0x1p-1075", 0.0),
        ("0x1.0000000000000001p-1075", f64::from_bits(1)),
        ("0x1p-1138", 0.0),
        ("0x1p-2000", 0.0),
        ("0x1.fffffffffffffp1023", f64::MAX),
        ("INF", f64::INFINITY),
        ("+Infinity", f64::INFINITY),
        ("-inf", f64::NEG_INFINITY),
        ("-INFINITY", f64::NEG_INFINITY),
    ] {
        assert_eq!(
            parse_float(input).map(f64::to_bits),
            Ok(expected.to_bits()),
            "{input}"
        );
    }
    for input in [
        "0x1p1024",
        "0x1p1025",
        "0x1.fffffffffffff8p1023",
        "1e999",
        "1__0",
        "0x1",
        "0x1p_0",
        "-NaN",
        " 0",
        "0 ",
    ] {
        assert_eq!(parse_float(input), Err(()), "{input}");
    }
    for (input, nanos) in [
        ("+0", 0),
        ("-0s", 0),
        ("1ns", 1),
        ("1.1ns", 1),
        (".025ms", 25_000),
        ("1.5us", 1_500),
        ("1.5µs", 1_500),
        ("1.5μs", 1_500),
        ("1h2m3s4ms5us6ns", 3_723_004_005_006),
        ("-.25s32ms", -282_000_000),
        (".123456789123456789123456789s", 123_456_789),
        ("0.90000000000000000000s", 900_000_000),
        ("1.s", 1_000_000_000),
        ("9223372036854775807ns", i64::MAX),
        ("-9223372036854775808ns", i64::MIN),
    ] {
        assert_eq!(parsed(&["--bench", input]).bench, nanos, "{input}");
    }
}

#[test]
fn style_presets_define_all_pane_borders() {
    use BorderShape::{Line, Rounded, Sharp, Undefined};
    for (spec, borders, preview_info, info_style, cursor_line) in [
        (
            "default",
            [
                Undefined, Undefined, Undefined, Undefined, Undefined, Rounded, Rounded,
            ],
            true,
            InfoStyle::Default,
            false,
        ),
        (
            "MINIMAL",
            [Undefined, Undefined, Undefined, Undefined, Line, Line, Line],
            false,
            InfoStyle::Default,
            false,
        ),
        (
            "full",
            [
                Undefined, Rounded, Rounded, Rounded, Rounded, Rounded, Rounded,
            ],
            true,
            InfoStyle::InlineRight,
            true,
        ),
        (
            "full:sharp",
            [Undefined, Sharp, Sharp, Sharp, Sharp, Sharp, Sharp],
            true,
            InfoStyle::InlineRight,
            true,
        ),
        (
            "full:line",
            [Line, Undefined, Line, Line, Line, Line, Line],
            true,
            InfoStyle::InlineRight,
            true,
        ),
    ] {
        let opts = parsed(&["--style", spec]);
        assert_eq!(
            [
                opts.border_shape,
                opts.list_border_shape,
                opts.input_border_shape,
                opts.header_border_shape,
                opts.footer_border_shape,
                opts.preview.border,
                opts.preview2.border,
            ],
            borders,
            "{spec}"
        );
        assert_eq!(
            (
                opts.preview.info,
                opts.preview2.info,
                opts.info_style,
                opts.cursor_line
            ),
            (preview_info, preview_info, info_style, cursor_line),
            "{spec}"
        );
    }
}
