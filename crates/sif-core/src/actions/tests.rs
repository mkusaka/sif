use super::{ActionType::*, *};

#[test]
fn put_without_an_argument_requires_a_printable_binding_key() {
    // fzf treats bare `put` as the key's printable character, not as `put()`.
    let mut keymap = Keymap::new();
    parse_keymap(&mut keymap, "β:put,space:put").unwrap();
    for event in [key('β'), key(' ')] {
        assert_eq!(keymap[&event.into()], [Action::new(Char)]);
    }
    for binding in ["f1:put", "ctrl-a:put", "start:put", "every(1):put"] {
        assert_eq!(
            parse_keymap(&mut keymap, binding).unwrap_err(),
            "unable to put non-printable character",
            "{binding}"
        );
    }
    parse_keymap(&mut keymap, "f1:put(β)").unwrap();
    let action = &keymap[&EventType::F1.into()][0];
    assert_eq!((action.t, action.a.as_str()), (Put, "β"));
}

#[test]
fn binding_actions_keep_payloads_and_report_canonical_names() {
    // These spellings are accepted by the Go binary. Named preview actions
    // report the secondary-pane spelling while keeping the same action type.
    for (spec, kind, name, argument) in [
        ("TOP", First, "first", ""),
        ("previous-history", PrevHistory, "prev-history", ""),
        ("clear-multi", ClearSelection, "clear-selection", ""),
        ("line-discard", UnixLineDiscard, "unix-line-discard", ""),
        (
            "Preview2(printf 'a+b,c')",
            Preview,
            "preview2",
            "printf 'a+b,c'",
        ),
        (
            "bg-transform-query@echo a+b,c@",
            BgTransformQuery,
            "bg-transform-query",
            "echo a+b,c",
        ),
        (
            "reload-sync:printf a+b,c",
            ReloadSync,
            "reload-sync",
            "printf a+b,c",
        ),
        ("unBIND(f1)", Unbind, "unbind", "f1"),
    ] {
        let [action] = parse_single_action_list(spec, false)
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!(
            (action.t, action.name().as_ref(), action.a.as_str()),
            (kind, name, argument),
            "{spec}"
        );
        assert_eq!(action.preview2, name == "preview2", "{spec}");
    }
}

#[test]
fn fzf_binding_vocabulary_preserves_names_and_arguments() {
    // The simple and argument-taking vocabularies from fzf's parseActionList
    // and isExecuteAction, accepted by fzf --filter='' --bind=f1:… .
    let simple = "
        ignore beginning-of-line abort accept accept-non-empty accept-or-print-query print-query
        refresh-preview replace-query backward-char backward-delete-char backward-word clear-screen
        delete-char deselect end-of-line cancel clear-query clear-selection forward-char forward-word
        jump jump-accept kill-line kill-word unix-line-discard unix-word-rubout yank backward-kill-word
        toggle-in toggle-out toggle-all toggle-search toggle-track toggle-track-current toggle-input
        hide-input show-input toggle-header toggle-wrap toggle-wrap-word toggle-zoom toggle-multi-line
        toggle-hscroll toggle-raw enable-raw disable-raw show-header hide-header track-current
        untrack-current select select-all deselect-all close toggle down down-match up up-match first
        last best page-up page-down half-page-up half-page-down prev-history next-history prev-selected
        next-selected show-preview hide-preview toggle-preview toggle-preview-wrap toggle-preview-wrap-word
        toggle-sort offset-up offset-down offset-middle preview-top preview-bottom preview-up preview-down
        preview-page-up preview-page-down preview-half-page-up preview-half-page-down enable-search
        disable-search wait bell exclude exclude-multi restore-excluded bg-cancel change-multi";
    let aliases = [
        ("backward-delete-char/eof", "backward-delete-char-eof"),
        ("backward-subword", "backward-sub-word"),
        ("delete-char/eof", "delete-char-eof"),
        ("clear-multi", "clear-selection"),
        ("forward-subword", "forward-sub-word"),
        ("kill-subword", "kill-sub-word"),
        ("line-discard", "unix-line-discard"),
        ("word-rubout", "unix-word-rubout"),
        ("backward-kill-subword", "backward-kill-sub-word"),
        ("track", "track-current"),
        ("top", "first"),
        ("previous-history", "prev-history"),
        ("up-selected", "prev-selected"),
        ("down-selected", "next-selected"),
    ];
    for (input, name) in simple
        .split_ascii_whitespace()
        .map(|name| (name, name))
        .chain(aliases)
    {
        let [action] = parse_single_action_list(input, false)
            .unwrap()
            .try_into()
            .unwrap();
        assert_eq!(action.name(), name, "{input}");
        assert!(action.a.is_empty(), "{input}");
    }
    for (input, movement) in [("toggle-up", Up), ("toggle-down", Down)] {
        assert_eq!(
            parse_single_action_list(input, false).unwrap(),
            [Action::new(Toggle), Action::new(movement)]
        );
    }

    let with_argument = "
        become reload reload-sync unbind rebind toggle-bind preview change-header change-header-lines
        change-footer change-list-label change-border-label change-preview-label change-input-label
        change-header-label change-footer-label change-info-command change-ghost change-pointer
        change-preview-window change-preview change-prompt change-query change-multi change-nth
        change-with-nth pos execute execute-silent execute-multi print put transform transform-list-label
        transform-border-label transform-preview-label transform-input-label transform-header-label
        transform-footer-label transform-info-command transform-footer transform-header transform-header-lines
        transform-ghost transform-nth transform-with-nth transform-pointer transform-prompt transform-query
        transform-search bg-transform bg-transform-list-label bg-transform-border-label bg-transform-preview-label
        bg-transform-input-label bg-transform-header-label bg-transform-footer-label bg-transform-info-command
        bg-transform-footer bg-transform-header bg-transform-header-lines bg-transform-ghost bg-transform-nth
        bg-transform-with-nth bg-transform-pointer bg-transform-prompt bg-transform-query bg-transform-search
        trigger search";
    for input in with_argument.split_ascii_whitespace() {
        let argument = match input {
            "unbind" | "rebind" | "toggle-bind" => "f1",
            "change-preview-window" => "down|right",
            _ => "a+b,c",
        };
        let spec = format!("{input}({argument})");
        let [action] = parse_single_action_list(&spec, false)
            .unwrap()
            .try_into()
            .unwrap();
        let name = if input == "pos" { "position" } else { input };
        assert_eq!(
            (action.name().as_ref(), action.a.as_str()),
            (name, argument),
            "{spec}"
        );
    }
}

#[test]
fn external_actions_affect_automatic_scheme_selection() {
    // Options use this classification for the default scheme; an internal
    // editing action alone does not make the input a command's output.
    for kind in [
        Preview,
        RefreshPreview,
        ReloadSync,
        ExecuteSilent,
        BgTransformQuery,
        Become,
    ] {
        assert!(process_execution(kind), "{}", kind.name());
    }
    for kind in [
        Accept,
        ChangeQuery,
        ChangePreviewWindow,
        TogglePreview,
        Put,
        Print,
    ] {
        assert!(!process_execution(kind), "{}", kind.name());
    }
}

#[test]
fn named_key_chords_and_aliases() {
    use EventType::*;
    // The spellings in Go parseKeyChords, including aliases.
    let cases: &[(&[&str], EventType)] = &[
        (&["up"], Up),
        (&["down"], Down),
        (&["left"], Left),
        (&["right"], Right),
        (&["enter", "return"], Enter),
        (&["backspace", "bspace", "bs"], Backspace),
        (&["ctrl-space"], CtrlSpace),
        (&["ctrl-^", "ctrl-6"], CtrlCaret),
        (&["ctrl-/", "ctrl-_"], CtrlSlash),
        (&["ctrl-\\"], CtrlBackSlash),
        (&["ctrl-]"], CtrlRightBracket),
        (&["change"], Change),
        (&["backward-eof"], BackwardEOF),
        (&["start"], Start),
        (&["load"], Load),
        (&["focus"], Focus),
        (&["result"], Result),
        (&["result-final"], ResultFinal),
        (&["resize"], Resize),
        (&["one"], One),
        (&["zero"], Zero),
        (&["jump"], Jump),
        (&["jump-cancel"], JumpCancel),
        (&["click-header"], ClickHeader),
        (&["click-footer"], ClickFooter),
        (&["multi"], Multi),
        (&["alt-bs", "alt-bspace", "alt-backspace"], AltBackspace),
        (&["ctrl-bs", "ctrl-bspace", "ctrl-backspace"], CtrlBackspace),
        (
            &["ctrl-alt-bs", "ctrl-alt-bspace", "ctrl-alt-backspace"],
            CtrlAltBackspace,
        ),
        (&["alt-up"], AltUp),
        (&["alt-down"], AltDown),
        (&["alt-left"], AltLeft),
        (&["alt-right"], AltRight),
        (&["alt-home"], AltHome),
        (&["alt-end"], AltEnd),
        (&["alt-delete"], AltDelete),
        (&["alt-page-up"], AltPageUp),
        (&["alt-page-down"], AltPageDown),
        (&["tab"], Tab),
        (&["btab", "shift-tab"], ShiftTab),
        (&["esc"], Esc),
        (&["delete", "del"], Delete),
        (&["home"], Home),
        (&["end"], End),
        (&["insert"], Insert),
        (&["pgup", "page-up"], PageUp),
        (&["pgdn", "page-down"], PageDown),
        (&["alt-shift-up", "shift-alt-up"], AltShiftUp),
        (&["alt-shift-down", "shift-alt-down"], AltShiftDown),
        (&["alt-shift-left", "shift-alt-left"], AltShiftLeft),
        (&["alt-shift-right", "shift-alt-right"], AltShiftRight),
        (&["alt-shift-home", "shift-alt-home"], AltShiftHome),
        (&["alt-shift-end", "shift-alt-end"], AltShiftEnd),
        (&["alt-shift-delete", "shift-alt-delete"], AltShiftDelete),
        (&["alt-shift-page-up", "shift-alt-page-up"], AltShiftPageUp),
        (
            &["alt-shift-page-down", "shift-alt-page-down"],
            AltShiftPageDown,
        ),
        (&["ctrl-up"], CtrlUp),
        (&["ctrl-down"], CtrlDown),
        (&["ctrl-right"], CtrlRight),
        (&["ctrl-left"], CtrlLeft),
        (&["ctrl-home"], CtrlHome),
        (&["ctrl-end"], CtrlEnd),
        (&["ctrl-delete"], CtrlDelete),
        (&["ctrl-page-up"], CtrlPageUp),
        (&["ctrl-page-down"], CtrlPageDown),
        (&["ctrl-alt-up", "alt-ctrl-up"], CtrlAltUp),
        (&["ctrl-alt-down", "alt-ctrl-down"], CtrlAltDown),
        (&["ctrl-alt-right", "alt-ctrl-right"], CtrlAltRight),
        (&["ctrl-alt-left", "alt-ctrl-left"], CtrlAltLeft),
        (&["ctrl-alt-home", "alt-ctrl-home"], CtrlAltHome),
        (&["ctrl-alt-end", "alt-ctrl-end"], CtrlAltEnd),
        (&["ctrl-alt-delete", "alt-ctrl-delete"], CtrlAltDelete),
        (&["ctrl-alt-page-up", "alt-ctrl-page-up"], CtrlAltPageUp),
        (
            &["ctrl-alt-page-down", "alt-ctrl-page-down"],
            CtrlAltPageDown,
        ),
        (&["ctrl-shift-up", "shift-ctrl-up"], CtrlShiftUp),
        (&["ctrl-shift-down", "shift-ctrl-down"], CtrlShiftDown),
        (&["ctrl-shift-right", "shift-ctrl-right"], CtrlShiftRight),
        (&["ctrl-shift-left", "shift-ctrl-left"], CtrlShiftLeft),
        (&["ctrl-shift-home", "shift-ctrl-home"], CtrlShiftHome),
        (&["ctrl-shift-end", "shift-ctrl-end"], CtrlShiftEnd),
        (&["ctrl-shift-delete", "shift-ctrl-delete"], CtrlShiftDelete),
        (
            &["ctrl-shift-page-up", "shift-ctrl-page-up"],
            CtrlShiftPageUp,
        ),
        (
            &["ctrl-shift-page-down", "shift-ctrl-page-down"],
            CtrlShiftPageDown,
        ),
        (&["ctrl-alt-shift-up"], CtrlAltShiftUp),
        (&["ctrl-alt-shift-down"], CtrlAltShiftDown),
        (&["ctrl-alt-shift-right"], CtrlAltShiftRight),
        (&["ctrl-alt-shift-left"], CtrlAltShiftLeft),
        (&["ctrl-alt-shift-home"], CtrlAltShiftHome),
        (&["ctrl-alt-shift-end"], CtrlAltShiftEnd),
        (&["ctrl-alt-shift-delete"], CtrlAltShiftDelete),
        (&["ctrl-alt-shift-page-up"], CtrlAltShiftPageUp),
        (&["ctrl-alt-shift-page-down"], CtrlAltShiftPageDown),
        (&["shift-up"], ShiftUp),
        (&["shift-down"], ShiftDown),
        (&["shift-left"], ShiftLeft),
        (&["shift-right"], ShiftRight),
        (&["shift-home"], ShiftHome),
        (&["shift-end"], ShiftEnd),
        (&["shift-delete"], ShiftDelete),
        (&["shift-page-up"], ShiftPageUp),
        (&["shift-page-down"], ShiftPageDown),
        (&["left-click"], LeftClick),
        (&["right-click"], RightClick),
        (&["shift-left-click"], SLeftClick),
        (&["shift-right-click"], SRightClick),
        (&["double-click"], DoubleClick),
        (&["scroll-up"], ScrollUp),
        (&["scroll-down"], ScrollDown),
        (&["shift-scroll-up"], SScrollUp),
        (&["shift-scroll-down"], SScrollDown),
        (&["preview2-scroll-up"], Preview2ScrollUp),
        (&["preview2-scroll-down"], Preview2ScrollDown),
        (&["preview-scroll-up"], PreviewScrollUp),
        (&["preview-scroll-down"], PreviewScrollDown),
        (&["f10"], F10),
        (&["f11"], F11),
        (&["f12"], F12),
    ];
    let check = |name: &str, event: BindingEvent| {
        assert_eq!(
            parse_key_chords(name, "missing").unwrap(),
            (KeyChords::from([(event, name.into())]), vec![event]),
            "{name}"
        );
    };
    for &(names, event) in cases {
        for name in names {
            check(name, event.into());
        }
    }
    for (letter, event) in ('a'..='z').zip([
        CtrlA,
        CtrlB,
        CtrlC,
        CtrlD,
        CtrlE,
        CtrlF,
        CtrlG,
        CtrlBackspace,
        Tab,
        CtrlJ,
        CtrlK,
        CtrlL,
        Enter,
        CtrlN,
        CtrlO,
        CtrlP,
        CtrlQ,
        CtrlR,
        CtrlS,
        CtrlT,
        CtrlU,
        CtrlV,
        CtrlW,
        CtrlX,
        CtrlY,
        CtrlZ,
    ]) {
        check(&format!("ctrl-{letter}"), event.into());
        check(
            &format!("ctrl-alt-{letter}"),
            if letter == 'h' {
                CtrlAltBackspace.into()
            } else {
                ctrl_alt_key(letter).into()
            },
        );
    }
    for (n, event) in (1..=12).zip([F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12]) {
        check(&format!("f{n}"), event.into());
    }
    for (name, event) in [
        ("space", key(' ')),
        ("alt-space", alt_key(' ')),
        ("alt-enter", ctrl_alt_key('m')),
        ("alt-return", ctrl_alt_key('m')),
        ("alt-,", alt_key(',')),
        (",", key(',')),
        ("β", key('β')),
        ("Alt-β", alt_key('β')),
        ("Z", key('Z')),
    ] {
        check(name, event.into());
    }
    assert_eq!(
        parse_key_chords(",,a,,b,", "missing").unwrap().1,
        [key('a').into(), key('b').into(), key(',').into()]
    );
    for (name, error) in [
        ("", "missing"),
        ("Alt-ab", "unsupported key: Alt-ab"),
        // The Kelvin sign becomes an ASCII k in lower case, but is not a letter key.
        ("ctrl-\u{212a}", "unsupported key: ctrl-\u{212a}"),
        ("ctrl-alt-\u{212a}", "unsupported key: ctrl-alt-\u{212a}"),
        ("Every(1", "unsupported key: Every(1"),
    ] {
        assert_eq!(parse_key_chords(name, "missing").unwrap_err(), error);
    }
}

#[test]
fn rebinding_and_delimited_actions() {
    let mut map = Keymap::from([(key(',').into(), vec![Action::new(Down)])]);
    for (open, close) in [
        ('(', ')'),
        ('{', '}'),
        ('[', ']'),
        ('<', '>'),
        ('~', '~'),
        ('!', '!'),
        ('@', '@'),
        ('#', '#'),
        ('$', '$'),
        ('%', '%'),
        ('^', '^'),
        ('&', '&'),
        ('*', '*'),
        (';', ';'),
        ('/', '/'),
        ('|', '|'),
    ] {
        let binding = format!(",:+execute{open}a+b,c{close}+accept");
        parse_keymap(&mut map, &binding).unwrap();
        assert_eq!(
            map,
            Keymap::from([(
                key(',').into(),
                vec![
                    Action::new(Down),
                    Action {
                        a: "a+b,c".into(),
                        ..Action::new(Execute)
                    },
                    Action::new(Accept),
                ]
            )]),
            "{binding}"
        );
        parse_keymap(&mut map, ",:down").unwrap();
    }
    for (binding, error) in [
        ("f1:unbind()", "unbind target required"),
        ("f1:rebind(no-such-key)", "unsupported key: no-such-key"),
        ("f1:toggle-bind()", "toggle-bind target required"),
        ("f1:accept++abort", "unknown action: "),
    ] {
        assert_eq!(parse_keymap(&mut map, binding).unwrap_err(), error);
    }
    parse_toggle_sort(&mut map, "f2").unwrap();
    assert_eq!(map[&EventType::F2.into()], [Action::new(ToggleSort)]);
    assert_eq!(
        parse_toggle_sort(&mut map, "f1,f2").unwrap_err(),
        "multiple keys specified"
    );
    assert_eq!(
        default_keymap()[&EventType::CtrlZ.into()],
        [Action::new(SigStop)]
    );
}
