use super::*;
use crate::actions::parse_single_action_list;
use crate::options::parse_options;
use crate::terminal::list::{LineMeasure, ListCache};
use crate::terminal::tests::publish;
use crate::{Chunk, Item, MatchResult, Merger, RankedItem, Revision};
use sif_tui::{WindowType, key, make_border_style};

fn terminal(args: &[&str]) -> Terminal {
    super::super::test_terminal(
        parse_options(
            false,
            &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
        .unwrap(),
    )
}

fn harness(term: &Terminal) -> EventLoop<'_> {
    let inbox = term
        .0
        .channels
        .receivers
        .lock()
        .unwrap()
        .take()
        .unwrap()
        .inbox;
    EventLoop::new(&term.0, inbox, mpsc::sync_channel(1).0)
}

fn invoke(loop_: &mut EventLoop<'_>, action: &str) {
    let actions: Vec<_> = parse_single_action_list(action, false)
        .unwrap()
        .into_iter()
        .map(Invocation::from)
        .collect();
    assert!(loop_.do_actions(&actions), "{action}");
}

fn matched(
    term: &Terminal,
    revision: Revision,
    first: i32,
    rows: &[&[u8]],
    matches: &[u32],
    final_: bool,
) {
    let chunks: crate::chunklist::Chunks = vec![Arc::new(Chunk::new(
        rows.iter()
            .enumerate()
            .map(|(i, row)| Item::new(row, first.wrapping_add(i as i32)))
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
                    ..RankedItem::default()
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

fn selected(state: &State) -> Vec<i32> {
    state
        .list
        .selected
        .ordered()
        .map(|item| item.index())
        .collect()
}

fn list_window(state: &mut State, height: i32, width: i32) {
    state.windows.list = Some(state.renderer.new_window(
        0,
        0,
        width,
        height,
        WindowType::List,
        make_border_style(BorderShape::None, true),
        false,
    ));
}

fn requests(term: &Terminal) -> Events<ReqEvent> {
    assert!(term.0.req_box.peek(Req::Info) || term.0.req_box.peek(Req::Header));
    term.0.req_box.wait(std::mem::take)
}

fn events(loop_: &EventLoop<'_>) -> Vec<EventType> {
    loop_
        .inbox
        .try_iter()
        .map(|event| match event {
            LoopEvent::Internal(event) => event.event_type,
            LoopEvent::Wake => EventType::Invalid,
            _ => panic!("unexpected event"),
        })
        .collect()
}

#[test]
fn raw_match_navigation_and_exit_preserve_only_matching_selections() {
    let term = terminal(&["--layout=reverse", "--multi", "--raw"]);
    let mut loop_ = harness(&term);
    let revision = Revision::default();
    // Deliberately put a distant match first in rank order. When leaving raw
    // mode fzf keeps a matching focus, or chooses the nearest visible match.
    matched(
        &term,
        revision,
        0,
        &[b"miss", b"near", b"other", b"far"],
        &[3, 1],
        true,
    );
    loop_.locked.relock();
    list_window(&mut loop_.locked, 10, 40);
    for (action, focus, is_match, selection, edits) in [
        ("select", 0, false, &[0][..], 1),
        ("down-match+select", 1, true, &[0, 1][..], 1),
        ("down+select", 2, false, &[0, 1, 2][..], 1),
        ("disable-raw", 3, true, &[1][..], 2),
        ("last+enable-raw+disable-raw", 1, true, &[1][..], 0),
    ] {
        let before = loop_.locked.selection.version;
        invoke(&mut loop_, action);
        assert_eq!(loop_.locked.list.current_index(), Some(focus), "{action}");
        assert_eq!(
            loop_.locked.list.is_current_item_match(),
            is_match,
            "{action}"
        );
        assert_eq!(selected(&loop_.locked), selection, "{action}");
        assert_eq!(loop_.locked.selection.version - before, edits, "{action}");
    }
    loop_.locked.unlock();
    matched(&term, revision, 0, &[b"miss"], &[], true);
    assert!(!term.0.state.lock().unwrap().list.is_current_item_match());
}

#[test]
fn selection_actions_redraw_only_on_change_and_keep_insertion_order() {
    let term = terminal(&[
        "--multi=3",
        "--layout=reverse",
        "--bind=multi:put(!)",
        "--bind=a:select,b:deselect,t:toggle",
    ]);
    publish(&term, Revision::default(), true, &[b"a", b"b", b"c", b"d"]);
    let mut loop_ = harness(&term);
    loop_.locked.relock();
    list_window(&mut loop_.locked, 8, 24);
    for (index, binding, want, redraw, version, query) in [
        (1, 't', &[1][..], true, 1, "!"),
        (0, 'a', &[1, 0][..], true, 2, "!!"),
        (1, 'a', &[1, 0][..], false, 2, "!!"),
        (3, 'b', &[1, 0][..], false, 2, "!!"),
        (1, 'b', &[0][..], true, 3, "!!!"),
        (1, 'a', &[0, 1][..], true, 4, "!!!!"),
        (2, 'a', &[0, 1, 2][..], true, 5, "!!!!!"),
        (3, 'a', &[0, 1, 2][..], false, 5, "!!!!!"),
        (0, 'b', &[1, 2][..], true, 6, "!!!!!!"),
    ] {
        loop_.locked.vset(index);
        loop_.requests.clear();
        assert!(loop_.prepare_batch(LoopEvent::Key(key(binding))));
        assert!(loop_.process_iteration());
        let orders: HashSet<_> = loop_
            .locked
            .list
            .selected
            .unordered()
            .map(|(order, _)| order)
            .collect();
        assert_eq!(
            orders.len(),
            want.len(),
            "selection order must not depend on hash iteration"
        );
        assert_eq!(selected(&loop_.locked), want);
        assert_eq!(loop_.requests.contains(&Req::List), redraw);
        assert_eq!(loop_.locked.selection.version, version);
        assert_eq!(loop_.locked.input.text.iter().collect::<String>(), query);
    }
    // Bulk deselection invalidates previews even for a row that was not
    // selected: each visited row is counted until the selection is empty.
    invoke(&mut loop_, "deselect-all");
    assert!(loop_.locked.list.selected.is_empty());
    assert_eq!(loop_.locked.selection.version, 9);
}

#[test]
fn focus_events_distinguish_position_from_identity_across_reload() {
    for id in [false, true] {
        let mut args = vec!["--no-input", "--bind=focus:ignore"];
        if id {
            args.push("--id-nth=1");
        }
        let term = terminal(&args);
        let loop_ = harness(&term);
        let mut rev = Revision::default();
        for (reload, rows, focus, expected) in [
            (false, &[][..], 0, false),
            (false, &[b"A old".as_slice(), b"B old"][..], 0, true),
            (false, &[b"A old".as_slice(), b"B old"][..], 0, false),
            (false, &[b"A old".as_slice(), b"B old"][..], 1, true),
            (true, &[b"B new".as_slice(), b"A new"][..], 0, !id),
            (true, &[b"C new".as_slice(), b"D new"][..], 0, true),
            (false, &[][..], 0, true),
            (true, &[][..], 0, false),
        ] {
            if reload {
                rev.bump_major();
            }
            publish(&term, rev, true, rows);
            let mut locked = LockedState::lock(&term.0, false);
            list_window(&mut locked, 8, 24);
            locked.vset(focus);
            assert_eq!(locked.render_batch(requests(&term)), None);
            assert_eq!(
                events(&loop_),
                if expected {
                    &[EventType::Focus][..]
                } else {
                    &[]
                }
            );
        }
    }
}

#[test]
fn matcher_reads_search_override_without_resuming_the_editable_query() {
    let term = terminal(&["--query=猫é"]);
    let mut loop_ = harness(&term);
    for (action, paused, query) in [
        ("disable-search", true, "猫é"),
        ("search(β)", false, "β"),
        ("search()", false, ""),
        ("enable-search", false, ""),
    ] {
        loop_.locked.relock();
        invoke(&mut loop_, action);
        loop_.locked.unlock();
        let (got_paused, got_query) = term.input();
        assert_eq!(
            (got_paused, got_query.iter().collect::<String>().as_str()),
            (paused, query),
            "{action}"
        );
    }
}

#[test]
fn reader_updates_publish_counts_padded_headers_and_whole_percent_progress() {
    let term = terminal(&["--header-lines=2"]);
    for n in [1, 2, 3] {
        term.update_header((0..n).map(|i| Item::new(b"heading", i)).collect());
        assert_eq!(
            requests(&term).keys().copied().collect::<Vec<_>>(),
            [Req::Header]
        );
        let state = term.0.state.lock().unwrap();
        assert_eq!(state.sections.header.len(), n.max(2) as usize);
        assert_eq!(
            state.sections.header[n as usize - 1].as_bytes(false),
            b"heading".as_slice()
        );
        if n == 1 {
            assert!(state.sections.header[1].as_bytes(false).is_empty());
        }
    }
    for (progress, percent, redraw) in [(0.25, 25, true), (0.257, 25, false), (0.625, 62, true)] {
        term.update_progress(progress);
        assert_eq!(term.0.req_box.peek(Req::Info), redraw);
        assert_eq!(term.0.state.lock().unwrap().info.progress, percent);
        if redraw {
            requests(&term);
        }
    }
    for (sync, binding) in [
        (false, None),
        (true, None),
        (true, Some("--bind=load:ignore")),
        (true, Some("--bind=focus:ignore")),
    ] {
        let mut args = Vec::new();
        if sync {
            args.push("--sync");
        }
        args.extend(binding);
        let term = terminal(&args);
        let loop_ = harness(&term);
        // An already active terminal must not activate again on read-fin.
        term.0.state.lock().unwrap().suppress = sync;
        for (count, done, activate, load) in [
            (2, false, false, false),
            (
                3,
                true,
                sync && binding.is_none(),
                binding == Some("--bind=load:ignore"),
            ),
            (3, true, sync && binding.is_none(), false),
        ] {
            term.update_count(count, done, None);
            assert_eq!(term.0.channels.lifecycle.lock().unwrap().reading, !done);
            let reqs = requests(&term);
            assert!(reqs.contains_key(&Req::Info));
            assert_eq!(reqs.contains_key(&Req::Activate), activate);
            {
                let state = term.0.state.lock().unwrap();
                assert_eq!((state.info.count, state.info.reading), (count, !done));
            }
            publish(
                &term,
                Revision::default(),
                done,
                &[b"one", b"two", b"three"],
            );
            assert_eq!(
                events(&loop_),
                if load { &[EventType::Load][..] } else { &[] }
            );
            requests(&term);
        }
    }
}

#[test]
fn changing_section_height_reflows_the_list_but_replacing_text_only_redraws_the_section() {
    let term = terminal(&["--no-input"]);
    let mut loop_ = harness(&term);
    loop_.locked.relock();
    loop_.locked.term_size.lines = 12;
    loop_.locked.term_size.columns = 30;
    for (action, section, rows, reflow) in [
        ("change-header(first\nsecond\n)", Req::Header, 2, true),
        ("change-header(red\nblue)", Req::Header, 2, false),
        ("change-header()", Req::Header, 0, true),
        ("change-footer(one)", Req::Footer, 1, true),
        ("change-footer(two\n)", Req::Footer, 1, false),
        ("change-footer()", Req::Footer, 0, true),
    ] {
        loop_.requests.clear();
        invoke(&mut loop_, action);
        let content = if section == Req::Header {
            &loop_.locked.sections.header0
        } else {
            &loop_.locked.sections.footer
        };
        assert_eq!(content.len(), rows);
        assert_eq!(loop_.requests.contains(&Req::List), reflow, "{action}");
        if !reflow {
            assert_eq!(loop_.requests, [section]);
        }
    }
}

#[test]
fn physical_rows_keep_hard_breaks_and_reserve_space_for_continuation_signs() {
    // Go Chars.Lines keeps the trailing LF on the row preceding a hard break,
    // includes an empty final row after LF, and reports partial measurement.
    for (wrap, multi_line, wrap_word, text, limit, want, overflow) in [
        (false, false, false, "aa\nbb", 0, &["aa\nbb"][..], false),
        (false, true, false, "aa\nbb", 0, &["aa\n"][..], true),
        (false, true, false, "aa\nbb", 1, &["aa\n"][..], true),
        (false, true, false, "aa\nbb", 2, &["aa\n", "bb"][..], false),
        (false, true, false, "aa\nbb", 3, &["aa\n", "bb"][..], false),
        (false, true, false, "aa\n", 3, &["aa\n", ""][..], false),
        (false, true, false, "aa", 0, &[][..], true),
        (false, true, false, "", 0, &[][..], true),
        (true, false, false, "abcd\n", 3, &["abcd\n"][..], false),
        (true, true, false, "abcd\n", 3, &["abcd\n", ""][..], false),
        (
            true,
            true,
            false,
            "abcdefgh\nxyz",
            3,
            &["abcd", "efg", "h\n"][..],
            true,
        ),
        (
            true,
            true,
            false,
            "abcdefgh\nxyz",
            4,
            &["abcd", "efg", "h\n", "xyz"][..],
            false,
        ),
        (
            true,
            true,
            true,
            "ab cd ef\nxy zt",
            8,
            &["ab ", "cd ", "ef\n", "xy ", "zt"][..],
            false,
        ),
        (true, true, true, "", 2, &[""][..], false),
    ] {
        let term = terminal(&[
            "--no-input",
            "--no-scrollbar",
            "--pointer=",
            "--marker=",
            "--wrap-sign=>",
        ]);
        let mut state = term.0.state.lock().unwrap();
        list_window(&mut state, 8, 4);
        state.decorations.wrap = wrap;
        state.decorations.multi_line = multi_line;
        state.decorations.wrap_word = wrap_word;
        let chars: Vec<_> = text.chars().collect();
        let mut rows = Vec::new();
        let count = state.line_measure().visit_lines(&chars, limit, |range| {
            rows.push(chars[range].iter().collect::<String>());
        });
        assert_eq!(rows, want, "{text:?} (limit {limit})");
        assert_eq!(count, (want.len(), overflow));
    }
}

#[test]
fn item_height_limits_distinguish_clipping_from_an_exact_fit() {
    let term = terminal(&[
        "--no-input",
        "--no-scrollbar",
        "--pointer=",
        "--marker=",
        "--wrap",
        "--wrap-sign=>",
    ]);
    publish(&term, Revision::default(), true, &[b"abcd\nefghi"]);
    let mut state = term.0.state.lock().unwrap();
    list_window(&mut state, 8, 4);
    let measure = state.line_measure();
    for (wrap, multi_line, gap, limits) in [
        (
            false,
            false,
            1,
            &[(1, 2, true), (2, 2, false), (3, 2, false)][..],
        ),
        (
            false,
            true,
            0,
            &[(1, 1, true), (3, 2, false), (2, 2, false), (1, 1, true)][..],
        ),
        (
            true,
            true,
            0,
            &[(1, 1, true), (2, 2, true), (3, 3, false), (5, 3, false)][..],
        ),
        // The gap contributes even when the physical rows fit. A successful
        // row measurement can subsequently be reused at an equal/larger cap.
        (
            true,
            true,
            1,
            &[(3, 4, true), (3, 4, false), (4, 4, false), (2, 3, true)][..],
        ),
    ] {
        let mut cache = ListCache::default();
        for &(limit, rows, overflow) in limits {
            assert_eq!(
                cache.num_item_lines(
                    state.list.merger.get(0).unwrap(),
                    limit,
                    LineMeasure {
                        wrap,
                        multi_line,
                        gap,
                        ..measure
                    }
                ),
                (rows, overflow),
                "{wrap} {multi_line} {gap} {limit}"
            );
        }
    }
}

#[test]
fn wrap_width_and_scrollbar_follow_window_edges_and_visible_row_heights() {
    for (option, reserved) in [
        ("", 0),
        ("--scrollbar=|", 1),
        ("--list-border=right", 1),
        ("--border=right", 1),
        ("--preview=echo", 1),
    ] {
        let mut args = vec![
            "--no-input",
            "--no-scrollbar",
            "--pointer=>",
            "--marker=#",
            "--wrap",
        ];
        if !option.is_empty() {
            args.push(option);
        }
        let term = terminal(&args);
        let mut loop_ = harness(&term);
        loop_.locked.relock();
        loop_.locked.term_size.lines = 14;
        loop_.locked.term_size.columns = 60;
        loop_.update_layout();
        list_window(&mut loop_.locked, 10, 8);
        assert_eq!(loop_.locked.wrap_cols(), 6 - reserved, "{option}");
        list_window(&mut loop_.locked, 10, 1);
        assert_eq!(loop_.locked.wrap_cols(), 1, "{option}");
    }
    for (args, rows) in [
        (
            &["--read0"][..],
            &[
                b"1".as_slice(),
                b"2",
                b"3",
                b"4",
                b"5",
                b"6\nx\nx",
                b"7\nx\nx",
                b"8\nx\nx",
                b"9\nx\nx\nx",
            ][..],
        ),
        (
            &["--wrap", "--wrap-sign=>"][..],
            &[
                b"1".as_slice(),
                b"2",
                b"3",
                b"4",
                b"5",
                b"abcdefghijklmnop",
                b"abcdefghijklmnop",
                b"abcdefghijklmnop",
                b"abcdefghijklmnopqrstuvw",
            ][..],
        ),
    ] {
        let mut options = vec![
            "--no-input",
            "--layout=reverse",
            "--pointer=",
            "--marker=",
            "--no-scrollbar",
        ];
        options.extend(args);
        let term = terminal(&options);
        publish(&term, Revision::default(), true, rows);
        let mut loop_ = harness(&term);
        loop_.locked.relock();
        list_window(&mut loop_.locked, 4, 8);
        assert_eq!(loop_.locked.max_items(), 4);
        for (offset, avg, bar) in [(0, 1, (1, 0)), (5, 2, (1, 2))] {
            loop_.locked.list.offset = offset;
            assert_eq!(loop_.locked.avg_num_lines(), avg);
            assert_eq!(loop_.locked.get_scrollbar(), bar);
        }
        invoke(
            &mut loop_,
            if args.contains(&"--read0") {
                "toggle-multi-line"
            } else {
                "toggle-wrap"
            },
        );
        loop_.locked.decorations.gap = 1;
        assert_eq!(loop_.locked.wrap_cols(), 0);
        assert_eq!(
            loop_.locked.avg_num_lines(),
            1,
            "do not estimate single-line lists from the gap"
        );
        assert_eq!(loop_.locked.get_scrollbar(), (1, 3));
    }
    // Reload can reuse an index for a different record; row heights must not
    // carry over to the next revision even when the new window is the same.
    let term = terminal(&["--no-input", "--read0"]);
    let mut rev = Revision::default();
    for (rows, expected) in [
        (&[b"x\ny\nz".as_slice()][..], 3),
        (&[b"x".as_slice()][..], 1),
        (&[][..], 1),
    ] {
        publish(&term, rev, true, rows);
        let mut state = term.0.state.lock().unwrap();
        list_window(&mut state, 4, 20);
        assert_eq!(state.avg_num_lines(), expected);
        rev.bump_major();
    }
}

#[test]
fn wrapped_scrollbar_can_sample_near_the_end_of_a_billion_rows() {
    use crate::chunklist::CHUNK_SIZE;

    let term = terminal(&["--no-input", "--read0"]);
    let total = (1 << 30) + CHUNK_SIZE;
    let tail = total - CHUNK_SIZE;
    let chunk = |first: usize| {
        Arc::new(Chunk::new(
            (first..first + CHUNK_SIZE)
                .map(|i| Item::new(b"line 1\nline 2\nline 3", i as i32))
                .collect(),
        ))
    };
    // Reuse storage for unseen rows. The records in the sampled tail chunk
    // have their real indexes, and the merger has the full logical length.
    let mut chunks = vec![chunk(0); tail / CHUNK_SIZE];
    chunks.push(chunk(tail));
    let merger = Arc::new(Merger::pass(chunks.into(), false, Revision::default(), 0));
    term.update_list(
        MatchResult {
            merger: Some(Arc::clone(&merger)),
            pass_merger: Some(merger),
            ..MatchResult::default()
        },
        None,
    );
    let mut state = term.0.state.lock().unwrap();
    list_window(&mut state, 4, 20);
    state.list.offset = total as i32 - 4;
    assert_eq!(state.avg_num_lines(), 3);
    assert_eq!(state.get_scrollbar(), (1, 3));
}

#[test]
fn tracking_updates_keep_the_item_and_its_screen_row_when_possible() {
    let rows = &[b"a".as_slice(), b"b", b"c", b"d", b"e", b"f", b"g"];
    for (track, reload, cy, offset, matches, expected) in [
        ("toggle-track", false, 3, 2, &[1, 2, 3, 0][..], (2, 1)),
        ("ignore", false, 3, 2, &[1, 2, 3, 0][..], (3, 2)),
        ("toggle-track", true, 3, 2, &[1, 2, 3, 0][..], (3, 2)),
        ("track-current", false, 6, 5, &[0, 1, 2, 3, 4][..], (1, 0)),
        ("toggle-track", false, 6, 5, &[0, 1, 2, 3, 4][..], (3, 5)),
        ("toggle-track", false, 5, 4, &[0, 1, 2, 3, 4][..], (4, 4)),
        ("toggle-track", false, 2, 1, &[0, 1, 3, 4, 5][..], (2, 1)),
    ] {
        let term = terminal(&["--no-input"]);
        let mut loop_ = harness(&term);
        let mut rev = Revision::default();
        publish(&term, rev, true, rows);
        loop_.locked.relock();
        list_window(&mut loop_.locked, 3, 24);
        loop_.locked.list.cy = cy;
        loop_.locked.list.offset = offset;
        invoke(&mut loop_, track);
        loop_.locked.unlock();
        if reload {
            rev.bump_major();
        }
        matched(&term, rev, 0, rows, matches, true);
        let state = term.0.state.lock().unwrap();
        assert_eq!(
            (state.list.cy, state.list.offset),
            expected,
            "{track} {cy} {matches:?}"
        );
        if track == "track-current" {
            assert!(state.tracking.track.disabled());
        }
    }
    for (first, old, cy, offset, expected) in [
        (0, 3, 2, 1, (2, 1)),
        (3, 0, 2, 1, (3, 4)),
        (1, 0, 2, 1, (3, 2)),
        (2, 0, 2, 1, (3, 3)),
        (-1, 0, 1, 0, (0, -1)),
    ] {
        // `--tac --track` locates a record relative to the start of the
        // tail snapshot, then reverses the row number for display.
        let term = terminal(&["--no-input", "--tac", "--track"]);
        let mut rev = Revision::default();
        for start in [old, first] {
            let chunks = vec![Arc::new(Chunk::new(
                (start..start + 4).map(|i| Item::new(b"row", i)).collect(),
            ))]
            .into();
            let merger = Arc::new(Merger::pass(chunks, true, rev, 0));
            term.update_list(
                MatchResult {
                    merger: Some(Arc::clone(&merger)),
                    pass_merger: Some(merger),
                    ..MatchResult::default()
                },
                None,
            );
            if rev == Revision::default() {
                let mut state = term.0.state.lock().unwrap();
                state.list.cy = cy;
                state.list.offset = offset;
            }
            rev.bump_minor();
        }
        let state = term.0.state.lock().unwrap();
        assert_eq!(
            (state.list.cy, state.list.offset),
            expected,
            "{first} {old}"
        );
    }
}

#[test]
fn tail_updates_keep_only_selections_inside_the_wrapping_index_interval() {
    let term = terminal(&["--multi"]);
    let mut loop_ = harness(&term);
    let mut rev = Revision::default();
    let first = i32::MAX - 3;
    let rows = &[b"a".as_slice(), b"b", b"c", b"d", b"e", b"f"];
    matched(&term, rev, first, rows, &[0, 1, 2, 3, 4, 5], true);
    loop_.locked.relock();
    invoke(&mut loop_, "select-all");
    assert_eq!(
        selected(&loop_.locked),
        (0..6)
            .map(|pos| first.wrapping_add(pos))
            .collect::<Vec<_>>()
    );
    loop_.locked.unlock();
    let version = term.0.state.lock().unwrap().selection.version;
    rev.bump_minor();
    matched(&term, rev, first + 1, &rows[..4], &[0, 1, 2, 3], true);
    let state = term.0.state.lock().unwrap();
    assert_eq!(selected(&state), [first + 1, first + 2, i32::MAX, i32::MIN]);
    assert_eq!(state.selection.version, version + 1);
}

#[test]
fn reload_selection_restoration_waits_for_a_complete_read_and_requires_ids() {
    for (id, sync, keep) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let mut args = vec!["--multi", "--no-input"];
        if id {
            args.push("--id-nth=1");
        }
        let term = terminal(&args);
        let mut loop_ = harness(&term);
        let mut rev = Revision::default();
        publish(&term, rev, true, &[b"A old", b"B old", b"C old"]);
        loop_.locked.relock();
        list_window(&mut loop_.locked, 8, 20);
        invoke(&mut loop_, "pos(2)+select+first+select");
        invoke(
            &mut loop_,
            if sync {
                "reload-sync(true)"
            } else {
                "reload(true)"
            },
        );
        loop_.locked.unlock();
        rev.bump_major();
        publish(&term, rev, false, &[b"B partial"]);
        assert!(selected(&term.0.state.lock().unwrap()).is_empty());
        term.update_count(3, true, None);
        publish(&term, rev, true, &[b"C new", b"A new", b"B new"]);
        assert_eq!(
            selected(&term.0.state.lock().unwrap()),
            if keep { &[2, 1][..] } else { &[] }
        );
    }
}

#[test]
fn changed_display_fields_drop_selections_only_once_the_new_results_arrive() {
    let term = terminal(&["--multi", "--with-nth=1"]);
    let mut loop_ = harness(&term);
    let mut rev = Revision::default();
    let rows = &[b"a".as_slice(), b"b", b"c"];
    matched(&term, rev, 0, rows, &[0, 1, 2], true);
    loop_.locked.relock();
    list_window(&mut loop_.locked, 8, 20);
    invoke(&mut loop_, "select-all+change-with-nth(2)");
    loop_.locked.unlock();
    term.with_rendering_paused(Some(rev), || ());
    for (advance, matches, expected) in [
        (false, &[0, 2][..], &[0, 1, 2][..]),
        (true, &[0, 2][..], &[0, 2][..]),
        (true, &[0][..], &[0, 2][..]),
    ] {
        if advance {
            rev.bump_minor();
        }
        matched(&term, rev, 0, rows, matches, true);
        assert_eq!(selected(&term.0.state.lock().unwrap()), expected);
    }
}

#[test]
fn sync_empty_results_activate_only_when_focus_cannot_fire() {
    for (args, suppress, activate) in [
        (&["--bind=focus:ignore"][..], true, true),
        (&["--bind=focus:ignore"][..], false, false),
        (&["--bind=focus:ignore,result:ignore"][..], true, false),
        (&["--bind=focus:ignore,load:ignore"][..], true, false),
        (&[][..], true, false),
    ] {
        let mut opts = vec!["--sync"];
        opts.extend(args);
        let term = terminal(&opts);
        term.update_count(0, true, None);
        requests(&term);
        term.0.state.lock().unwrap().suppress = suppress;
        publish(&term, Revision::default(), true, &[]);
        assert_eq!(
            requests(&term).contains_key(&Req::Activate),
            activate,
            "{args:?}"
        );
    }
}

#[test]
fn reload_tracking_looks_for_an_id_eagerly_or_after_read_fin() {
    for (sync, found) in [(true, true), (true, false), (false, true), (false, false)] {
        let term = terminal(&["--id-nth=1", "--no-input", "--layout=reverse"]);
        let mut loop_ = harness(&term);
        let mut rev = Revision::default();
        term.update_count(3, true, None);
        publish(&term, rev, true, &[b"A old", b"B old", b"C old"]);
        requests(&term);
        loop_.locked.relock();
        list_window(&mut loop_.locked, 8, 20);
        invoke(
            &mut loop_,
            if sync {
                "last+track-current+reload-sync(true)"
            } else {
                "last+track-current+reload(true)"
            },
        );
        loop_.locked.unlock();
        rev.bump_major();
        let head: &[u8] = if found { b"C new" } else { b"D new" };
        for (done, blocked, cy, prompt) in [
            (
                false,
                sync || !found,
                if sync || !found { 2 } else { 0 },
                !sync && found,
            ),
            (true, false, if found { 0 } else { 1 }, sync || !found),
            (true, false, if found { 0 } else { 1 }, false),
        ] {
            if done {
                term.update_count(2, true, None);
            }
            publish(&term, rev, done, &[head, b"E new"]);
            let reqs = requests(&term);
            let state = term.0.state.lock().unwrap();
            assert_eq!(
                (state.tracking.blocked, state.list.cy),
                (blocked, cy),
                "sync {sync}, found {found}, done {done}"
            );
            assert_eq!(reqs.contains_key(&Req::List), !blocked);
            assert_eq!(reqs.contains_key(&Req::Prompt), prompt);
            if !blocked {
                assert!(state.tracking.key.is_empty() && state.tracking.key_cache.is_empty());
                if found {
                    assert_eq!(state.tracking.track.index, Some(0));
                }
            }
        }
    }
}

#[test]
fn wait_holds_completed_lists_and_sync_reloads_but_allows_streaming_and_replays_motion() {
    let _clock = WaitClock::fixed(Duration::ZERO);
    for (reading, sync, hold) in [
        (false, false, true),
        (true, false, false),
        (true, true, true),
    ] {
        let term = terminal(&["--no-input", "--layout=reverse"]);
        let mut loop_ = harness(&term);
        let rev = Revision::default();
        term.update_count(4, !reading, None);
        publish(&term, rev, true, &[b"a", b"b", b"c", b"d"]);
        requests(&term);
        loop_.locked.relock();
        list_window(&mut loop_.locked, 8, 20);
        loop_.locked.info.reading_sync = sync;
        loop_.locked.wait.searching = true;
        invoke(&mut loop_, "last+wait+first");
        loop_.locked.unlock();
        publish(&term, rev, false, &[b"a", b"b"]);
        let reqs = requests(&term);
        assert_eq!(reqs.contains_key(&Req::List), !hold);
        assert!(!reqs.contains_key(&Req::Prompt));
        assert_eq!(
            term.0.state.lock().unwrap().list.cy,
            if hold { 3 } else { 1 }
        );
        publish(&term, rev, true, &[b"a", b"b"]);
        let reqs = requests(&term);
        assert!(reqs.contains_key(&Req::Prompt));
        assert!(!reqs.contains_key(&Req::List));
        assert!(matches!(loop_.inbox.try_recv(), Ok(LoopEvent::Wake)));
        loop_.locked.relock();
        assert!(loop_.prepare_batch(LoopEvent::Wake));
        assert!(loop_.process_iteration());
        assert_eq!(loop_.locked.list.current_index(), Some(0));
        assert!(loop_.locked.wait.pending.is_empty());
        loop_.finish_iteration();
        assert!(term.0.req_box.peek(Req::List));
    }
}

#[derive(Clone, Default)]
struct CursorOutput(Arc<Mutex<Vec<u8>>>);

impl io::Write for CursorOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl CursorOutput {
    fn shown(&self) -> bool {
        std::mem::take(&mut *self.0.lock().unwrap())
            .windows(6)
            .any(|w| w == b"\x1b[?25h")
    }
}

thread_local! {
    static WAIT_ELAPSED: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

pub(in crate::terminal) fn wait_elapsed_override() -> Option<Duration> {
    WAIT_ELAPSED.get()
}

struct WaitClock;

impl WaitClock {
    fn fixed(elapsed: Duration) -> Self {
        assert!(WAIT_ELAPSED.replace(Some(elapsed)).is_none());
        Self
    }
}

impl Drop for WaitClock {
    fn drop(&mut self) {
        WAIT_ELAPSED.set(None);
    }
}

#[test]
fn wait_feedback_and_tracking_do_not_reveal_a_hidden_cursor_early() {
    use crate::constants::PROGRESS_MIN_DURATION;
    use crate::proxy::NativePaneEnv;
    use crate::terminal::CoordinatorEvents;
    use sif_util::Executor;

    #[derive(Debug)]
    enum Release {
        None,
        CancelWait,
        FinishTracking,
    }
    use Release::*;

    // Drive render and release with a controlled elapsed time, including the
    // exact debounce boundary. The terminal still emits real cursor escapes.
    let fresh = PROGRESS_MIN_DURATION - Duration::from_nanos(1);
    let aged = PROGRESS_MIN_DURATION + Duration::from_nanos(1);
    for (inputless, waiting, elapsed, tracking, release, before, after) in [
        (false, false, aged, false, None, true, true),
        (false, true, fresh, false, None, true, true),
        (false, true, PROGRESS_MIN_DURATION, false, None, true, true),
        (false, true, aged, false, None, false, false),
        (false, true, aged, false, CancelWait, false, true),
        (false, true, aged, true, CancelWait, false, false),
        (true, true, aged, false, CancelWait, false, false),
        (false, false, aged, true, FinishTracking, false, true),
        (false, true, fresh, true, FinishTracking, false, true),
        (false, true, aged, true, FinishTracking, false, false),
        (true, false, aged, true, FinishTracking, false, false),
    ] {
        let _clock = WaitClock::fixed(elapsed);
        let mut opts = crate::options::Options {
            inputless,
            ..crate::options::Options::default()
        };
        crate::options::post_process_options(&mut opts);
        let output = CursorOutput::default();
        let term = Terminal::with_tty(
            &opts,
            Arc::new(CoordinatorEvents::new()),
            Arc::new(Executor::new("sh -c")),
            crate::options::Printer::discard(),
            &NativePaneEnv::default(),
            std::fs::File::open("/dev/null").unwrap(),
            Some(Box::new(output.clone())),
        )
        .unwrap();
        let mut loop_ = harness(&term);
        loop_.locked.relock();
        loop_.locked.term_size.lines = 12;
        loop_.locked.term_size.columns = 24;
        loop_.update_layout();
        output.shown();
        loop_.locked.suppress = false;
        if waiting {
            invoke(&mut loop_, "wait+put(later)");
            loop_.locked.previews[PaneId::Primary].refresh_on_wait = true;
        }
        if !waiting {
            // Finishing a wait leaves its timestamp behind; it must not
            // trigger feedback on subsequent frames.
            loop_.locked.wait.blocked_at = Some(Instant::now());
        }
        loop_.locked.tracking.blocked = tracking;
        if tracking {
            loop_.locked.renderer.hide_cursor();
        }
        loop_.locked.renderer.pass_through(b"frame");
        loop_.locked.render_batch(Events::new());
        assert_eq!(
            output.shown(),
            before,
            "initial frame: {inputless}/{waiting}/{elapsed:?}/{tracking}/{release:?}"
        );
        match release {
            CancelWait => {
                invoke(&mut loop_, "cancel");
                assert!(!loop_.locked.wait.blocked);
                assert!(loop_.locked.wait.pending.is_empty());
                assert!(!loop_.locked.previews[PaneId::Primary].refresh_on_wait);
            }
            FinishTracking => loop_.locked.unblock_track(),
            None => {}
        }
        // Flush without another prompt render so a cursor shown by mistake
        // at release is observable even if the other hold would hide it again.
        loop_.locked.renderer.pass_through(b"release");
        loop_.locked.renderer.refresh_windows(&[]);
        assert_eq!(
            output.shown(),
            after,
            "release frame: {inputless}/{waiting}/{elapsed:?}/{tracking}/{release:?}"
        );
    }
}

#[test]
fn consecutive_sync_reloads_preserve_pending_ids_but_do_not_save_single_mode_selections() {
    for disable_multi in [false, true] {
        let term = terminal(&["--id-nth=1", "--multi", "--with-nth=1"]);
        let mut loop_ = harness(&term);
        let mut rev = Revision::default();
        publish(&term, rev, true, &[b"A old", b"B old"]);
        loop_.locked.relock();
        list_window(&mut loop_.locked, 8, 20);
        invoke(&mut loop_, "last+select+reload-sync(true)");
        loop_.locked.unlock();
        for _ in 0..2 {
            rev.bump_major();
            publish(&term, rev, false, &[b"A partial"]);
            loop_.locked.relock();
            assert!(selected(&loop_.locked).is_empty());
            if disable_multi {
                invoke(&mut loop_, "change-multi(0)");
            }
            invoke(&mut loop_, "reload-sync(true)");
            loop_.locked.unlock();
        }
        // The saved selection is restored even if multi was disabled while
        // the reload was pending (it was enabled when the ID was saved).
        term.update_count(2, true, None);
        publish(&term, rev, true, &[b"B new", b"A new"]);
        assert_eq!(selected(&term.0.state.lock().unwrap()), [0]);

        // Changing display fields filters the selection only in multi mode.
        term.with_rendering_paused(Some(rev), || ());
        rev.bump_minor();
        matched(&term, rev, 0, &[b"B x", b"A y"], &[1], true);
        assert_eq!(
            selected(&term.0.state.lock().unwrap()),
            if disable_multi { &[0][..] } else { &[] }
        );

        // A new reload must not save that residual selection in single mode.
        loop_.locked.relock();
        invoke(&mut loop_, "reload-sync(true)");
        loop_.locked.unlock();
        rev.bump_major();
        term.update_count(2, true, None);
        publish(&term, rev, true, &[b"B newest", b"A newest"]);
        assert!(selected(&term.0.state.lock().unwrap()).is_empty());
    }
}

#[test]
fn result_bindings_run_before_the_list_redraw_and_cardinality_requires_completion() {
    let term = terminal(&["--bind=result:ignore,result-final:ignore,zero:ignore,one:ignore"]);
    let loop_ = harness(&term);
    for (reading, final_, rows, expected) in [
        (true, true, &[][..], &[EventType::Result][..]),
        (false, false, &[][..], &[EventType::Result][..]),
        (
            false,
            true,
            &[][..],
            &[EventType::Zero, EventType::Result, EventType::ResultFinal][..],
        ),
        (
            false,
            true,
            &[b"one".as_slice()][..],
            &[EventType::One, EventType::Result, EventType::ResultFinal][..],
        ),
        (
            false,
            true,
            &[b"one".as_slice(), b"two"][..],
            &[EventType::Result, EventType::ResultFinal][..],
        ),
    ] {
        term.update_count(rows.len(), !reading, None);
        publish(&term, Revision::default(), final_, rows);
        assert_eq!(events(&loop_), expected);
        let reqs = requests(&term);
        assert!(!reqs.contains_key(&Req::List));
        assert!(!reqs.contains_key(&Req::Prompt));
    }
}

#[test]
fn tracking_stops_when_a_compatible_empty_snapshot_has_no_target() {
    let term = terminal(&["--no-input"]);
    let mut loop_ = harness(&term);
    let rev = Revision::default();
    publish(&term, rev, true, &[b"a", b"b", b"c"]);
    loop_.locked.relock();
    list_window(&mut loop_.locked, 8, 20);
    invoke(&mut loop_, "last+track-current");
    loop_.locked.unlock();
    let mut empty = Merger::empty(rev);
    empty.final_ = true;
    let empty = Arc::new(empty);
    term.update_list(
        MatchResult {
            merger: Some(Arc::clone(&empty)),
            pass_merger: Some(empty),
            ..MatchResult::default()
        },
        None,
    );
    let state = term.0.state.lock().unwrap();
    assert_eq!(state.list.current_index(), None);
    assert_eq!(state.list.offset, 0);
    assert!(state.tracking.track.disabled());
}
