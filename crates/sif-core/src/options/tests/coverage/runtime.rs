use super::*;
use crate::actions::Action;

#[test]
fn runtime_minimum_height_counts_only_visible_absolute_rows() {
    let cases: &[(&[&str], i32)] = &[
        (&[], -10),
        (&["--height=0%"], -10),
        (&["--height=12"], -10),
        (&["--height=40%", "--min-height=0"], 0),
        (&["--height=40%", "--min-height=3"], 3),
        (&["--height=40%"], 12),
        (&["--height=40%", "--no-input"], 10),
        (&["--height=40%", "--header=a\nb\nc"], 15),
        (&["--height=40%", "--info=inline"], 11),
        (&["--height=40%", "--input-border=top", "--no-info"], 12),
        (
            &[
                "--height=40%",
                "--border=top",
                "--list-border=double",
                "--input-border=bottom",
            ],
            16,
        ),
        (
            &[
                "--height=40%",
                "--header-border=rounded",
                "--header=a\nb",
                "--header-lines=3",
            ],
            21,
        ),
        (
            &[
                "--height=40%",
                "--header-border=rounded",
                "--header-lines-border=bottom",
                "--header-lines=1",
            ],
            14,
        ),
        (
            &[
                "--height=40%",
                "--preview=cat",
                "--preview-window=up,border-line",
            ],
            23,
        ),
        (
            &[
                "--height=40%",
                "--preview=cat",
                "--preview-window=up,border-bold",
            ],
            24,
        ),
        (&["--height=40%", "--preview-window=up,border-line"], 12),
        (
            &["--height=40%", "--preview=cat", "--preview-window=up,0"],
            12,
        ),
        (
            &["--height=40%", "--preview=cat", "--preview-window=down"],
            12,
        ),
        (
            &["--height=40%", "--margin=2,3%,4,5%", "--padding=1%,0,3,0"],
            21,
        ),
        (&["--height=40%", "--margin=9223372036854775807"], i32::MAX),
    ];
    for &(args, expected) in cases {
        let mut opts = parsed(args);
        post_process_options(&mut opts);
        assert_eq!(opts.min_height, expected, "{args:?}");
    }
}

#[test]
fn runtime_markers_are_padded_to_the_same_display_width() {
    type MarkerCase<'a> = (&'a [&'a str], &'a str, [&'a str; 3], &'a str, &'a str);
    let cases: &[MarkerCase<'_>] = &[
        (&[], "┃", ["╻", "┃", "╹"], "▌", "┈"),
        (&["--no-unicode"], ">", [".", "|", "'"], ">", "-"),
        (&["--marker-multi-line="], "", ["", "", ""], "▌", "┈"),
        (&["--marker="], "", ["", "", ""], "▌", "┈"),
        (&["--marker=界"], "界", ["╻ ", "┃ ", "╹ "], "▌", "┈"),
        (
            &["--marker=X", "--marker-multi-line=天地人"],
            "X ",
            ["天", "地", "人"],
            "▌",
            "┈",
        ),
        (
            &["--marker=·", "--ambidouble"],
            "·",
            ["╻ ", "┃ ", "╹ "],
            "▌",
            "┈",
        ),
        (
            &["--marker=x", "--marker-multi-line="],
            "x",
            [" ", " ", " "],
            "▌",
            "┈",
        ),
    ];
    for &(args, marker, multi, pointer, gap) in cases {
        let mut opts = parsed(args);
        post_process_options(&mut opts);
        assert_eq!(
            (
                opts.marker.as_deref(),
                opts.marker_multi,
                opts.pointer.as_deref(),
                opts.gap_line.as_deref()
            ),
            (
                Some(marker),
                Some(multi.map(str::to_owned)),
                Some(pointer),
                Some(gap)
            ),
            "{args:?}"
        );
    }
    assert_eq!(
        parse_marker_multi_line("e\u{301}xy"),
        Ok(["e\u{301}", "x", "y"].map(str::to_owned))
    );
    assert_eq!(
        parse_marker_multi_line("a界bcd"),
        Ok(["a界", "bc", "d"].map(str::to_owned))
    );
}

#[test]
fn border_geometry_and_separator_matrix() {
    use BorderShape::*;
    for (shape, lines, columns, facing_default, facing_reverse) in [
        (None, 0, 0, false, false),
        (Rounded, 2, 6, true, true),
        (Horizontal, 2, 0, true, true),
        (Vertical, 0, 6, false, false),
        (Top, 1, 0, true, false),
        (Bottom, 1, 0, false, true),
        (Left, 0, 3, false, false),
        (Right, 0, 3, false, false),
        (Line, 0, 0, true, true),
    ] {
        assert_eq!(
            (border_lines(shape), border_columns(shape, 2)),
            (lines, columns),
            "{shape:?}"
        );
        assert_eq!(
            input_border_faces_list(LayoutType::Default, shape),
            facing_default,
            "{shape:?}"
        );
        assert_eq!(
            input_border_faces_list(LayoutType::ReverseList, shape),
            facing_default,
            "{shape:?}"
        );
        assert_eq!(
            input_border_faces_list(LayoutType::Reverse, shape),
            facing_reverse,
            "{shape:?}"
        );
    }
    for (style, absent, present) in [
        (InfoStyle::Default, false, false),
        (InfoStyle::Right, false, false),
        (InfoStyle::Inline, true, true),
        (InfoStyle::InlineRight, true, false),
        (InfoStyle::Hidden, true, false),
    ] {
        assert_eq!(
            (
                no_separator_line(style, false),
                no_separator_line(style, true)
            ),
            (absent, present)
        );
    }
    for (args, suppressed) in [
        (&["--no-input"][..], true),
        (&["--no-info"][..], false),
        (&["--no-info", "--no-separator"][..], true),
        (&["--no-info", "--input-border=top"][..], true),
        (&["--no-info", "--input-border=bottom"][..], false),
        (
            &["--no-info", "--input-border=top", "--separator=-"][..],
            false,
        ),
    ] {
        let mut opts = parsed(args);
        post_process_options(&mut opts);
        assert_eq!(opts.no_separator_line(), suppressed, "{args:?}");
    }
}

#[test]
fn environment_and_runtime_defaults_are_deterministic() {
    for (color_env, width_env, no_color, ambidouble) in [
        (None, None, false, false),
        (Some(""), Some("0"), false, false),
        (Some("0"), Some("1"), true, true),
        (Some("yes"), Some("true"), true, false),
    ] {
        let env = |name: &str| match name {
            "NO_COLOR" => color_env.map(str::to_owned),
            "RUNEWIDTH_EASTASIAN" => width_env.map(str::to_owned),
            _ => None,
        };
        let opts = default_options(&env);
        let (base, theme) = if no_color {
            (Some(NO_COLOR_THEME), NO_COLOR_THEME)
        } else {
            (None, EMPTY_THEME)
        };
        assert_eq!(
            (opts.base_theme, opts.theme, opts.ambidouble),
            (base, Some(theme), ambidouble)
        );
        assert_eq!(opts.min_height, -10);
        assert_eq!(
            (opts.sort, opts.hscroll_off, opts.scroll_off, opts.tabstop),
            (1000, 10, 3, 8)
        );
        assert_eq!(
            opts.walker_opts,
            WalkerOpts {
                file: true,
                dir: false,
                hidden: true,
                follow: true
            }
        );
        assert_eq!(opts.walker_root, ["."]);
        assert_eq!(opts.walker_skip, [".git", "node_modules"]);
    }
    for (args, scheme, criteria) in [
        (
            &[][..],
            "path",
            vec![Criterion::Score, Criterion::Pathname, Criterion::Length],
        ),
        (
            &["--bind=start:transform(echo up)"][..],
            "default",
            vec![Criterion::Score, Criterion::Length],
        ),
        (
            &["--bind=start:up"][..],
            "path",
            vec![Criterion::Score, Criterion::Pathname, Criterion::Length],
        ),
        (&["--tiebreak=index"][..], "default", vec![Criterion::Score]),
    ] {
        let env = |name: &str| {
            assert!(matches!(name, "NO_COLOR" | "RUNEWIDTH_EASTASIAN"), "{name}");
            None
        };
        let opts = parse_options_with_env(false, &strings(args), &env, true).unwrap();
        assert_eq!((opts.scheme.as_str(), opts.criteria), (scheme, criteria));
    }
}

#[test]
fn popup_precedence_controls_adaptive_height_validation() {
    for (args, use_popup, error) in [
        (["--height=~20", "--margin=2%", "--popup"], true, None),
        (
            ["--popup", "--margin=2%", "--height=~20"],
            false,
            Some("adaptive height is not compatible with top/bottom percent margin"),
        ),
        (["--height=20", "--margin=2%", "--popup"], true, None),
    ] {
        let env = |name: &str| matches!(name, "TMUX" | "ZELLIJ").then(|| "1".into());
        let parsed = parse_options_with_env(false, &strings(&args), &env, false);
        if let Some(error) = error {
            assert_eq!(parsed.err().as_deref(), Some(error));
            continue;
        }
        let opts = parsed.unwrap();
        assert_eq!(
            (opts.use_tmux(&env), opts.use_zellij(&env)),
            (use_popup, use_popup)
        );
        let empty = |_: &str| Some(String::new());
        let missing = |_: &str| None;
        assert_eq!(
            (opts.use_tmux(&empty), opts.use_zellij(&missing)),
            (false, false)
        );
    }
}

#[test]
fn extracting_start_reload_preserves_the_other_actions() {
    let mut opts = parsed(&["--bind=start:up+reload(first)+print(keep)+reload-sync(second)+down"]);
    assert!(opts.has_reload_or_transform_on_start());
    assert_eq!(opts.extract_reload_on_start(), "second");
    assert_eq!(
        opts.keymap[&EventType::Start.into()],
        [
            Action::new(Up),
            Action {
                a: "keep".into(),
                ..Action::new(Print)
            },
            Action::new(Down),
        ]
    );
    assert!(!opts.has_reload_or_transform_on_start());
    assert_eq!(opts.extract_reload_on_start(), "");
    assert_eq!(parsed(&[]).extract_reload_on_start(), "");
}

#[test]
fn tracking_states_are_distinct() {
    for (value, expected) in [
        (TRACK_DISABLED, (true, false, false)),
        (TRACK_ENABLED, (false, true, false)),
        (track_current(29), (false, false, true)),
        (
            TrackOption {
                enabled: false,
                index: Some(29),
            },
            (true, false, false),
        ),
    ] {
        assert_eq!(
            (value.disabled(), value.global(), value.current()),
            expected,
            "{value:?}"
        );
    }
    assert_eq!(
        track_current(29),
        TrackOption {
            enabled: true,
            index: Some(29)
        }
    );
}

#[test]
fn preview_geometry_and_content_layout_have_independent_inputs() {
    let base = default_preview_opts("cat");
    let mut changed = base.clone();
    assert!(base.same_geometry(&changed));
    assert!(base.same_content_layout(&changed));
    for update in [
        (|p: &mut PreviewOpts| p.position = WindowPosition::Up) as fn(&mut PreviewOpts),
        |p| p.size = size(0.0, false),
        |p| p.drag_size = 10,
        |p| p.border = BorderShape::Line,
        |p| p.hidden = true,
    ] {
        changed = base.clone();
        update(&mut changed);
        assert_eq!(
            (
                base.same_geometry(&changed),
                base.same_content_layout(&changed)
            ),
            (false, true),
            "{changed:?}"
        );
    }
    for update in [
        (|p: &mut PreviewOpts| p.wrap = true) as fn(&mut PreviewOpts),
        |p| p.wrap_word = true,
        |p| p.info = false,
        |p| p.header_lines = 2,
        |p| p.scroll = "+2".into(),
    ] {
        changed = base.clone();
        update(&mut changed);
        assert_eq!(
            (
                base.same_geometry(&changed),
                base.same_content_layout(&changed)
            ),
            (true, false),
            "{changed:?}"
        );
    }
    use WindowPosition::*;
    for (position, border, reverse_border, vertical) in [
        (Up, BorderShape::Bottom, BorderShape::Bottom, true),
        (Down, BorderShape::Top, BorderShape::Top, true),
        (Left, BorderShape::Right, BorderShape::Right, false),
        (Right, BorderShape::Left, BorderShape::Left, false),
        (Next, BorderShape::Top, BorderShape::Bottom, true),
        (Center, BorderShape::Line, BorderShape::Line, false),
    ] {
        let mut preview = PreviewOpts {
            position,
            border: BorderShape::Line,
            ..base.clone()
        };
        assert_eq!(
            (
                preview.border(LayoutType::Default),
                preview.border(LayoutType::Reverse),
                preview.above_or_below()
            ),
            (border, reverse_border, vertical)
        );
        preview.size = size(0.0, false);
        assert!(!preview.above_or_below());
        assert!(!preview.visible());
        preview.alternative = Some(Box::new(base.clone()));
        assert!(preview.visible());
        preview.alternative.as_mut().unwrap().size = preview.size;
        assert!(!preview.visible());
    }
}

#[test]
fn preview_toggle_clears_a_one_off_reveal_and_size_format_keeps_the_unit() {
    let mut preview = PreviewOpts {
        restore_hidden: true,
        ..default_preview_opts("cat")
    };
    preview.toggle();
    assert_eq!(
        preview,
        PreviewOpts {
            hidden: true,
            ..default_preview_opts("cat")
        }
    );
    preview.toggle();
    assert_eq!(preview, default_preview_opts("cat"));
    for (value, display) in [
        (size(20.5, true), "20%"),
        (size(15.0, false), "15"),
        (size(0.0, false), "0"),
    ] {
        assert_eq!(value.to_string(), display);
    }
}

#[test]
fn double_click_follows_enter_unless_it_is_bound() {
    for (bindings, expected) in [
        ("enter:up", ActionType::Up),
        ("enter:up,double-click:down", ActionType::Down),
    ] {
        let opts = opts_for(&["--bind", bindings]);
        let actions = &opts.keymap[&EventType::DoubleClick.into()];
        assert_eq!(actions.len(), 1, "{bindings}");
        assert_eq!(actions[0].t, expected, "{bindings}");
    }
}

#[test]
fn history_may_hold_a_single_entry() {
    assert!(parse(&["--history-size=1"]).is_ok());
    assert!(parse(&["--history-size=0"]).is_err());
}
