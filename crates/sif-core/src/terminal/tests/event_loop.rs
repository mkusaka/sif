use super::*;
use crate::Revision;
use crate::actions::{Keymap, parse_single_action_list};
use crate::options::{Options, parse_preview_window};
use crate::terminal::tests::publish;
use sif_tui::{MouseEvent, key};

fn terminal(keymap: Keymap) -> Terminal {
    super::super::test_terminal(Options {
        keymap,
        ..Options::default()
    })
}

fn take_inbox(terminal: &Terminal) -> mpsc::Receiver<LoopEvent> {
    terminal
        .0
        .channels
        .receivers
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .inbox
}

fn actions(text: &str) -> Vec<Action> {
    parse_single_action_list(text, false).unwrap()
}

fn input(loop_: &EventLoop<'_>) -> String {
    loop_.locked.input.text.iter().collect()
}

#[test]
fn shutdown_before_startup() {
    let terminal = terminal(Keymap::new());
    terminal.request_quit();
    terminal.run_loop().unwrap();
    assert!(terminal.has_exited());
    terminal.0.event_box.wait(|events| {
        assert!(matches!(
            events.remove(&crate::events::EventType::Quit),
            Some(CoreEvent::Quit(QuitSignal {
                code: EXIT_INTERRUPT,
                err: None
            }))
        ));
    });
    assert!(terminal.start(None).is_err());
}

#[test]
fn queued_startup_can_still_be_canceled() {
    let terminal = terminal(Keymap::new());
    terminal.start(None).unwrap();
    terminal.request_quit();
    terminal.run_loop().unwrap();
    assert!(terminal.has_exited());
    assert!(terminal.0.input.lock().unwrap().is_some());
}

#[test]
fn internal_events_coalesce_without_consuming_keys_or_callbacks() {
    let terminal = terminal(Keymap::from([
        (EventType::Result.into(), actions("put(a)")),
        (EventType::Load.into(), actions("put(b)")),
    ]));
    let channels = &terminal.0.channels;
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    channels.send(LoopEvent::Internal(EventType::Result.as_event()));
    channels.send(LoopEvent::Key(key('x')));
    channels.send(LoopEvent::Callback(VersionedCallback {
        version: 0,
        callback: Box::new(|loop_| {
            loop_.locked.input.text.push('c');
            loop_.locked.input.cx += 1;
        }),
    }));
    channels.send(LoopEvent::Internal(EventType::Load.as_event()));
    channels.send(LoopEvent::Callback(VersionedCallback {
        version: 1,
        callback: Box::new(|_| panic!("stale callback ran")),
    }));
    for expected in ["ab", "abx", "abxc"] {
        let event = loop_.receive_batch().unwrap();
        loop_.locked.relock();
        assert!(loop_.prepare_batch(event));
        assert!(loop_.process_iteration());
        assert_eq!(input(&loop_), expected);
        loop_.locked.unlock();
    }
    assert!(loop_.deferred.is_empty());
    assert!(loop_.inbox.try_recv().is_err());
}

#[test]
fn bracketed_paste_fires_change_once() {
    let terminal = terminal(Keymap::from([
        (
            EventType::BracketedPasteBegin.into(),
            vec![Action::new(ActionType::BracketedPasteBegin)],
        ),
        (
            EventType::BracketedPasteEnd.into(),
            vec![Action::new(ActionType::BracketedPasteEnd)],
        ),
        (EventType::Change.into(), actions("put(!)")),
    ]));
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    loop_.locked.wait.searching = false;
    for (event, expected, changed, pending) in [
        (EventType::BracketedPasteBegin.as_event(), "", false, false),
        (key('é'), "é", false, true),
        (key('ß'), "éß", false, true),
        (EventType::BracketedPasteEnd.as_event(), "éß!", true, true),
    ] {
        loop_.changed = false;
        loop_.query_changed = false;
        assert!(loop_.prepare_batch(LoopEvent::Key(event)));
        assert!(loop_.process_iteration());
        assert_eq!(input(&loop_), expected);
        assert_eq!(loop_.changed, changed);
        // An explicit wait in the same key binding can see its own edit,
        // even though ordinary search dispatch is deferred until paste-end.
        assert_eq!(loop_.search_pending(), pending);
    }
}

fn invoke(loop_: &mut EventLoop<'_>, binding: &str) {
    let invocations: Vec<_> = actions(binding).into_iter().map(Invocation::from).collect();
    assert!(loop_.do_actions(&invocations), "{binding}");
}

#[test]
fn query_delete_actions_respect_the_cursor_and_eof() {
    for (query, cursor, binding, expected, expected_cursor, quit) in [
        ("é猫z", 0, "delete-char/eof", "猫z", 0, false),
        ("é猫z", 3, "delete-char/eof", "é猫z", 3, false),
        ("", 0, "delete-char/eof", "", 0, true),
        ("", 0, "delete-char", "", 0, false),
        ("é猫z", 2, "backward-delete-char", "éz", 1, false),
        ("é猫z", 2, "backward-delete-char/eof", "éz", 1, false),
        ("é猫z", 0, "backward-delete-char", "é猫z", 0, false),
        ("é猫z", 0, "backward-delete-char/eof", "é猫z", 0, false),
        ("", 0, "backward-delete-char/eof", "", 0, true),
    ] {
        let terminal = terminal(Keymap::new());
        let (permit, _) = mpsc::sync_channel(1);
        let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
        loop_.locked.relock();
        loop_.locked.input.text = query.chars().collect();
        loop_.locked.input.cx = cursor;
        invoke(&mut loop_, binding);
        assert_eq!(input(&loop_), expected, "{binding}");
        assert_eq!(loop_.locked.input.cx, expected_cursor, "{binding}");
        assert_eq!(loop_.requests.contains(&Req::Quit), quit, "{binding}");
    }
}

#[test]
fn backward_eof_fires_only_when_the_query_was_empty_before_the_edit() {
    for action in [
        "backward-delete-char",
        "unix-line-discard",
        "unix-word-rubout",
    ] {
        for (query, expected) in [("é", ""), ("", "eof")] {
            let terminal = terminal(Keymap::from([
                (key('x').into(), actions(action)),
                (EventType::BackwardEOF.into(), actions("put(eof)")),
            ]));
            let (permit, _) = mpsc::sync_channel(1);
            let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
            loop_.locked.relock();
            loop_.locked.input.text = query.chars().collect();
            loop_.locked.input.cx = query.chars().count();
            assert!(loop_.prepare_batch(LoopEvent::Key(key('x'))));
            assert!(loop_.process_iteration());
            assert_eq!(input(&loop_), expected, "{action}, {query:?}");
        }
    }
}

#[test]
fn query_word_motions_and_kills_follow_fzf_boundaries() {
    // Punctuation separates words, camel-case also separates subwords, and
    // Unix word rubout treats the entire nonblank stretch as one word.
    for (cursor, binding, expected, expected_cursor) in [
        (0, "forward-word+put(|)", "éaCat|.dog tail", 6),
        (0, "forward-subword+put(|)", "éa|Cat.dog tail", 3),
        (10, "backward-word+put(|)", "éaCat.|dog tail", 7),
        (5, "backward-subword+put(|)", "éa|Cat.dog tail", 3),
        (0, "kill-word+end-of-line+yank", ".dog tailéaCat", 14),
        (0, "kill-subword+end-of-line+yank", "Cat.dog tailéa", 14),
        (5, "kill-line+beginning-of-line+yank", ".dog tailéaCat", 9),
        (
            9,
            "unix-line-discard+end-of-line+yank",
            " tailéaCat.dog",
            14,
        ),
        (9, "unix-word-rubout+end-of-line+yank", " tailéaCat.dog", 14),
        (
            9,
            "backward-kill-word+end-of-line+yank",
            "éaCat. taildog",
            14,
        ),
        (
            5,
            "backward-kill-word+end-of-line+yank",
            ".dog tailéaCat",
            14,
        ),
        (
            5,
            "backward-kill-subword+end-of-line+yank",
            "éa.dog tailCat",
            14,
        ),
        // An empty kill at end of line must leave the previous yank intact.
        (
            0,
            "kill-subword+end-of-line+kill-word+yank",
            "Cat.dog tailéa",
            14,
        ),
        (
            0,
            "kill-subword+unix-line-discard+yank",
            "éaCat.dog tail",
            2,
        ),
        (
            0,
            "forward-char+forward-char+backward-char+put(|)",
            "é|aCat.dog tail",
            2,
        ),
    ] {
        let terminal = terminal(Keymap::new());
        let (permit, _) = mpsc::sync_channel(1);
        let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
        loop_.locked.relock();
        loop_.locked.input.text = "éaCat.dog tail".chars().collect();
        loop_.locked.input.cx = cursor;
        invoke(&mut loop_, binding);
        assert_eq!(input(&loop_), expected, "{binding}");
        assert_eq!(loop_.locked.input.cx, expected_cursor, "{binding}");
    }
}

#[test]
fn position_and_page_bindings_navigate_single_and_multiline_results() {
    use sif_tui::{WindowType, make_border_style};

    for (multiline, kind, forward, back, page_target) in [
        (
            false,
            crate::options::LayoutType::Default,
            "page-up",
            "half-page-down",
            4,
        ),
        (
            true,
            crate::options::LayoutType::Reverse,
            "page-down",
            "page-up",
            1,
        ),
    ] {
        let terminal = super::super::test_terminal(Options {
            inputless: true,
            read_zero: multiline,
            multi_line: multiline,
            layout: kind,
            scroll_off: 0,
            ..Options::default()
        });
        let row = if multiline {
            b"a\nb\nc\nd\ne".as_slice()
        } else {
            b"a"
        };
        publish(&terminal, Revision::default(), true, &[row; 8]);
        let (permit, _) = mpsc::sync_channel(1);
        let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
        loop_.locked.relock();
        loop_.locked.windows.list = Some(loop_.locked.renderer.new_window(
            0,
            0,
            30,
            5,
            WindowType::List,
            make_border_style(BorderShape::None, false),
            true,
        ));
        for (binding, expected) in [
            ("last", 7),
            ("pos(-2)", 6),
            ("pos(3)", 2),
            ("first", 0),
            (forward, page_target),
            (back, if multiline { 0 } else { 2 }),
        ] {
            invoke(&mut loop_, binding);
            assert_eq!(
                loop_.locked.list.current_index(),
                Some(expected),
                "{binding}"
            );
        }
    }
}

#[test]
fn toggle_and_move_only_advances_when_the_selection_changes() {
    let terminal = super::super::test_terminal(Options {
        multi: 1,
        ..Options::default()
    });
    publish(&terminal, Revision::default(), true, &[b"a", b"b", b"c"]);
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    for (binding, current, selected) in [
        ("toggle+toggle-out", 1, None), // Deselection also allows movement.
        ("toggle-out", 2, Some(1)),
        ("toggle-in", 2, Some(1)), // --multi=1 rejects a second selection.
    ] {
        invoke(&mut loop_, binding);
        assert_eq!(
            loop_.locked.list.current_index(),
            Some(current),
            "{binding}"
        );
        assert!(
            loop_
                .locked
                .list
                .selected
                .ordered()
                .map(|item| item.index())
                .eq(selected)
        );
    }
}

#[test]
fn exit_status_and_stdout_distinguish_accept_from_print_query() {
    use crate::options::Printer;

    for (rows, binding, request, code, records) in [
        (
            &[b"a".as_slice(), b"b", b"c"][..],
            "last+toggle+first+toggle+print(note)+accept",
            Req::Close,
            EXIT_OK,
            &["é", "", "note", "c", "a"][..],
        ),
        (
            &[b"a".as_slice()][..],
            "accept",
            Req::Close,
            EXIT_OK,
            &["é", "", "a"][..],
        ),
        (&[][..], "accept", Req::Close, EXIT_NO_MATCH, &["é", ""][..]),
        (
            &[b"a".as_slice()][..],
            "print-query",
            Req::PrintQuery,
            EXIT_OK,
            &["é"][..],
        ),
        (&[][..], "abort", Req::Quit, EXIT_INTERRUPT, &[][..]),
    ] {
        let opts = crate::options::parse_options(
            false,
            &[
                "--multi".into(),
                "--print-query".into(),
                "--expect=ctrl-x".into(),
            ],
        )
        .unwrap();
        let terminal = super::super::test_terminal(opts);
        publish(&terminal, Revision::default(), true, rows);
        let (permit, _) = mpsc::sync_channel(1);
        let (send, receive) = mpsc::channel();
        let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
        loop_.locked.relock();
        loop_.locked.output.printer = Printer::records(send);
        loop_.locked.input.text = vec!['é'];
        loop_.locked.input.cx = 1;
        invoke(&mut loop_, binding);
        assert!(loop_.requests.contains(&request), "{binding}");
        assert_eq!(loop_.locked.render_exit(request), code, "{binding}");
        assert_eq!(
            receive.try_iter().collect::<Vec<_>>(),
            records.iter().map(|s| s.as_bytes()).collect::<Vec<_>>(),
            "{binding}"
        );
    }
}

#[test]
fn history_replays_edits_in_the_session_without_overwriting_saved_queries() {
    use crate::{functions::TestDir, history::History};

    let dir = TestDir::new();
    let path = dir.0.join("history");
    std::fs::write(&path, b"first\nsecond\n").unwrap();
    let terminal = super::super::test_terminal(Options {
        history: Some(History::new(&path, 10).unwrap()),
        ..Options::default()
    });
    publish(&terminal, Revision::default(), true, &[b"replacement"]);
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    for (binding, expected) in [
        ("replace-query+put(!)", "replacement!"),
        ("prev-history", "second"),
        ("put(?)+prev-history", "first"),
        ("next-history", "second?"),
        ("next-history", "replacement!"),
        ("clear-query", ""),
    ] {
        invoke(&mut loop_, binding);
        assert_eq!(input(&loop_), expected, "{binding}");
        assert_eq!(loop_.locked.input.cx, expected.len(), "{binding}");
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"first\nsecond\n");
}

#[test]
fn only_successful_finishes_and_become_write_the_query_to_history() {
    use crate::{functions::TestDir, history::History};

    let dir = TestDir::new();
    let path = dir.0.join("history");
    for (request, code, expected) in [
        (Req::Close, EXIT_NO_MATCH, "saved\nquery\n"),
        (Req::PrintQuery, EXIT_OK, "saved\nquery\n"),
        (Req::Become, EXIT_BECOME, "saved\nquery\n"),
        (Req::Quit, EXIT_INTERRUPT, "saved\n"),
        (Req::Fatal, EXIT_ERROR, "saved\n"),
    ] {
        std::fs::write(&path, b"saved\n").unwrap();
        let terminal = super::super::test_terminal(Options {
            history: Some(History::new(&path, 10).unwrap()),
            ..Options::default()
        });
        let mut locked = LockedState::lock(&terminal.0, true);
        locked.input.text = "query".chars().collect();
        locked.input.cx = 5;
        assert_eq!(locked.render_exit(request), code);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    }
}

#[test]
fn binding_slots_survive_trigger_unbind_and_rebind() {
    let a = key('a').into();
    let b = key('b').into();
    let terminal = terminal(Keymap::from([
        (a, actions("change-nth(1|2|3)")),
        (b, actions("change-nth(1|2|3)")),
    ]));
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    let bindings = |text: &str| {
        actions(text)
            .into_iter()
            .map(Invocation::from)
            .collect::<Vec<_>>()
    };
    let slot = ActionSlot { event: a, index: 0 };
    assert!(loop_.do_actions(&bindings("trigger(a)+unbind(a)")));
    assert_eq!(loop_.locked.binding.argument_overrides[&slot], "2|3|1");
    assert!(!loop_.locked.binding.keymap.contains_key(&a));
    assert!(loop_.do_actions(&bindings("trigger(b)+rebind(a)")));
    assert_eq!(
        loop_.locked.binding.argument_overrides[&ActionSlot { event: b, index: 0 }],
        "3|1|2"
    );
    assert_eq!(loop_.locked.binding.argument_overrides[&slot], "2|3|1");
    assert_eq!(loop_.actions_for(a)[0].slot, Some(slot));
}

#[test]
fn callback_wait_appends_pending_actions_with_binding_identity() {
    let key = key('w').into();
    let terminal = terminal(Keymap::from([(key, actions("wait+put(x)"))]));
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    loop_.locked.wait.blocked = true;
    let actions = loop_.actions_for(key);
    assert!(loop_.do_actions(&actions));
    assert!(loop_.locked.wait.pending.is_empty());
    loop_.in_bg_callback = true;
    assert!(loop_.do_actions(&actions));
    assert_eq!(loop_.locked.wait.pending.len(), 1);
    assert_eq!(
        loop_.locked.wait.pending[0].slot,
        Some(ActionSlot {
            event: key,
            index: 1
        })
    );
    assert_eq!(input(&loop_), "");
    loop_.in_bg_callback = false;
    loop_.locked.unblock_wait();
    assert!(loop_.prepare_batch(LoopEvent::Wake));
    assert!(loop_.process_iteration());
    assert_eq!(input(&loop_), "x");
    assert!(loop_.changed);
}

#[test]
fn expected_timer_can_exceed_unicode() {
    let interval = 2_000_000;
    let event = BindingEvent::Every(interval);
    let terminal = super::super::test_terminal(Options {
        keymap: Keymap::from([(event, actions("put(ignored)"))]),
        expect: [(event, "every(2000s)".into())].into(),
        ..Options::default()
    });
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    let (accepted, ack) = mpsc::channel();
    assert!(loop_.prepare_batch(LoopEvent::Timer { interval, accepted }));
    assert_eq!(ack.try_recv(), Ok(()));
    assert!(!loop_.process_iteration());
    assert_eq!(input(&loop_), "");
    assert_eq!(loop_.locked.binding.pressed, "every(2000s)");
    assert!(terminal.0.req_box.peek(Req::Close));
}

#[test]
fn input_worker_reads_once_per_permit() {
    let terminal = terminal(Keymap::new());
    let inbox = take_inbox(&terminal);
    let input = terminal.0.input.lock().unwrap().take().unwrap();
    let shared = Arc::clone(&terminal.0);
    let (permit, barrier) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || shared.read_keys(input, barrier));
    let expect_blocked = || {
        assert!(matches!(
            inbox.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ))
    };
    expect_blocked();
    permit.send(()).unwrap();
    assert!(matches!(
        inbox.recv_timeout(Duration::from_secs(1)).unwrap(),
        LoopEvent::Key(Event {
            event_type: EventType::Fatal,
            ..
        })
    ));
    expect_blocked();
    drop(permit);
    worker.join().unwrap();
}

#[test]
fn manual_preview_scroll_keeps_the_header_and_resumes_follow_at_the_last_page() {
    use crate::terminal::preview::PreviewResult;
    use sif_tui::{WindowType, make_border_style};

    let terminal = terminal(Keymap::new());
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    let window = loop_.locked.renderer.new_window(
        0,
        0,
        20,
        3,
        WindowType::Preview,
        make_border_style(BorderShape::None, false),
        true,
    );
    let pane = &mut loop_.locked.previews[PaneId::Primary];
    pane.window = Some(window);
    pane.active_opts_mut().header_lines = 1;
    pane.output.following.force(true);
    pane.output.result = PreviewResult {
        version: 1,
        lines: [b"header".as_slice(), b"one", b"two", b"three", b"four"]
            .map(Arc::from)
            .into(),
        ..PreviewResult::default()
    };
    for (binding, offset, following) in [
        ("preview-down", 2, false),
        ("preview-down", 3, true),
        ("preview-up", 2, false),
        ("preview-up", 0, false),
        ("preview-up", 0, false),
    ] {
        loop_.locked.previews[PaneId::Primary].output.offset_pending = true;
        invoke(&mut loop_, binding);
        let output = &loop_.locked.previews[PaneId::Primary].output;
        assert_eq!(output.offset, offset, "{binding}");
        assert_eq!(output.following.enabled(), following, "{binding}");
        assert!(
            !output.offset_pending,
            "manual scrolling overrides the initial offset"
        );
    }
    let output = &mut loop_.locked.previews[PaneId::Primary].output;
    output.result.version += 1;
    output.result.lines = [
        Arc::from(b"header".as_slice()),
        Arc::from(b"only line".as_slice()),
    ]
    .into();
    output.offset_pending = true;
    invoke(&mut loop_, "preview-down");
    let output = &loop_.locked.previews[PaneId::Primary].output;
    assert_eq!(output.offset, 0, "all lines fit");
    assert!(!output.offset_pending);
}

#[test]
fn preview_window_restores_the_original_alternative_toggles() {
    let mut opts = Options::default();
    opts.preview.command = "echo preview".into();
    parse_preview_window(&mut opts.preview, "down:30%,<1000(up:4)", false).unwrap();
    let terminal = super::super::test_terminal(opts);
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    loop_.locked.resize_windows(&terminal.0.config, None, false);
    assert_eq!(
        loop_.locked.previews.primary().active_variant,
        super::super::preview::PreviewVariant::Alternative
    );
    for (binding, wrap) in [
        ("toggle-preview-wrap", true),
        ("change-preview-window(<1000(up:4:nowrap))", false),
        ("change-preview-window()", true),
    ] {
        let invocations: Vec<_> = actions(binding).into_iter().map(Invocation::from).collect();
        assert!(loop_.do_actions(&invocations));
        assert_eq!(loop_.locked.previews.primary().active_opts().wrap, wrap);
    }
    let default = actions("change-preview-window(default)").pop().unwrap();
    assert!(loop_.do_action(&default.into()));
    assert!(loop_.locked.previews.primary().opts.alternative.is_none());
}

#[test]
fn header_click_runs_binding_on_release_and_keeps_its_action() {
    let terminal = super::super::test_terminal(Options {
        keymap: [(EventType::ClickHeader.into(), actions("put(x)"))].into(),
        header: vec!["header".into()],
        header_border_shape: BorderShape::Rounded,
        ..Options::default()
    });
    let (permit, _) = mpsc::sync_channel(1);
    let mut loop_ = EventLoop::new(&terminal.0, take_inbox(&terminal), permit);
    loop_.locked.relock();
    loop_.locked.resize_windows(&terminal.0.config, None, false);
    let window = loop_.locked.windows.get(WindowId::Header);
    let x = window.left() + loop_.locked.header_indent(BorderShape::Rounded) + 1;
    let y = window.top();
    for down in [true, false] {
        let event = Event {
            mouse_event: Some(MouseEvent {
                x,
                y,
                down,
                left: true,
                ..MouseEvent::default()
            }),
            ..EventType::Mouse.as_event()
        };
        assert!(loop_.prepare_batch(LoopEvent::Key(event)));
        assert!(loop_.process_iteration());
        assert_eq!(input(&loop_), if down { "" } else { "x" });
    }
    assert_eq!(loop_.locked.sections.click_header, Some((1, 2)));
    assert_eq!(loop_.locked.binding.last_action.t, ActionType::Put);
}

#[test]
fn timer_waits_for_acknowledgment() {
    let terminal = terminal(Keymap::from([(BindingEvent::Every(10), actions("put(t)"))]));
    let inbox = take_inbox(&terminal);
    terminal.0.start_timers();
    let next = || match inbox.recv_timeout(Duration::from_secs(1)).unwrap() {
        LoopEvent::Timer {
            interval: 10,
            accepted,
        } => accepted,
        _ => panic!("expected the configured timer"),
    };
    let first = next();
    assert!(matches!(
        inbox.recv_timeout(Duration::from_millis(50)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    first.send(()).unwrap();
    let pending = next();
    terminal.0.channels.stop();
    pending.send(()).unwrap();
    assert!(matches!(
        inbox.recv_timeout(Duration::from_millis(50)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
}
