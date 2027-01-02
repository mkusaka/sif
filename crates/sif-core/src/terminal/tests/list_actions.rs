use super::*;
use crate::actions::{Keymap, parse_single_action_list};
use crate::events::EventType as CoreEventType;
use crate::options::{LayoutType, Options, TRACK_ENABLED, track_current};
use crate::server::GetParams;
use crate::terminal::{test_terminal, tests::publish};
use crate::{Chunk, Item, MatchResult, Merger, RankedItem, Revision};
use sif_tui::{WindowType, make_border_style};

fn actions(binding: &str) -> Vec<Action> {
    parse_single_action_list(binding, false).unwrap()
}

fn terminal(multi: i32, layout: LayoutType) -> Terminal {
    test_terminal(Options {
        inputless: true,
        layout,
        multi,
        scroll_off: 0,
        keymap: Keymap::from([(EventType::Multi.into(), actions("print(multi)"))]),
        ..Options::default()
    })
}

fn attach(term: &Terminal, height: i32) -> EventLoop<'_> {
    let (permit, _) = mpsc::sync_channel(1);
    let inbox = term
        .0
        .channels
        .receivers
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .inbox;
    let mut loop_ = EventLoop::new(&term.0, inbox, permit);
    loop_.locked.relock();
    loop_.locked.windows.list = Some(loop_.locked.renderer.new_window(
        0,
        0,
        30,
        height,
        WindowType::List,
        make_border_style(BorderShape::None, false),
        true,
    ));
    loop_
}

fn run(loop_: &mut EventLoop<'_>, binding: &str) -> bool {
    loop_.requests.clear();
    loop_.changed = false;
    loop_.locked.output.print_queue.clear();
    let (accepted, _) = mpsc::channel();
    assert!(loop_.prepare_batch(LoopEvent::Server {
        actions: actions(binding),
        accepted,
    }));
    assert!(loop_.process_iteration(), "{binding}");
    !loop_.locked.output.print_queue.is_empty()
}

fn selected(loop_: &EventLoop<'_>) -> Vec<i32> {
    loop_
        .locked
        .list
        .selected
        .ordered()
        .map(|item| item.index())
        .collect()
}

fn results(term: &Terminal, rows: &[&[u8]], matches: &[u32]) {
    publish_ranked(term, rows, matches, Revision::default(), true);
}

fn publish_ranked(
    term: &Terminal,
    rows: &[&[u8]],
    matches: &[u32],
    revision: Revision,
    final_: bool,
) {
    let chunks = vec![Arc::new(Chunk::new(
        rows.iter()
            .enumerate()
            .map(|(i, row)| Item::new(row, i as i32))
            .collect(),
    ))]
    .into();
    let mut merger = Merger::from_lists(
        Arc::clone(&chunks),
        vec![
            matches
                .iter()
                .map(|&item| RankedItem {
                    item,
                    ..Default::default()
                })
                .collect(),
        ],
        true,
        false,
        revision,
    );
    merger.final_ = final_;
    term.update_list(
        MatchResult {
            merger: Some(Arc::new(merger)),
            pass_merger: Some(Arc::new(Merger::pass(chunks, false, revision, 0))),
            ..MatchResult::default()
        },
        None,
    );
}

#[test]
fn selections_follow_match_scope_and_selection_order() {
    for multi in [0, 3] {
        let term = terminal(multi, LayoutType::Default);
        results(&term, &[b"a", b"b", b"c", b"d", b"e"], &[0, 2, 4]);
        let mut loop_ = attach(&term, 5);
        for (binding, expected, event, refresh) in [
            ("deselect-all", &[][..], false, true),
            ("clear-selection", &[][..], true, true),
            ("select", &[0][..], true, true),
            ("select", &[0][..], false, false),
            ("deselect", &[][..], true, true),
            ("deselect", &[][..], false, false),
            ("toggle", &[0][..], true, true),
            ("select-all", &[0, 2, 4][..], true, true),
            ("select-all", &[0, 2, 4][..], false, true),
            ("toggle-all", &[][..], true, true),
            ("select-all", &[0, 2, 4][..], true, true),
            ("deselect-all", &[][..], true, true),
        ] {
            assert_eq!(
                run(&mut loop_, binding),
                multi > 0 && event,
                "{multi}: {binding}"
            );
            assert_eq!(
                selected(&loop_),
                if multi > 0 { expected } else { &[] },
                "{multi}: {binding}"
            );
            assert_eq!(
                loop_.requests.contains(&Req::Info),
                multi > 0 && refresh,
                "{multi}: {binding}"
            );
        }
        if multi > 0 {
            run(&mut loop_, "last");
            for (binding, current, selection) in [
                ("toggle-down", 2, &[4][..]),
                ("toggle-up", 4, &[4, 2][..]),
                ("toggle-up", 4, &[2][..]),
                ("clear-selection", 4, &[][..]),
            ] {
                assert!(run(&mut loop_, binding), "{binding}");
                assert_eq!(
                    loop_.locked.list.current_index(),
                    Some(current),
                    "{binding}"
                );
                assert_eq!(selected(&loop_), selection, "{binding}");
            }
            for (binding, expected, event) in [
                ("enable-raw+pos(2)+select", &[1][..], true),
                ("deselect-all", &[1][..], true), // The nonmatch survives.
                ("select-all", &[1, 0, 2][..], true), // It still takes a slot.
                ("toggle-all", &[1, 4][..], true),
                ("toggle-all", &[1, 0, 2][..], true),
                ("clear-selection+select", &[1][..], true),
            ] {
                assert_eq!(run(&mut loop_, binding), event, "{binding}");
                assert_eq!(selected(&loop_), expected, "{binding}");
            }
        }
    }
}

#[test]
fn bulk_selections_keep_order_after_an_individual_reselection() {
    let term = terminal(100, LayoutType::Default);
    publish(&term, Revision::default(), true, &[b"row".as_slice(); 70]);
    let mut loop_ = attach(&term, 5);
    assert!(!run(&mut loop_, "deselect-all"));
    assert!(selected(&loop_).is_empty());
    let before = loop_.locked.selection.version;
    assert!(run(&mut loop_, "select-all"));
    assert_eq!(selected(&loop_), (0..70).collect::<Vec<_>>());
    assert!(!run(&mut loop_, "select-all"));
    assert_eq!(selected(&loop_), (0..70).collect::<Vec<_>>());
    // Reload tracking saves these order keys independently of the run. Like
    // individual selections, every new key follows the previous high-water mark.
    let after = loop_.locked.selection.version;
    assert!(
        loop_
            .locked
            .list
            .selected
            .unordered()
            .all(|(order, _)| (before < order) && (order <= after))
    );
    assert!(run(&mut loop_, "deselect+select"));
    assert_eq!(selected(&loop_), (1..70).chain([0]).collect::<Vec<_>>());
    assert!(run(&mut loop_, "toggle-all"));
    assert!(selected(&loop_).is_empty());
    // An event is due for the whole binding, even when its two steps leave
    // the same selected rows (the selection has been made anew).
    assert!(run(&mut loop_, "select-all+deselect-all"));
    assert!(selected(&loop_).is_empty());
    assert!(run(&mut loop_, "select-all"));
    assert!(run(&mut loop_, "deselect-all+select-all"));
    assert_eq!(selected(&loop_), (0..70).collect::<Vec<_>>());
    let before = loop_.locked.selection.version;
    assert!(run(&mut loop_, "deselect-all"));
    let bulk = loop_.locked.selection.version - before;
    assert!(run(&mut loop_, "select-all"));
    let before = loop_.locked.selection.version;
    let individual = (1..=70)
        .map(|pos| format!("pos({pos})+deselect"))
        .collect::<Vec<_>>()
        .join("+");
    assert!(run(&mut loop_, &individual));
    assert!(selected(&loop_).is_empty());
    assert_eq!(loop_.locked.selection.version - before, bulk);
}

#[test]
fn exclusions_are_ordered_within_a_binding_and_reach_the_searcher() {
    let term = terminal(4, LayoutType::Default);
    publish(&term, Revision::default(), true, &[b"a", b"b", b"c", b"d"]);
    let mut loop_ = attach(&term, 5);
    let mut previous_request = None;
    for (binding, selection, multi, want) in [
        (
            "select+last+select+first+exclude",
            &[3][..],
            true,
            Some((&[0][..], true)),
        ),
        (
            "exclude-multi+select",
            &[0][..],
            true,
            Some((&[0, 3][..], true)),
        ),
        ("exclude-multi", &[][..], true, Some((&[0, 3][..], true))),
        ("restore-excluded", &[][..], false, Some((&[][..], true))),
        ("restore-excluded", &[][..], false, None),
        (
            "first+select+pos(2)+exclude+restore-excluded+pos(3)+exclude",
            &[0][..],
            true,
            Some((&[2][..], true)),
        ),
        (
            "clear-selection+exclude-multi",
            &[][..],
            true,
            Some((&[2][..], true)),
        ),
        ("toggle-sort", &[][..], false, Some((&[2][..], false))),
        ("toggle-sort", &[][..], false, Some((&[2][..], true))),
    ] {
        assert_eq!(run(&mut loop_, binding), multi, "{binding}");
        assert_eq!(selected(&loop_), selection, "{binding}");
        loop_.finish_iteration();
        let events = &term.0.event_box;
        assert_eq!(
            events.peek(CoreEventType::SearchNew),
            want.is_some(),
            "{binding}"
        );
        if let Some((excluded, sort)) = want {
            let request = events.wait(|events| match events.remove(&CoreEventType::SearchNew) {
                Some(CoreEvent::SearchNew(request)) => request,
                _ => panic!("{binding}: missing search"),
            });
            let mut indices: Vec<_> = request.excluded.indices.iter().copied().collect();
            indices.sort_unstable();
            assert_eq!(
                (indices.as_slice(), request.sort),
                (excluded, sort),
                "{binding}"
            );
            // Restoring on its own must invalidate the matcher's cached exclusions.
            if binding == "restore-excluded" {
                assert!(request.excluded.version > previous_request.unwrap());
            }
            previous_request = Some(request.excluded.version);
        }
        loop_.locked.relock();
    }

    loop_.locked.unlock();
    publish(&term, Revision::default(), true, &[]);
    loop_.locked.relock();
    for (binding, searches) in [("exclude", false), ("exclude-multi", true)] {
        assert!(!run(&mut loop_, binding));
        loop_.finish_iteration();
        let events = &term.0.event_box;
        assert_eq!(events.peek(CoreEventType::SearchNew), searches, "{binding}");
        loop_.locked.relock();
    }
}

#[test]
fn selected_navigation_wraps_in_visual_order() {
    for (layout, forward, backward) in [
        (LayoutType::Default, "prev-selected", "next-selected"),
        (LayoutType::Reverse, "next-selected", "prev-selected"),
    ] {
        let term = terminal(4, layout);
        publish(&term, Revision::default(), true, &[b"row".as_slice(); 8]);
        let mut loop_ = attach(&term, 5);
        run(&mut loop_, "pos(7)+select+pos(2)+select+pos(5)+select");
        for (binding, current) in [
            (forward, 6),
            (forward, 1),
            (backward, 6),
            (backward, 4),
            (backward, 1),
        ] {
            assert!(!run(&mut loop_, binding));
            assert_eq!(
                loop_.locked.list.current_index(),
                Some(current),
                "{layout:?}: {binding}"
            );
            assert!(loop_.requests.contains(&Req::List));
        }
        assert_eq!(selected(&loop_), [6, 1, 4]);
        run(&mut loop_, "clear-selection+select");
        assert!(!run(&mut loop_, forward));
        assert_eq!(loop_.locked.list.current_index(), Some(1));
        assert!(!loop_.requests.contains(&Req::List));
    }
}

#[test]
fn offsets_scroll_the_viewport_then_move_the_cursor_at_its_edge() {
    for (layout, forward, backward) in [
        (LayoutType::Default, "offset-up", "offset-down"),
        (LayoutType::Reverse, "offset-down", "offset-up"),
    ] {
        let term = terminal(0, layout);
        publish(&term, Revision::default(), true, &[b"row".as_slice(); 12]);
        let mut loop_ = attach(&term, 5);
        for (binding, cursor, offset) in [
            ("pos(7)", 6, 2),
            ("offset-middle", 6, 4),
            (forward, 6, 5),
            (forward, 6, 6),
            (forward, 7, 7),
            (backward, 7, 6),
        ] {
            run(&mut loop_, binding);
            loop_.locked.constrain(); // The list renderer applies the same viewport constraint.
            assert_eq!(
                (loop_.locked.list.cy, loop_.locked.list.offset),
                (cursor, offset),
                "{layout:?}: {binding}"
            );
        }
    }
}

#[test]
fn raw_actions_keep_focus_and_screen_row_across_result_orders() {
    let term = terminal(3, LayoutType::Default);
    let rows = [b"row".as_slice(); 11];
    results(&term, &rows, &[9, 2, 6, 0, 10]);
    let mut loop_ = attach(&term, 5);
    for (binding, current, raw, screen_row) in [
        ("up-match", 2, false, 1),
        ("enable-raw", 2, true, 1),
        ("enable-raw", 2, true, 1),
        ("up", 3, true, 2),
        ("up-match", 6, true, 5),
        ("down-match", 2, true, 1),
        ("offset-down", 2, true, 2),
        ("down-match", 0, true, 0),
        ("down-match", 0, true, 0), // No match in that direction.
        ("best", 9, true, 4),
        ("up", 10, true, 5),
        ("down", 9, true, 4),
        ("select+pos(8)+select", 7, true, 2),
        ("toggle-raw", 6, false, 2), // 6 rather than the higher-ranked 9.
        ("best", 9, false, 0),
        ("toggle-raw", 9, true, 0),
        ("disable-raw", 9, false, 0),
        ("disable-raw", 9, false, 0),
    ] {
        run(&mut loop_, binding);
        let list = &loop_.locked.list;
        assert_eq!(
            (list.current_index(), list.raw, list.cy - list.offset),
            (Some(current), raw, screen_row),
            "{binding}"
        );
        if matches!(binding, "toggle-raw" | "disable-raw") {
            assert_eq!(selected(&loop_), [9], "{binding}");
        }
    }

    // With no matches, match-only movement does not move through raw rows.
    loop_.locked.unlock();
    results(&term, &rows, &[]);
    loop_.locked.relock();
    run(&mut loop_, "enable-raw+pos(4)");
    for binding in ["up-match", "down-match", "best"] {
        run(&mut loop_, binding);
        assert_eq!(loop_.locked.list.current_index(), Some(3), "{binding}");
    }
    run(&mut loop_, "clear-selection+disable-raw");
    assert_eq!(loop_.locked.list.current_index(), None);
    // Idempotent raw actions do not redraw. With no selection, leaving raw
    // needs a list refresh, but no refresh of the selected count.
    run(&mut loop_, "enable-raw");
    run(&mut loop_, "enable-raw");
    assert!(loop_.requests.is_empty());
    run(&mut loop_, "disable-raw");
    assert_eq!(loop_.requests, [Req::List]);

    loop_.locked.unlock();
    results(&term, &rows, &[2, 6, 8]);
    loop_.locked.relock();
    run(&mut loop_, "enable-raw+pos(8)+disable-raw");
    assert_eq!(
        loop_.locked.list.current_index(),
        Some(8),
        "ties favor the later raw row"
    );
    run(&mut loop_, "enable-raw+pos(5)+disable-raw");
    assert_eq!(loop_.locked.list.current_index(), Some(6));
}

#[test]
fn list_actions_during_a_held_update_handle_missing_focus() {
    for (prepare, matches, binding, cursor) in [
        ("last+reload(printf not-run)+wait", &[][..], "best", 0),
        (
            "enable-raw+last+reload(printf not-run)+wait",
            &[3][..],
            "disable-raw",
            4,
        ),
    ] {
        let term = terminal(0, LayoutType::Default);
        publish(&term, Revision::default(), true, &[b"old".as_slice(); 5]);
        let mut loop_ = attach(&term, 5);
        run(&mut loop_, prepare);
        loop_.finish_iteration();

        // ReadFin can precede an older partial scan. Wait keeps the old cursor
        // while a callback may still run its actions, including with no list rows
        // visible (e.g. a short terminal). The reported position is not clamped
        // by a redraw until the list is shown again.
        term.update_count(4, true, None);
        publish_ranked(
            &term,
            &[b"new".as_slice(); 4],
            matches,
            Revision::default(),
            false,
        );
        loop_.locked.relock();
        assert!(loop_.locked.wait.blocked);
        assert_eq!(loop_.locked.list.cy, 4);
        assert_eq!(loop_.locked.list.current_index(), None);
        loop_.locked.windows.list = None;
        assert!(loop_.prepare_batch(LoopEvent::Callback(VersionedCallback {
            version: 0,
            callback: Box::new(move |loop_| {
                let invocations = actions(binding)
                    .into_iter()
                    .map(Invocation::from)
                    .collect::<Vec<_>>();
                assert!(loop_.do_actions(&invocations));
            }),
        })));
        assert!(loop_.process_iteration());
        assert!(!loop_.locked.list.raw);
        assert_eq!(loop_.locked.list.cy, cursor, "{binding}");
        loop_.locked.cancel_wait();
    }
}

#[test]
fn tracking_actions_preserve_global_priority_and_follow_updates() {
    let term = terminal(0, LayoutType::Default);
    let rows = [b"row".as_slice(); 4];
    results(&term, &rows, &[0, 1, 2, 3]);
    let mut loop_ = attach(&term, 5);
    for (binding, track, prompt) in [
        ("untrack-current", TRACK_DISABLED, true),
        ("toggle-track", TRACK_ENABLED, true),
        ("pos(2)+track-current", TRACK_ENABLED, false),
        ("toggle-track-current", TRACK_ENABLED, true),
        ("untrack-current", TRACK_ENABLED, true),
        ("toggle-track", TRACK_DISABLED, true),
        ("toggle-track-current", track_current(1), true),
        ("toggle-track", track_current(1), true),
        ("pos(3)+track-current", track_current(2), false),
        ("toggle-track-current", TRACK_DISABLED, true),
        ("track-current", track_current(2), false),
    ] {
        run(&mut loop_, binding);
        assert_eq!(loop_.locked.tracking.track, track, "{binding}");
        assert_eq!(loop_.requests.contains(&Req::Prompt), prompt, "{binding}");
        assert!(loop_.requests.contains(&Req::Info), "{binding}");
    }
    loop_.locked.unlock();
    results(&term, &rows, &[3, 0, 1, 2]);
    loop_.locked.relock();
    assert_eq!(
        (loop_.locked.list.current_index(), loop_.locked.list.cy),
        (Some(2), 3)
    );
    run(&mut loop_, "untrack-current");
    assert_eq!(loop_.locked.tracking.track, TRACK_DISABLED);
}

#[test]
fn pending_reload_selection_does_not_enable_multi_actions() {
    let term = test_terminal(Options {
        multi: 2,
        id_nth: crate::options::split_nth("1").unwrap(),
        ..Options::default()
    });
    let rows = [b"a old".as_slice(), b"b old"];
    results(&term, &rows, &[0, 1]);
    let mut loop_ = attach(&term, 5);
    run(&mut loop_, "enable-raw+select+reload-sync(printf not-run)");
    assert_eq!(selected(&loop_), [0]);
    assert!(loop_.new_command.take().unwrap().sync);
    loop_.locked.unlock();

    let rows = [b"b new".as_slice(), b"a new"];
    let mut revision = Revision::default();
    revision.bump_major();
    publish_ranked(&term, &rows, &[0], revision, false);
    loop_.locked.relock();
    run(&mut loop_, "change-multi(0)");
    assert!(selected(&loop_).is_empty());
    loop_.locked.unlock();
    term.update_count(rows.len(), true, None);
    publish_ranked(&term, &rows, &[0], revision, true);
    loop_.locked.relock();

    // Go restores a pending selection by identity at the end of reload-sync,
    // even if multi was switched off between the partial and final results.
    run(&mut loop_, "last");
    assert_eq!(loop_.locked.list.current_index(), Some(1));
    for binding in ["deselect", "toggle", "toggle-down", "disable-raw"] {
        run(&mut loop_, binding);
        assert_eq!(selected(&loop_), [1], "{binding}");
        assert!(!loop_.requests.contains(&Req::Info), "{binding}");
    }
    assert_eq!(loop_.locked.list.current_index(), Some(0));
}

#[test]
fn status_serializes_current_and_paged_items_in_order() {
    let term = terminal(3, LayoutType::Default);
    publish(&term, Revision::default(), true, &[b"a", b"b", b"c"]);
    let mut loop_ = attach(&term, 5);
    run(&mut loop_, "last+select+first+select+pos(2)+select");
    loop_.locked.unlock();
    let status = term.dump_status(GetParams {
        offset: 1,
        limit: 2,
    });
    assert!(status.ends_with(concat!(
        r#""current":{"index":1,"text":"b"},"matches":[{"index":1,"text":"b"},{"index":2,"text":"c"}],"#,
        r#""selected":[{"index":0,"text":"a"},{"index":1,"text":"b"}]}"#,
    )), "{status}");
}
