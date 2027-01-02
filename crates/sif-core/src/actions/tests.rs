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
