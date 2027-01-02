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
