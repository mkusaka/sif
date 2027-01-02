use super::*;
use crate::actions::{
    ActionType::{self, *},
    default_keymap, parse_key_chords, parse_keymap,
};
use crate::tokenizer::{join_tokens, tokenize};
use sif_tui::tui::{Color, DARK256, EventType, LIGHT256, alt_key, ctrl_alt_key, hex_to_color, key};

fn strings(input: &[&str]) -> Vec<String> {
    input.iter().map(|s| (*s).into()).collect()
}
fn parse(words: &[&str]) -> Result<Options, String> {
    parse_options_with_env(false, &strings(words), &|_| None, false)
}
fn opts_for(words: &[&str]) -> Options {
    let mut opts = default_options(&|_| None);
    parse_args(&mut 0, &mut opts, &strings(words)).unwrap();
    post_process_options(&mut opts);
    opts
}

#[test]
fn delimiter_regex() {
    for (input, expected) in [
        (".", "."),
        ("|", "|"),
        ("[0-9", "[0-9"),
        ("\t", "\t"),
        ("\\t", "\t"),
    ] {
        assert!(
            matches!(delimiter_regexp(input), Delimiter::Literal(s) if s == expected.as_bytes())
        );
    }
    assert!(matches!(delimiter_regexp("[0-9]"), Delimiter::Regex(re) if re.as_str() == "[0-9]"));
    assert!(matches!(delimiter_regexp("\t+"), Delimiter::Regex(_)));
}

fn token_strings(input: &str, delim: &Delimiter) -> Vec<Vec<u8>> {
    tokenize(input.as_bytes(), delim)
        .into_iter()
        .map(|t| join_tokens(&[t]))
        .collect()
}

#[test]
fn delimiter_regex_string() {
    let delim = delimiter_regexp("*");
    assert!(matches!(delim, Delimiter::Literal(_)));
    assert_eq!(
        token_strings("-*--*---**---", &delim),
        [b"-*".as_slice(), b"--*", b"---*", b"*", b"---"]
    );
}

#[test]
fn delimiter_regex_regex() {
    let delim = delimiter_regexp(r"--\*");
    assert!(matches!(delim, Delimiter::Regex(_)));
    assert_eq!(
        token_strings("-*--*---**---", &delim),
        [b"-*--*".as_slice(), b"---*", b"*---"]
    );
}

#[test]
fn delimiter_regex_regex_caret() {
    let delim = delimiter_regexp(r"(^\s*|\s+)");
    assert!(matches!(delim, Delimiter::Regex(_)));
    let tokens = token_strings("foo  bar baz", &delim);
    assert_eq!(tokens.len(), 4);
    assert_eq!(tokens, [b"".as_slice(), b"foo  ", b"bar ", b"baz"]);
}

#[test]
fn split_nth() {
    assert_eq!(
        super::split_nth("..").unwrap(),
        [Range { begin: 0, end: 0 }]
    );
    let expected = [
        (0, 3),
        (0, 0),
        (2, 3),
        (4, 0),
        (-3, -2),
        (0, 0),
        (2, 2),
        (-2, -2),
        (2, -2),
        (0, 0),
    ];
    let actual = super::split_nth("..3,1..,2..3,4..-1,-3..-2,..,2,-2,2..-2,1..-1").unwrap();
    assert_eq!(actual.len(), 10);
    assert_eq!(
        actual.iter().map(|r| (r.begin, r.end)).collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn irrelevant_nth() {
    assert!(opts_for(&["--nth", "..", "-x"]).nth.is_empty());
    for expr in ["..,3", "3,1..", "..-1,1"] {
        assert!(opts_for(&["--nth", expr, "+x"]).nth.is_empty());
        assert_eq!(opts_for(&["--nth", expr, "+x", "-x"]).nth.len(), 2);
    }
}

#[test]
fn parse_keys() {
    use EventType::*;
    let cases: &[(_, &[(BindingEvent, &str)])] = &[
        (
            "ctrl-z,alt-z,f2,@,Alt-a,!,ctrl-G,J,g,ctrl-alt-a,ALT-enter,alt-SPACE",
            &[
                (CtrlZ.into(), "ctrl-z"),
                (F2.into(), "f2"),
                (CtrlG.into(), "ctrl-G"),
                (alt_key('z').into(), "alt-z"),
                (key('@').into(), "@"),
                (alt_key('a').into(), "Alt-a"),
                (key('!').into(), "!"),
                (key('J').into(), "J"),
                (key('g').into(), "g"),
                (ctrl_alt_key('a').into(), "ctrl-alt-a"),
                (ctrl_alt_key('m').into(), "ALT-enter"),
                (alt_key(' ').into(), "alt-SPACE"),
            ],
        ),
        (
            "enter,Return,space,tab,btab,esc,up,down,left,right",
            &[
                (Enter.into(), "Return"),
                (key(' ').into(), "space"),
                (Tab.into(), "tab"),
                (ShiftTab.into(), "btab"),
                (Esc.into(), "esc"),
                (Up.into(), "up"),
                (Down.into(), "down"),
                (Left.into(), "left"),
                (Right.into(), "right"),
            ],
        ),
        (
            "Tab,Ctrl-I,PgUp,page-up,pgdn,Page-Down,Home,End,Alt-BS,Alt-BSpace,shift-left,shift-right,btab,shift-tab,return,Enter,bspace",
            &[
                (Tab.into(), "Ctrl-I"),
                (PageUp.into(), "page-up"),
                (PageDown.into(), "Page-Down"),
                (Home.into(), "Home"),
                (End.into(), "End"),
                (AltBackspace.into(), "Alt-BSpace"),
                (ShiftLeft.into(), "shift-left"),
                (ShiftRight.into(), "shift-right"),
                (ShiftTab.into(), "shift-tab"),
                (Enter.into(), "Enter"),
                (Backspace.into(), "bspace"),
            ],
        ),
    ];
    for (input, checks) in cases {
        let (pairs, _) = parse_key_chords(input, "").unwrap();
        assert_eq!(pairs.len(), checks.len());
        for (event, text) in *checks {
            assert_eq!(&pairs[event], text);
        }
    }
}

#[test]
fn parse_keys_with_comma() {
    for (input, chars) in [
        (" ,", " "),
        (",", ","),
        (",,a,b", "ab,"),
        ("a,b,,", "ab,"),
        ("a,,,b", "ab,"),
        ("a,,,b,c", "abc,"),
        (",,,", ","),
    ] {
        let (pairs, _) = parse_key_chords(input, "").unwrap();
        assert_eq!(pairs.len(), chars.chars().count());
        for c in chars.chars() {
            assert_eq!(pairs[&key(c).into()], c.to_string());
        }
    }
    let (pairs, _) = parse_key_chords(",ALT-,,", "").unwrap();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[&alt_key(',').into()], "ALT-,");
}

#[test]
fn bind() {
    fn check(map: &Keymap, event: impl Into<BindingEvent>, arg: &str, types: &[ActionType]) {
        let actions = &map[&event.into()];
        assert_eq!(actions.len(), types.len());
        assert_eq!(actions.iter().map(|a| a.t).collect::<Vec<_>>(), types);
        if !arg.is_empty() {
            assert_eq!(actions[0].a, arg);
        }
    }
    let mut map = default_keymap();
    check(&map, EventType::CtrlA, "", &[BeginningOfLine]);
    parse_keymap(&mut map, concat!("ctrl-a:kill-line,ctrl-b:toggle-sort+up+down,c:page-up,alt-z:page-down,",
        "f1:execute(ls {+})+abort+execute(echo \n{+})+select-all,f2:execute/echo {}, {}, {}/,f3:execute[echo '({})'],f4:execute;less {};,",
        "alt-a:execute-Multi@echo (,),[,],/,:,;,%,{}@,alt-b:execute;echo (,),[,],/,:,@,%,{};,",
        "x:Execute(foo+bar),X:execute/bar+baz/,f1:+first,f1:+top,,:abort,::accept,+:execute:++\nfoobar,Y:execute(baz)+up")).unwrap();
    check(&map, EventType::CtrlA, "", &[KillLine]);
    check(&map, EventType::CtrlB, "", &[ToggleSort, Up, Down]);
    check(&map, key('c'), "", &[PageUp]);
    check(&map, key(','), "", &[Abort]);
    check(&map, key(':'), "", &[Accept]);
    check(&map, alt_key('z'), "", &[PageDown]);
    check(
        &map,
        EventType::F1,
        "ls {+}",
        &[Execute, Abort, Execute, SelectAll, First, First],
    );
    check(&map, EventType::F2, "echo {}, {}, {}", &[Execute]);
    check(&map, EventType::F3, "echo '({})'", &[Execute]);
    check(&map, EventType::F4, "less {}", &[Execute]);
    check(&map, key('x'), "foo+bar", &[Execute]);
    check(&map, key('X'), "bar+baz", &[Execute]);
    check(
        &map,
        alt_key('a'),
        "echo (,),[,],/,:,;,%,{}",
        &[ExecuteMulti],
    );
    check(&map, alt_key('b'), "echo (,),[,],/,:,@,%,{}", &[Execute]);
    check(&map, key('+'), "++\nfoobar,Y:execute(baz)+up", &[Execute]);
    for (idx, delim) in "~!@#$%^&*|;/".chars().enumerate() {
        let c = char::from(b'0' + (idx % 10) as u8);
        parse_keymap(&mut map, &format!("{c}:execute{delim}foobar{delim}")).unwrap();
        check(&map, key(c), "foobar", &[Execute]);
    }
    parse_keymap(&mut map, "f1:abort").unwrap();
    check(&map, EventType::F1, "", &[Abort]);
}

#[test]
fn parse_every_event() {
    let (pairs, _) = parse_key_chords("every(2),every(0.5)", "").unwrap();
    assert_eq!(pairs.len(), 2);
    assert_eq!(pairs[&BindingEvent::Every(2000)], "every(2)");
    assert_eq!(pairs[&BindingEvent::Every(500)], "every(0.5)");
    let (pairs, _) = parse_key_chords("every(0.001)", "").unwrap();
    assert_eq!(pairs[&BindingEvent::Every(10)], "every(0.001)");
    for bad in [
        "every(0)",
        "every(-1)",
        "every(abc)",
        "every()",
        "every(2147484)",
    ] {
        assert!(parse_key_chords(bad, "").is_err(), "{bad}");
    }
}

#[test]
fn color_spec() {
    let (base, dark) = parse_theme(DARK256, "dark").unwrap();
    assert_eq!(Some(dark), base);
    assert_eq!(dark, DARK256);
    // Color themes are owned values, never pointers to initialized theme state.
    assert!(!std::ptr::eq(&dark, &DARK256));
    let (base, light) = parse_theme(DARK256, "dark,light").unwrap();
    assert_eq!(Some(light), base);
    assert_ne!(light, DARK256);
    assert_eq!(light, LIGHT256);
    assert!(!std::ptr::eq(&light, &DARK256));
    let (_, mut customized) = parse_theme(DARK256, "fg:231,bg:232").unwrap();
    assert_eq!(customized.fg.color, Color(231));
    assert_eq!(customized.bg.color, Color(232));
    assert_ne!(customized, DARK256);
    customized.fg = DARK256.fg;
    customized.bg = DARK256.bg;
    assert_eq!(customized, DARK256);
    let (_, customized) = parse_theme(DARK256, "fg:231,dark   bg:232").unwrap();
    assert_eq!(customized.fg, DARK256.fg);
    assert_ne!(customized.bg, DARK256.bg);
    let (_, customized) =
        parse_theme(DARK256, "hl-bg:1,current-hl-bg:2,selected-hl-bg:3:bold").unwrap();
    assert_eq!(customized.match_bg.color, Color(1));
    assert_eq!(customized.current_match_bg.color, Color(2));
    assert_eq!(customized.selected_match_bg.color, Color(3));
    let (_, customized) = parse_theme(DARK256, "hl-bg+:#ff0000").unwrap();
    assert_eq!(customized.current_match_bg.color, hex_to_color("#ff0000"));
}

#[test]
fn default_ctrl_np() {
    use EventType::{CtrlN, CtrlP};
    let path = std::env::current_dir()
        .unwrap()
        .join(format!(".sif-options-history-{}", std::process::id()));
    std::fs::File::create(&path).unwrap();
    let h = format!("--history={}", path.display());
    for (words, event, expected) in [
        (vec![], CtrlN, DownMatch),
        (vec![], CtrlP, UpMatch),
        (vec!["--bind=ctrl-n:accept"], CtrlN, Accept),
        (vec!["--bind=ctrl-p:accept"], CtrlP, Accept),
        (vec![&h], CtrlN, NextHistory),
        (vec![&h], CtrlP, PrevHistory),
        (vec![&h, "--bind=ctrl-n:accept"], CtrlN, Accept),
        (vec![&h, "--bind=ctrl-n:accept"], CtrlP, PrevHistory),
        (vec![&h, "--bind=ctrl-p:accept"], CtrlN, NextHistory),
        (vec![&h, "--bind=ctrl-p:accept"], CtrlP, Accept),
    ] {
        assert_eq!(opts_for(&words).keymap[&event.into()][0].t, expected);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn toggle() {
    assert!(!opts_for(&[]).toggle_sort);
    assert!(opts_for(&["--bind=a:toggle-sort"]).toggle_sort);
    assert!(!opts_for(&["--bind=a:toggle-sort", "--bind=a:up"]).toggle_sort);
}

#[test]
fn preview_action_order_around_wait() {
    let opts = opts_for(&[
        "--bind=a:preview(echo a)+hide-preview+wait+down+show-preview+change-preview-window(up)+wait+up+toggle-preview",
    ]);
    let actions = &opts.keymap[&key('a').into()];
    let wanted = [
        HidePreview,
        Preview,
        Wait,
        ShowPreview,
        ChangePreviewWindow,
        Down,
        Wait,
        TogglePreview,
        Up,
    ];
    assert_eq!(actions.len(), wanted.len());
    assert_eq!(actions.iter().map(|act| act.t).collect::<Vec<_>>(), wanted);
}

#[test]
fn scrollbar_characters() {
    for chars in ["", "|", "|#", "|#┃"] {
        assert!(
            parse(&[&format!("--scrollbar={chars}")]).is_ok(),
            "{chars:?}"
        );
    }
    for chars in ["abcd", "|#界", "|#\u{0301}"] {
        assert!(
            parse(&[&format!("--scrollbar={chars}")]).is_err(),
            "{chars:?}"
        );
    }
}

#[test]
fn preview2_options() {
    let opts = parse(&[
        "--preview", "cat {}", "--preview-window=left,40%,<30(up)",
        "--preview2=echo {}", "--preview2-window", "30%,follow,cycle,wrap-word,hidden,~2,+12",
        "--preview2-border=double", "--preview2-label=Second", "--preview2-label-pos=-3:bottom",
        "--preview2-wrap-sign=>>", "--color=preview2-fg:1,preview2-bg:2,preview2-border:3,preview2-label:4,preview2-scrollbar:5",
    ]).unwrap();
    let p = &opts.preview;
    assert_eq!(p.command, "cat {}");
    assert_eq!(p.position, WindowPosition::Left);
    assert_eq!(p.threshold, 30);
    assert_eq!(
        p.alternative.as_deref().unwrap().position,
        WindowPosition::Up
    );
    assert!(!p.wrap && !p.hidden);
    assert!(opts.preview_label.label.is_empty() && opts.preview_wrap_sign.is_none());
    let p = &opts.preview2;
    assert_eq!(p.command, "echo {}");
    assert_eq!(
        p.size,
        SizeSpec {
            size: 30.0,
            percent: true
        }
    );
    assert_eq!(p.border, BorderShape::Double);
    assert!(p.wrap && p.wrap_word && p.hidden && p.cycle && p.follow);
    assert_eq!(p.header_lines, 2);
    assert_eq!(p.scroll, "+12");
    assert_eq!(
        opts.preview2_label,
        LabelOpts {
            label: "Second".into(),
            column: -3,
            bottom: true
        }
    );
    assert_eq!(opts.preview2_wrap_sign.as_deref(), Some(">>"));
    let theme = opts.theme.unwrap();
    assert_eq!(
        [
            theme.preview2_fg.color,
            theme.preview2_bg.color,
            theme.preview2_border.color,
            theme.preview2_label.color,
            theme.preview2_scrollbar.color
        ],
        [Color(1), Color(2), Color(3), Color(4), Color(5)]
    );
    let opts = opts_for(&[
        "--preview=cat",
        "--preview2=echo",
        "--preview2-label=B",
        "--no-preview2",
        "--no-preview2-label",
        "--no-preview2-border",
    ]);
    assert_eq!(opts.preview.command, "cat");
    assert!(opts.preview2.command.is_empty() && opts.preview2_label.label.is_empty());
    assert_eq!(opts.preview2.border, BorderShape::None);
    assert_eq!(
        opts.preview2.size,
        SizeSpec {
            size: 50.0,
            percent: true
        }
    );
}

#[test]
fn preview2_option_errors() {
    for (arg, want) in [
        ("--preview2-wrap", "unknown option: --preview2-wrap"),
        (
            "--no-preview2=foo",
            "unexpected value for --no-preview2: foo",
        ),
    ] {
        assert_eq!(parse(&[arg]).err().unwrap(), want);
    }
}

#[test]
fn preview2_position() {
    for token in [
        "up", "top", "down", "bottom", "left", "right", "next", "<30(20%)",
    ] {
        for arg in [
            format!("--preview2-window=wrap,{token}"),
            format!("--bind=a:change-preview2-window(20%|{token})"),
        ] {
            assert!(parse(&[&arg]).is_err(), "{arg}");
        }
    }
}

#[test]
fn preview2_actions() {
    for name in [
        "preview2",
        "change-preview2",
        "change-preview2-label",
        "transform-preview2-label",
        "bg-transform-preview2-label",
        "change-preview2-window",
        "toggle-preview2",
        "show-preview2",
        "hide-preview2",
        "refresh-preview2",
        "toggle-preview2-wrap",
        "toggle-preview2-wrap-word",
        "preview2-up",
        "preview2-down",
        "preview2-top",
        "preview2-bottom",
        "preview2-page-up",
        "preview2-page-down",
        "preview2-half-page-up",
        "preview2-half-page-down",
    ] {
        let arg = match name {
            "preview2"
            | "change-preview2"
            | "change-preview2-label"
            | "transform-preview2-label"
            | "bg-transform-preview2-label" => "(echo preview2-{},a+b)",
            "change-preview2-window" => "(25%,border-top|50%)",
            _ => "",
        };
        let actions = crate::actions::parse_single_action_list(
            &format!("preview(echo preview2)+{name}{arg}"),
            false,
        )
        .unwrap();
        assert_eq!(actions.len(), 2, "{name}");
        assert!(!actions[0].preview2 && actions[1].preview2);
        assert_eq!(actions[0].a, "echo preview2");
        assert_eq!(actions[1].name(), name);
        if !arg.is_empty() {
            assert_eq!(actions[1].a, arg[1..arg.len() - 1]);
        }
    }
}

#[test]
fn preview_opts() {
    use WindowPosition::*;
    let p = opts_for(&[]).preview;
    assert!(p.command.is_empty() && !p.hidden && !p.wrap);
    assert_eq!(p.position, Right);
    assert_eq!(
        p.size,
        SizeSpec {
            size: 50.0,
            percent: true
        }
    );
    let p = opts_for(&[
        "--preview",
        "cat {}",
        "--preview-window=left:15,hidden,wrap:+{1}-/2",
    ])
    .preview;
    assert_eq!(p.command, "cat {}");
    assert!(p.hidden && p.wrap);
    assert_eq!(p.position, Left);
    assert_eq!(p.scroll, "+{1}-/2");
    assert_eq!(
        p.size,
        SizeSpec {
            size: 15.0,
            percent: false
        }
    );
    let p = opts_for(&[
        "--preview-window=up,15,wrap,hidden,+{1}+3-1-2/2",
        "--preview-window=down",
        "--preview-window=cycle",
    ])
    .preview;
    assert!(p.command.is_empty() && p.hidden && p.wrap && p.cycle);
    assert_eq!(p.position, Down);
    assert_eq!(p.scroll, "+{1}+3-1-2/2");
    assert_eq!(
        p.size,
        SizeSpec {
            size: 15.0,
            percent: false
        }
    );
    let p = opts_for(&["--preview-window=up:15:wrap:hidden"]).preview;
    assert!(p.command.is_empty() && p.hidden && p.wrap);
    assert_eq!(p.position, Up);
    assert_eq!(
        p.size,
        SizeSpec {
            size: 15.0,
            percent: false
        }
    );
    let p = opts_for(&[
        "--preview=foo",
        "--preview-window=up",
        "--preview-window=default:70%",
    ])
    .preview;
    assert_eq!(p.command, "foo");
    assert_eq!(p.position, Right);
    assert_eq!(
        p.size,
        SizeSpec {
            size: 70.0,
            percent: true
        }
    );
    for (flags, wrap, word) in [
        ("wrap-word", true, true),
        ("wrap-word,nowrap", false, false),
        ("wrap-word,wrap", true, false),
    ] {
        let p = opts_for(&[&format!("--preview-window={flags}")]).preview;
        assert_eq!((p.wrap, p.wrap_word), (wrap, word));
    }
}

#[test]
fn preview_wrap_sign() {
    assert!(opts_for(&[]).preview_wrap_sign.is_none());
    assert_eq!(
        opts_for(&["--preview-wrap-sign", ">> "])
            .preview_wrap_sign
            .as_deref(),
        Some(">> ")
    );
    let opts = opts_for(&["--wrap-sign", "| ", "--preview-wrap-sign", ">> "]);
    assert_eq!(opts.wrap_sign.as_deref(), Some("| "));
    assert_eq!(opts.preview_wrap_sign.as_deref(), Some(">> "));
    let opts = opts_for(&["--preview-wrap-sign", "→ "]);
    assert!(opts.wrap_sign.is_none());
    assert_eq!(opts.preview_wrap_sign.as_deref(), Some("→ "));
    assert_eq!(
        opts_for(&["--preview-wrap-sign", "A ", "--preview-wrap-sign", "B "])
            .preview_wrap_sign
            .as_deref(),
        Some("B ")
    );
    assert_eq!(
        opts_for(&["--preview-wrap-sign", ""])
            .preview_wrap_sign
            .as_deref(),
        Some("")
    );
}

#[test]
fn additive_expect() {
    assert_eq!(
        opts_for(&["--expect=a", "--expect", "b", "--expect=c"])
            .expect
            .len(),
        3
    );
}

#[test]
fn validate_sign() {
    for (input, valid) in [("> ", true), ("아", true), ("😀", true), (">>>", false)] {
        assert_eq!(super::validate_sign(input, "", 2).is_ok(), valid, "{input}");
    }
}

#[test]
fn validate_spinner() {
    for input in ["", " ", "-\\|/", "🌑🌒🌓", "아이", "e\u{0301}"] {
        assert!(super::validate_spinner(input).is_ok(), "{input:?}");
    }
    for input in ["a\tb", "a\rb", "a\x1bb", "a\u{200b}b", "\u{0301}"] {
        assert!(super::validate_spinner(input).is_err(), "{input:?}");
    }
}

#[test]
fn parse_single_action_list() {
    let actions = crate::actions::parse_single_action_list(
        "Execute@foo+bar,baz@+up+up+reload:down+down",
        false,
    )
    .unwrap();
    assert_eq!(actions.len(), 4);
    assert_eq!(actions[0].t, Execute);
    assert_eq!(actions[0].a, "foo+bar,baz");
    assert_eq!((actions[1].t, actions[2].t), (Up, Up));
    assert_eq!(actions[3].t, Reload);
    assert_eq!(actions[3].a, "down+down");
}

#[test]
fn parse_single_action_list_error() {
    assert!(crate::actions::parse_single_action_list("change-query(foobar)baz", false).is_err());
}

#[test]
fn mask_action_contents() {
    let original = ":execute((f)(o)(o)(b)(a)(r))+change-query@qu@ry@+up,x:reload:hello:world";
    let expected = ":execute                    +change-query       +up,x:reload            ";
    assert_eq!(crate::actions::mask_action_contents(original), expected);
}

#[test]
fn default_sources_preserve_precedence_and_errors() {
    let path = std::env::current_dir()
        .unwrap()
        .join(format!(".sif-default-options-{}", std::process::id()));
    std::fs::write(
        &path,
        "--height=30% --expect=a # comment\n--query 'from file'\n",
    )
    .unwrap();
    let env = |name: &str| match name {
        "FZF_DEFAULT_OPTS_FILE" => Some(path.to_str().unwrap().into()),
        "FZF_DEFAULT_OPTS" => Some("--popup=50% --expect=b --query 'from env'".into()),
        "RUNEWIDTH_EASTASIAN" => Some("1".into()),
        "TMUX" => Some("yes".into()),
        _ => None,
    };
    let opts = parse_options_with_env(
        true,
        &strings(&["--expect=c", "--query=from cli"]),
        &env,
        true,
    )
    .unwrap();
    assert_eq!(opts.query, "from cli");
    assert_eq!(opts.expect.len(), 3);
    assert!(opts.ambidouble && opts.use_tmux(&env));
    assert_eq!(opts.scheme, "path");
    let opts = parse_options_with_env(
        true,
        &strings(&["--height=50%", "--bind=start:reload(true)"]),
        &env,
        true,
    )
    .unwrap();
    assert_eq!(opts.query, "from env");
    assert!(!opts.use_tmux(&env));
    assert_eq!(opts.scheme, "default");
    std::fs::write(&path, "--tabs=7\n").unwrap();
    let error = parse_options_with_env(true, &[], &env, false)
        .err()
        .unwrap();
    assert_eq!(error, format!("{}: unknown option: --tabs", path.display()));
    std::fs::remove_file(path).unwrap();
    let error = parse_options_with_env(
        true,
        &[],
        &|key| (key == "FZF_DEFAULT_OPTS").then(|| "'".into()),
        false,
    )
    .err()
    .unwrap();
    assert_eq!(error, "$FZF_DEFAULT_OPTS: invalid command line string");
}

#[test]
fn delimiter_re2_compatibility() {
    let delim = delimiter_regexp("[a&&b]");
    assert_eq!(token_strings("ab&c", &delim), [b"a", b"b", b"&", b"c"]);
    assert!(matches!(delimiter_regexp("(?x)a +"), Delimiter::Literal(_)));
    assert!(matches!(delimiter_regexp("(?i:a)"), Delimiter::Regex(_)));
    assert_eq!(
        token_strings("0aMa9", &delimiter_regexp("[[:upper:]]")),
        [b"0aM".as_slice(), b"a9"]
    );
    assert_eq!(
        token_strings("0α xα", &delimiter_regexp(r"\D+")),
        ["0α xα".as_bytes()]
    );
    assert!(matches!(
        delimiter_regexp("(?P<name>a)|(?P<name>b)"),
        Delimiter::Regex(_)
    ));
}

#[test]
fn go_float_and_signed_duration() {
    assert_eq!(parse_float("0x1.9p4"), Ok(25.0));
    assert_eq!(parse_float("0x1p-1074").unwrap().to_bits(), 1);
    assert_eq!(parse_float("0x1p-1075"), Ok(0.0));
    assert_eq!(parse_float("0x1.8p-1074").unwrap().to_bits(), 2);
    assert_eq!(parse_float("1_0e+02"), Ok(1000.0));
    assert!(parse_float("1e1000").is_err());
    assert!(parse_float("NaN").unwrap().is_nan());
    assert_eq!(parse(&["--bench=-1m.5s"]).unwrap().bench, -60_500_000_000);
    assert_eq!(
        parse(&["--bench=-9223372036854775808ns"]).unwrap().bench,
        i64::MIN
    );
    assert!(parse(&["--bench=9223372036854775808ns"]).is_err());
}

#[test]
fn invalid_options_report_the_fzf_diagnostic() {
    // Captured with fzf --filter='' so parsing is exercised without a terminal.
    for (option, expected) in [
        (
            "--tiebreak=length,index,begin",
            "index should be the last criterion",
        ),
        (
            "--tiebreak=length,LENGTH",
            "duplicate sort criteria: length",
        ),
        (
            "--tiebreak=pathname,begin,end,chunk",
            "at most 3 tiebreaks are allowed: pathname,begin,end,chunk",
        ),
        (
            "--walker=hidden,follow",
            "at least one of 'file' or 'dir' should be specified",
        ),
        ("--walker=dir,symlink", "invalid walker option: symlink"),
        ("--height=101%", "height too large (max: 100%)"),
        (
            "--height=3.5",
            "height (without %) must be a non-negative integer",
        ),
        (
            "--layout=REVERSE",
            "invalid layout (expected: default / reverse / reverse-list)",
        ),
    ] {
        assert_eq!(
            parse(&[option]).err().as_deref(),
            Some(expected),
            "{option}"
        );
    }
}

#[test]
fn cross_option_validation_reports_the_fzf_diagnostic() {
    for (args, expected) in [
        (&["--gutter=界"][..], "gutter display width should be 1"),
        (
            &["--scrollbar=abcd"][..],
            "--scrollbar accepts up to three characters",
        ),
        (
            &["--scrollbar=界"][..],
            "scrollbar display width should be 1",
        ),
        (
            &["--height=~20", "--margin=2%,0"][..],
            "adaptive height is not compatible with top/bottom percent margin",
        ),
        (
            &["--height=~20", "--padding=0,0,1%,0"][..],
            "adaptive height is not compatible with top/bottom percent padding",
        ),
        (
            &["--header-border=inline", "--header-lines-border=rounded"][..],
            "--header-border=inline requires --header-lines-border to be inline or unset",
        ),
        (
            &["--color=nth:red"][..],
            "only ANSI attributes are allowed for 'nth' (regular, bold, underline, reverse, dim, italic, strikethrough)",
        ),
    ] {
        assert_eq!(parse(args).err().as_deref(), Some(expected), "{args:?}");
    }
    for args in [
        ["--height=~20", "--margin=0,2%"],
        ["--header-border=inline", "--header-lines-border=inline"],
    ] {
        assert!(parse(&args).is_ok(), "{args:?}");
    }
}

#[test]
fn height_walker_and_tiebreak_keep_fzf_modifiers() {
    assert_eq!(
        parse_height("~-35%", 42),
        Ok(HeightSpec {
            size: 35.0,
            percent: true,
            auto: true,
            inverse: true,
            index: 42
        })
    );
    for (arg, expected) in [
        (
            "FiLe,hidden,",
            WalkerOpts {
                file: true,
                hidden: true,
                ..WalkerOpts::default()
            },
        ),
        (
            "DIR,FOLLOW",
            WalkerOpts {
                dir: true,
                follow: true,
                ..WalkerOpts::default()
            },
        ),
    ] {
        assert_eq!(parse_walker_opts(arg), Ok(expected));
    }
    assert_eq!(
        parse_tiebreak("End,length,index"),
        Ok(vec![Criterion::Score, Criterion::End, Criterion::Length])
    );
    assert_eq!(
        parse_info_style("inline-right:x\ny"),
        Ok((InfoStyle::InlineRight, "x y".into()))
    );
}

#[test]
fn style_presets_configure_both_previews_and_validate_their_border() {
    let full = parse(&["--style=full:double"]).unwrap();
    assert_eq!(
        [
            full.input_border_shape,
            full.list_border_shape,
            full.preview.border,
            full.preview2.border
        ],
        [BorderShape::Double; 4]
    );
    assert!(full.preview.info && full.preview2.info && full.cursor_line);
    assert_eq!(full.info_style, InfoStyle::InlineRight);

    let minimal = parse(&["--style=minimal"]).unwrap();
    assert_eq!(
        [minimal.preview.border, minimal.preview2.border],
        [BorderShape::Line; 2]
    );
    assert!(!minimal.preview.info && !minimal.preview2.info && !minimal.cursor_line);
    assert_eq!(minimal.scrollbar.as_deref(), Some(""));
    assert_eq!(
        parse(&["--style=bespoke"]).err().as_deref(),
        Some("unsupported style preset: bespoke")
    );
}

#[test]
fn label_and_header_lines_only_discard_their_documented_newline() {
    for (input, label, lines) in [
        ("one", "one", &["one"][..]),
        ("one\n\n", "one", &["one", ""][..]),
        ("\nlast\n", "", &["", "last"][..]),
        ("first\r\nsecond", "first\r", &["first\r", "second"][..]),
    ] {
        assert_eq!(first_line(input), label);
        assert_eq!(str_lines(input), lines);
    }
}

#[test]
fn transforms_and_timers_are_not_limited_to_unicode() {
    let delim = delimiter_regexp(",");
    let transform = nth_transformer("{2}|{1}|{n}").unwrap()(&delim);
    let tokens = tokenize(b"\xff,\x80", &delim);
    assert_eq!(apply_nth(&transform, &tokens, 42), b"\x80|\xff|42");
    let (chords, _) = parse_key_chords("every(55.296),every(2147483.647)", "").unwrap();
    assert_eq!(chords[&BindingEvent::Every(55296)], "every(55.296)");
    assert_eq!(
        chords[&BindingEvent::Every(i32::MAX as u32)],
        "every(2147483.647)"
    );
}

/// fzf slices an argument by bytes, so a multi-byte character right after the name loses its first
/// byte instead of failing. The expected values are what fzf inserts. Found by fuzzing.
#[test]
fn undelimited_multi_byte_action_arguments() {
    for (spec, argument) in [
        ("put日::put", "\u{fffd}\u{fffd}::pu"),
        ("putéx::up", "\u{fffd}x::u"),
        ("put日本::put", "\u{fffd}\u{fffd}本::pu"),
        ("put(日本)", "日本"),
        ("put:日本", "日本"),
    ] {
        let actions = crate::actions::parse_single_action_list(spec, true).unwrap();
        assert_eq!(actions.len(), 1, "{spec}");
        assert_eq!(actions[0].a, argument, "{spec}");
    }
    let error = crate::actions::parse_single_action_list("put日本", true).unwrap_err();
    assert_eq!(error, "unknown action: put日本");
}

mod coverage;
