use super::*;
use crate::actions::Action;

#[test]
fn invalid_arguments_report_reference_diagnostics() {
    // Captured from fzf with empty input and --filter=.
    for (option, error) in [
        ("--algo", "algorithm required (v1|v2)"),
        ("--scheme", "scoring scheme required (default|path|history)"),
        ("--expect", "key names required"),
        ("--tiebreak", "sort criterion required"),
        ("--bind", "bind expression required"),
        ("--toggle-sort", "key name required"),
        ("--delimiter", "delimiter required"),
        ("--nth", "nth expression required"),
        ("--with-nth", "nth expression required"),
        ("--accept-nth", "nth expression required"),
        ("--id-nth", "nth expression required"),
        ("--tail", "number of items to keep required"),
        (
            "--layout",
            "layout required (default / reverse / reverse-list)",
        ),
        ("--wrap-sign", "wrap sign required"),
        ("--info", "info style required"),
        ("--jump-labels", "label characters required"),
        (
            "--marker-multi-line",
            "marker sign for multi-line entries required",
        ),
        ("--history", "history file path required"),
        ("--history-size", "history max size required"),
        ("--header", "header string required"),
        ("--footer", "footer string required"),
        (
            "--preview-window",
            "preview window layout required: [up|down|left|right|next][,SIZE[%]][,border-STYLE][,wrap][,cycle][,hidden][,+SCROLL[OFFSETS][/DENOM]][,~HEADER_LINES][,default]",
        ),
        (
            "--preview2-window",
            "preview2 window layout required: [SIZE[%]][,border-STYLE][,wrap][,cycle][,hidden][,+SCROLL[OFFSETS][/DENOM]][,~HEADER_LINES][,default]",
        ),
        ("--preview-wrap-sign", "preview wrap sign required"),
        ("--height", "height required: [~][-]HEIGHT[%]"),
        ("--min-height", "minimum height required: HEIGHT[+]"),
        (
            "--list-label-pos",
            "label position required (positive or negative integer or 'center')",
        ),
        (
            "--border-label-pos",
            "label position required (positive or negative integer or 'center')",
        ),
        (
            "--header-label-pos",
            "header label position required (positive or negative integer or 'center')",
        ),
        (
            "--footer-label-pos",
            "footer label position required (positive or negative integer or 'center')",
        ),
        (
            "--input-label-pos",
            "input label position required (positive or negative integer or 'center')",
        ),
        (
            "--preview-label-pos",
            "preview label position required (positive or negative integer or 'center')",
        ),
        (
            "--style",
            "preset name required: [default|minimal|full[:BORDER_STYLE]]",
        ),
        (
            "--margin",
            "margin required (TRBL / TB,RL / T,RL,B / T,R,B,L)",
        ),
        (
            "--padding",
            "padding required (TRBL / TB,RL / T,RL,B / T,R,B,L)",
        ),
        (
            "--walker",
            "walker options required [file][,dir][,follow][,hidden]",
        ),
        ("--walker-root", "no directory specified"),
        ("--walker-skip", "directory names to ignore required"),
        ("--threads", "number of threads required"),
        ("--bench", "duration required (e.g. 3s, 500ms)"),
        ("--tty-default", "tty device name required"),
        ("--query", "query string required"),
        ("--filter", "query string required"),
        ("--freeze-left", "number of fields required"),
        ("--freeze-right", "number of fields required"),
        ("--hscroll-off", "hscroll offset required"),
        ("--scroll-off", "scroll offset required"),
        ("--info-command", "info command required"),
        ("--spinner", "spinner characters required"),
        ("--separator", "separator character required"),
        ("--ghost", "ghost text required"),
        ("--prompt", "prompt string required"),
        ("--gutter", "gutter character required"),
        ("--gutter-raw", "gutter character for raw mode required"),
        ("--pointer", "pointer sign required"),
        ("--marker", "marker sign required"),
        ("--header-lines", "number of header lines required"),
        ("--ellipsis", "ellipsis string required"),
        ("--preview", "preview command required"),
        ("--preview2", "preview command required"),
        ("--list-label", "label required"),
        ("--header-label", "header label required"),
        ("--footer-label", "footer label required"),
        ("--input-label", "input label required"),
        ("--border-label", "label required"),
        ("--preview-label", "preview label required"),
        ("--tabstop", "tab stop required"),
        ("--with-shell", "shell command and flags required"),
    ] {
        assert_eq!(parse(&[option]).err().as_deref(), Some(error), "{option}");
    }
}

#[test]
fn invalid_values_report_reference_diagnostics() {
    // Captured from fzf with empty input and --filter=.
    for (option, error) in [
        ("--algo=V1", "invalid algorithm (expected: v1 or v2)"),
        (
            "--scheme=bad",
            "invalid scoring scheme: bad (expected: default|path|history)",
        ),
        ("--expect=ctrl-11", "unsupported key: ctrl-11"),
        ("--tiebreak=bad", "invalid sort criterion: bad"),
        ("--bind=f1", "bind action not specified: f1"),
        (
            "--delimiter-unknown=bad",
            "unknown option: --delimiter-unknown",
        ),
        ("--nth=1,", "invalid format: 1,"),
        ("--id-nth=0", "invalid format: 0"),
        (
            "--with-nth=abc",
            "template should include at least 1 placeholder: abc",
        ),
        (
            "--accept-nth=abc",
            "template should include at least 1 placeholder: abc",
        ),
        (
            "--tail=0",
            "number of items to keep must be a positive integer",
        ),
        (
            "--wrap=wide",
            "invalid wrap mode: wide (expected: char or word)",
        ),
        (
            "--info=inline-left",
            "invalid info style (expected: default|right|hidden|inline[-right][:PREFIX])",
        ),
        ("--jump-labels=", "empty jump labels"),
        ("--jump-labels=é", "non-ascii jump labels are not allowed"),
        (
            "--marker-multi-line=ab",
            "invalid total marker width: 2 (expected: 0, 3 or 6)",
        ),
        ("--history-size=0", "history max must be a positive integer"),
        (
            "--history=.",
            "invalid history file: read .: is a directory",
        ),
        (
            "--history=Cargo.toml/subpath",
            "invalid history file: open Cargo.toml/subpath: not a directory",
        ),
        ("--spinner=\x07", r#"invalid spinner character: "\a""#),
        (
            "--spinner=\u{301}",
            "invalid spinner character: \"\u{301}\"",
        ),
        (
            "--spinner=\u{e0001}",
            r#"invalid spinner character: "\U000e0001""#,
        ),
        ("--preview-window=100%", "window size too large (max: 99%)"),
        ("--preview-window=bad", "invalid preview window option: bad"),
        (
            "--preview-border=bad",
            "invalid border style (expected: rounded|sharp|bold|block|thinblock|double|dashed|horizontal|vertical|top|bottom|left|right|line|inline|none)",
        ),
        ("--height=--1", "height must be non-negative"),
        (
            "--min-height=-1",
            "minimum height must be a non-negative integer",
        ),
        ("--list-border=line", "list border cannot be 'line'"),
        (
            "--input-border=inline",
            "inline border is only supported for --header-border, --header-lines-border, and --footer-border",
        ),
        ("--footer-label-pos=x", "not a valid integer: x"),
        ("--style=FULL", "unsupported style preset: FULL"),
        ("--margin=50%", "margin too large (max: 49%)"),
        ("--padding=1,2,3,4,5", "invalid padding: 1,2,3,4,5"),
        (
            "--walker=follow",
            "at least one of 'file' or 'dir' should be specified",
        ),
        ("--threads=-1", "--threads must be a positive integer"),
        ("--bench=1", "invalid duration for --bench: 1"),
        ("--bench=.s", "invalid duration for --bench: .s"),
        ("--bench=1xs", "invalid duration for --bench: 1xs"),
        (
            "--bench=9223372036854775809ns",
            "invalid duration for --bench: 9223372036854775809ns",
        ),
        (
            "--freeze-left=-1",
            "number of fields to freeze must be a non-negative integer",
        ),
        (
            "--freeze-right=-1",
            "number of fields to freeze must be a non-negative integer",
        ),
        (
            "--hscroll-off=-1",
            "hscroll offset must be a non-negative integer",
        ),
        (
            "--scroll-off=-1",
            "scroll offset must be a non-negative integer",
        ),
        ("--gutter=", "gutter display width should be 1"),
        ("--gutter-raw=xx", "gutter display width should be 1"),
        ("--pointer=abc", "pointer display width should be up to 2"),
        ("--marker=abc", "marker display width should be up to 2"),
        (
            "--header-lines=-1",
            "header lines must be a non-negative integer",
        ),
        ("--tabstop=0", "tab stop must be a positive integer"),
        ("--sort=no", "not a valid integer: no"),
        ("--multi=no", "not a valid integer: no"),
        ("--filter-extra", "unknown option: --filter-extra"),
        ("--query-extra", "unknown option: --query-extra"),
        ("--enable-extra", "unknown option: --enable-extra"),
        ("--ansi=on", "unexpected value for --ansi: on"),
        ("--color=fg:256", "invalid color specification: fg:256"),
        (
            "--color=bg:#12345z",
            "invalid color specification: bg:#12345z",
        ),
        ("--color=fg", "invalid color specification: fg"),
        (
            "--color=brightpurple",
            "invalid color specification: brightpurple",
        ),
        (
            "--tmux=top,1,2,border-native,3",
            "invalid popup option: top,1,2,border-native,3 (expected: [center|top|bottom|left|right][,SIZE[%]][,SIZE[%]][,border-native])",
        ),
        (
            "--preview2-window=up",
            "preview2 position is determined by the primary preview",
        ),
        (
            "--preview2-window=<10(hidden)",
            "preview2 does not support alternative layouts",
        ),
    ] {
        assert_eq!(parse(&[option]).err().as_deref(), Some(error), "{option}");
    }
}

// Each setting is checked alone; each reset follows a setting that makes it observable.
macro_rules! option_cases {
    ($($field:ident: $($args:expr => $expected:expr),+;)+) => {
        $($(assert_eq!(parsed(&$args).$field, $expected, "{:?}", $args);)+)+
    };
}

#[test]
fn boolean_switches_and_their_resets() {
    option_cases! {
        fuzzy: ["-e"] => false, ["--exact", "+e"] => true, ["-e", "--no-exact"] => true;
        extended: ["+x"] => false, ["--no-extended", "-x"] => true,
            ["+x", "--extended"] => true;
        phony: ["--phony"] => true, ["--disabled"] => true,
            ["--phony", "--enabled"] => false, ["--disabled", "--no-phony"] => false;
        inputless: ["--no-input"] => true;
        normalize: ["--literal"] => false, ["--literal", "--no-literal"] => true;
        raw: ["--raw"] => true, ["--raw", "--no-raw"] => false;
        tac: ["--tac"] => true, ["--tac", "--no-tac"] => false;
        ansi: ["--ansi"] => true, ["--ansi", "--no-ansi"] => false;
        mouse: ["--no-mouse"] => false;
        black: ["--black"] => true, ["--black", "--no-black"] => false;
        bold: ["--no-bold"] => false, ["--no-bold", "--bold"] => true;
        cycle: ["--cycle"] => true, ["--cycle", "--no-cycle"] => false;
        cursor_line: ["--highlight-line"] => true, ["--highlight-line", "--no-highlight-line"] => false;
        wrap: ["--wrap"] => true, ["--wrap=word", "--no-wrap"] => false;
        wrap_word: ["--wrap=word"] => true, ["--wrap-word"] => true,
            ["--wrap-word", "--wrap=char"] => false, ["--wrap-word", "--no-wrap-word"] => false;
        multi_line: ["--no-multi-line"] => false, ["--no-multi-line", "--multi-line"] => true;
        keep_right: ["--keep-right"] => true, ["--keep-right", "--no-keep-right"] => false;
        hscroll: ["--no-hscroll"] => false, ["--no-hscroll", "--hscroll"] => true;
        file_word: ["--filepath-word"] => true, ["--filepath-word", "--no-filepath-word"] => false;
        select1: ["-1"] => true, ["--select-1"] => true,
            ["-1", "+1"] => false, ["-1", "--no-select-1"] => false;
        exit0: ["-0"] => true, ["--exit-0"] => true,
            ["-0", "+0"] => false, ["-0", "--no-exit-0"] => false;
        read_zero: ["--read0"] => true, ["--read0", "--no-read0"] => false;
        print_query: ["--print-query"] => true, ["--print-query", "--no-print-query"] => false;
        sync: ["--sync"] => true, ["--sync", "--no-sync"] => false, ["--sync", "--async"] => false;
        header_first: ["--header-first"] => true, ["--header-first", "--no-header-first"] => false;
        unicode: ["--no-unicode"] => false, ["--no-unicode", "--unicode"] => true;
        ambidouble: ["--ambidouble"] => true, ["--ambidouble", "--no-ambidouble"] => false;
        clear_on_exit: ["--no-clear"] => false, ["--no-clear", "--clear"] => true;
        no_winpty: ["--no-winpty"] => true;
        force_tty_in: ["--force-tty-in"] => true, ["--force-tty-in", "--no-force-tty-in"] => false;
    }
    let exact = parsed(&["+x", "--extended-exact"]);
    assert_eq!((exact.extended, exact.fuzzy), (true, false));
}

#[test]
fn numeric_options_and_short_forms() {
    option_cases! {
        sort: ["--sort"] => 1, ["--sort", "0"] => 0, ["-s", "34"] => 34, ["-s7"] => 1,
            ["+s"] => 0, ["--no-sort"] => 0;
        multi: ["-m"] => i32::MAX, ["--multi", "33"] => 33, ["-m17"] => 17,
            ["--multi=-1"] => -1, ["-m", "+m"] => 0, ["-m", "--no-multi"] => 0;
        tail: ["--tail=5"] => 5, ["--tail=5", "--no-tail"] => 0;
        min_height: ["--min-height=0+"] => 0, ["--min-height=6+"] => -6,
            ["--min-height", "6"] => 6;
        freeze_left: ["--freeze-left=3"] => 3, ["--freeze-left=0"] => 0;
        freeze_right: ["--freeze-right=4"] => 4, ["--freeze-right=0"] => 0;
        scroll_off: ["--scroll-off=0"] => 0, ["--scroll-off=5"] => 5;
        hscroll_off: ["--hscroll-off=0"] => 0, ["--hscroll-off=4"] => 4;
        gap: ["--gap"] => 1, ["--gap", "2"] => 2, ["--gap=4", "--no-gap"] => 0;
        header_lines: ["--header-lines=2"] => 2, ["--header-lines=2", "--no-header-lines"] => 0;
        threads: ["--threads=0"] => 0, ["--threads=4"] => 4;
        tabstop: ["--tabstop=1"] => 1, ["--tabstop=16"] => 16;
        fuzzy_algo: ["--algo=v1"] => FuzzyAlgo::V1, ["--algo=v2"] => FuzzyAlgo::V2;
        case: ["-i"] => Case::Ignore, ["--ignore-case"] => Case::Ignore,
            ["+i"] => Case::Respect, ["--no-ignore-case"] => Case::Respect,
            ["+i", "--smart-case"] => Case::Smart;
        layout: ["--reverse"] => LayoutType::Reverse, ["--reverse", "--no-reverse"] => LayoutType::Default,
            ["--layout=reverse"] => LayoutType::Reverse, ["--layout=reverse-list"] => LayoutType::ReverseList,
            ["--reverse", "--layout=default"] => LayoutType::Default;
        track: ["--track"] => TrackOption { enabled: true, index: None },
            ["--track", "--no-track"] => TrackOption { enabled: false, index: None };
    }
}

#[test]
fn text_options_and_their_resets() {
    option_cases! {
        query: ["-qterm"] => "term", ["-q", "-term"] => "-term", ["--query=one=two"] => "one=two";
        filter: ["-fterm"] => Some("term".into()), ["-f", "-term"] => Some("-term".into()),
            ["--filter="] => Some(String::new());
        prompt: ["--prompt=search: "] => "search: ";
        ghost: ["--ghost=type here"] => "type here";
        info_command: ["--info-command=echo info"] => "echo info",
            ["--info-command=echo info", "--no-info-command"] => "";
        info_style: ["--inline-info"] => InfoStyle::Inline,
            ["--inline-info", "--no-inline-info"] => InfoStyle::Default,
            ["--no-info"] => InfoStyle::Hidden;
        info_prefix: ["--inline-info"] => " < ";
        print_sep: ["--print0"] => "\0", ["--print0", "--no-print0"] => "\n";
        jump_labels: ["--jump-labels= !~"] => " !~";
        header: ["--header=a\nb\n"] => ["a", "b"], ["--header=x", "--no-header"] => Vec::<String>::new();
        footer: ["--footer=a\nb\n"] => ["a", "b"], ["--footer=x", "--no-footer"] => Vec::<String>::new();
        gutter: ["--gutter=x\ny"] => Some("x".into());
        gutter_raw: ["--gutter-raw=x\ny"] => Some("x".into());
        pointer: ["--pointer=界\nx"] => Some("界".into());
        marker: ["--marker=++\nx"] => Some("++".into());
        marker_multi: ["--marker-multi-line=天地人\nx"] => Some(["天", "地", "人"].map(str::to_owned));
        ellipsis: ["--ellipsis=...\nx"] => Some("...".into());
        wrap_sign: ["--wrap-sign=+"] => Some("+".into());
        preview_wrap_sign: ["--preview-wrap-sign=+"] => Some("+".into());
        preview2_wrap_sign: ["--preview2-wrap-sign=+"] => Some("+".into());
        separator: ["--separator=界"] => Some("界".into()), ["--no-separator"] => Some(String::new());
        scrollbar: ["--scrollbar=xyz"] => Some("xyz".into()), ["--no-scrollbar"] => Some(String::new()),
            ["--scrollbar", "--no-info"] => None;
        spinner: ["--spinner=abc\ns"] => Some("abc".into()), ["--no-spinner"] => Some(String::new());
        gap_line: ["--gap-line=x"] => Some("x".into()), ["--gap-line", "-qtext"] => None,
            ["--gap-line=-"] => Some("-".into()), ["--no-gap-line"] => Some(String::new());
        tty_default: ["--tty-default=/dev/other"] => "/dev/other", ["--no-tty-default"] => "";
        proxy_script: ["--proxy-script=script"] => "script";
        with_shell: ["--with-shell=sh -c"] => "sh -c";
        walker_root: ["--walker-root", ".", "..", "--walker=dir"] => [".", ".."],
            ["--walker-root=crates", "."] => ["crates", "."];
        walker_skip: ["--walker-skip=,a,,b,"] => ["a", "b"], ["--walker-skip="] => Vec::<String>::new();
    }
}

#[test]
fn exit_switches_replace_earlier_exit_switches() {
    for (option, index) in [
        ("--man", 0),
        ("--bash", 1),
        ("--zsh", 2),
        ("--fish", 3),
        ("--nushell", 4),
        ("-h", 5),
        ("--help", 5),
        ("--version", 6),
    ] {
        let opts = parsed(&["--version", "--help", option]);
        let mut expected = [false; 7];
        expected[index] = true;
        assert_eq!(
            [
                opts.man,
                opts.bash,
                opts.zsh,
                opts.fish,
                opts.nushell,
                opts.help,
                opts.version
            ],
            expected,
            "{option}"
        );
    }
}

#[test]
fn option_groups_preserve_values_and_order() {
    use sif_tui::tui::DEFAULT16;
    let options = parsed(&["--height=20", "--", "--tmux", "+s"]);
    assert_eq!(
        options.tmux,
        Some(TmuxOptions {
            width: size(50.0, true),
            height: size(50.0, true),
            position: WindowPosition::Center,
            index: 2,
            border: false,
        })
    );
    assert_eq!(
        options.height,
        HeightSpec {
            size: 20.0,
            ..HeightSpec::default()
        }
    );
    for args in [["--popup=80%", "--no-tmux"], ["--tmux=80%", "--no-popup"]] {
        assert_eq!(parsed(&args).tmux, None);
    }
    assert_eq!(
        parsed(&["--height=20", "--no-height"]).height,
        HeightSpec::default()
    );
    for args in [["--style=full", "--no-color"], ["--color=dark", "+c"]] {
        let opts = parsed(&args);
        assert_eq!(
            (opts.base_theme, opts.theme),
            (Some(NO_COLOR_THEME), Some(NO_COLOR_THEME))
        );
    }
    for args in [["--color=dark", "+2"], ["--color=dark", "--no-256"]] {
        assert_eq!(parsed(&args).theme, Some(DEFAULT16));
    }
    assert_eq!(
        parsed(&["--color=dark", "--color", "+s"]).theme,
        Some(EMPTY_THEME)
    );
    assert_eq!(
        parsed(&["--expect=f1", "--no-expect"]).expect,
        HashMap::new()
    );
    assert!(parsed(&["--id-nth=2", "--no-id-nth"]).id_nth.is_empty());
    assert_eq!(
        parsed(&["--toggle-sort=f2"]).keymap,
        HashMap::from([(
            EventType::F2.into(),
            vec![Action::new(ActionType::ToggleSort)]
        ),])
    );
    let opts = parsed(&["--listen"]);
    assert_eq!(
        (opts.listen_addr, opts.r#unsafe),
        (Some(ListenAddress::default()), false)
    );
    let opts = parsed(&["--listen-unsafe=12345"]);
    assert_eq!(
        opts.listen_addr,
        Some(parse_listen_address("12345").unwrap())
    );
    assert!(opts.r#unsafe);
    for option in ["--no-listen", "--no-listen-unsafe"] {
        let opts = parsed(&["--listen-unsafe=12345", option]);
        assert_eq!((opts.listen_addr, opts.r#unsafe), (None, false));
    }
    for (args, max) in [
        (["--history-size=7", "--history=Cargo.toml"], 7),
        (["--history=Cargo.toml", "--history-size=3"], 3),
    ] {
        assert_eq!(parsed(&args).history.unwrap().max_size, max);
    }
    assert!(
        parsed(&["--history=Cargo.toml", "--no-history"])
            .history
            .is_none()
    );
    let opts = parsed(&["--preview=p", "--preview2=q", "--no-preview", "--nth", "1"]);
    assert_eq!(opts.preview, default_preview_opts(""));
    assert_eq!(opts.preview2, default_preview_opts("q"));
    assert_eq!(opts.nth, [Range { begin: 1, end: 1 }]);
}

#[test]
fn defaults_file_decodes_each_invalid_byte_and_cli_wins() {
    use std::fs;

    let path = std::env::current_dir()
        .unwrap()
        .join(format!(".sif-byte-options-{}", std::process::id()));
    fs::write(&path, b"--query '\xf0\x90\x80x' --height 33% # ignored\n").unwrap();
    let env = |name: &str| match name {
        "FZF_DEFAULT_OPTS_FILE" => Some(path.to_str().unwrap().into()),
        "FZF_DEFAULT_OPTS" => Some("# only a comment".into()),
        _ => None,
    };
    let defaults = parse_options_with_env(true, &[], &env, false);
    let overridden = parse_options_with_env(
        true,
        &strings(&["--query", "override", "--height=22"]),
        &env,
        false,
    );
    fs::remove_file(&path).unwrap();
    let defaults = defaults.unwrap();
    assert_eq!(defaults.query, "���x");
    assert_eq!(
        defaults.height,
        HeightSpec {
            index: 2,
            size: 33.0,
            percent: true,
            ..HeightSpec::default()
        }
    );
    let overridden = overridden.unwrap();
    assert_eq!(overridden.query, "override");
    assert_eq!(
        overridden.height,
        HeightSpec {
            index: 6,
            size: 22.0,
            ..HeightSpec::default()
        }
    );
    assert_eq!(
        parse_options_with_env(true, &[], &env, false)
            .err()
            .unwrap(),
        format!(
            "$FZF_DEFAULT_OPTS_FILE: open {}: no such file or directory",
            path.display()
        )
    );
    assert!(parse_options_with_env(false, &[], &env, false).is_ok());
}
