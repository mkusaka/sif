use super::*;
use crate::Revision;
use crate::terminal::tests::publish;

#[test]
fn header_change_keeps_target_across_older_result() {
    let words = [
        "src/main/java/com/example/service/UserService.java",
        "src/test/java/com/example/service/UserServiceTest.java",
        "docs/api/reference/endpoints.md",
        "lib/internal/utils/string_helper.go",
        "pkg/server/http/handler/auth.go",
        "build/output/release/app.exe",
        "config/production/database.yml",
        "scripts/deploy/kubernetes/setup.sh",
        "vendor/github.com/junegunn/fzf/src/core.go",
        "node_modules/.cache/babel/transform.js",
    ];
    let chunks: crate::chunklist::Chunks = vec![Arc::new(Chunk::new(
        (0..crate::chunklist::CHUNK_SIZE)
            .map(|i| Item::new(words[i % words.len()].as_bytes(), i as i32))
            .collect(),
    ))]
    .into();
    let term = super::super::test_terminal(Options {
        header_lines: 1,
        ..Options::default()
    });
    term.0.state.lock().unwrap().selection.target_index = Some(1);
    // The excluded first row is restored just before it becomes a header.
    // The second item should stay focused after the header change.
    for n in [0, 1] {
        let merger = Arc::new(Merger::pass(
            Arc::clone(&chunks),
            false,
            Revision::default(),
            n,
        ));
        term.update_list(
            MatchResult {
                merger: Some(Arc::clone(&merger)),
                pass_merger: Some(merger),
                header_lines: n,
                ..MatchResult::default()
            },
            None,
        );
    }
    let state = term.0.state.lock().unwrap();
    assert_eq!(state.list.current_index(), Some(1));
    assert_eq!(state.selection.target_index, None);
}

#[test]
fn selection_order() {
    const COUNT: usize = 4096;
    let term = super::super::test_terminal(Options {
        multi: COUNT as i32,
        ..Options::default()
    });
    let mut state = term.0.state.lock().unwrap();
    let chunks: crate::chunklist::Chunks = (0..COUNT)
        .step_by(crate::chunklist::CHUNK_SIZE)
        .map(|start| {
            Arc::new(Chunk::new(
                (start..start + crate::chunklist::CHUNK_SIZE)
                    .map(|i| Item::new(b"", (COUNT - i - 1) as i32))
                    .collect(),
            ))
        })
        .collect();
    let merger = Merger::pass(chunks, false, Revision::default(), 0);
    for item in merger.iter() {
        state.select_item(OwnedItemRef::new(&merger, item));
    }
    let first = merger.get(0).unwrap();
    state.deselect_item(first.index());
    state.select_item(OwnedItemRef::new(&merger, first));
    let selected: Vec<_> = state.list.selected.ordered().collect();
    assert_eq!(selected.len(), COUNT);
    for (i, selected) in selected.into_iter().enumerate() {
        let expected = merger.get((i + 1) % COUNT).unwrap();
        assert!(
            std::ptr::eq(selected.item, expected.item),
            "selection {i}: got {}, want {}",
            selected.index(),
            expected.index()
        );
    }
}

#[test]
fn vertical_motion_reports_when_it_reaches_the_requested_item() {
    let term = super::super::test_terminal(Options {
        layout: crate::options::LayoutType::Reverse,
        cycle: true,
        ..Options::default()
    });
    publish(&term, Revision::default(), true, &[b"a", b"b", b"c"]);
    let mut state = term.0.state.lock().unwrap();
    assert!(state.vset(1));
    assert_eq!(state.list.current_index(), Some(1));
    assert!(!state.vset(99));
    assert_eq!(state.list.current_index(), Some(2));
    assert!(
        !state.vmove(-1, false),
        "do not cycle when the caller disallows it"
    );
    assert_eq!(state.list.current_index(), Some(2));
    assert!(
        state.vmove(-1, true),
        "down from the bottom cycles to the top"
    );
    assert_eq!(state.list.current_index(), Some(0));
    assert!(
        state.vmove(-1, true),
        "down moves towards later results in reverse layout"
    );
    assert_eq!(state.list.current_index(), Some(1));
    state.decorations.cycle = false;
    assert!(state.vmove(-1, true));
    assert!(
        !state.vmove(-1, true),
        "allowing cycle cannot override --no-cycle"
    );
    assert_eq!(state.list.current_index(), Some(2));
}

#[test]
fn load_waits_for_the_complete_snapshot() {
    let opts = crate::options::parse_options(false, &["--bind=load:select-all".into()]).unwrap();
    let term = super::super::test_terminal(opts);
    let revision = Revision::default();
    term.update_count(3, true, None);
    publish(&term, revision, false, &[b"one", b"two"]);
    {
        let state = term.0.state.lock().unwrap();
        assert!(state.search.trigger_load);
        assert!(!state.search.pending_req_list);
    }
    publish(&term, revision, true, &[b"one", b"two", b"three"]);
    let state = term.0.state.lock().unwrap();
    assert!(!state.search.trigger_load);
    assert!(state.search.pending_req_list);
    assert_eq!(state.list.merger.len(), 3);
}

#[test]
fn completed_result_bindings_ignore_partial_snapshots_after_read_fin() {
    for (binding, rows) in [("zero", &[][..]), ("one", &[b"one".as_slice()][..])] {
        for binding in [binding, "result-final"] {
            let opts = crate::options::parse_options(
                false,
                &[format!("--bind={binding}:preview(echo complete)")],
            )
            .unwrap();
            let term = super::super::test_terminal(opts);
            term.update_count(2, true, None);
            publish(&term, Revision::default(), false, rows);
            assert!(!term.0.state.lock().unwrap().search.pending_req_list);
            publish(&term, Revision::default(), true, rows);
            assert!(term.0.state.lock().unwrap().search.pending_req_list);
        }
    }
}

#[test]
fn wait_keeps_pending_actions_until_the_final_result() {
    use crate::actions::{Action, ActionType};

    let term = super::super::test_terminal(Options::default());
    {
        let mut state = term.0.state.lock().unwrap();
        state.info.reading_sync = true;
        block_wait(&term.0, &mut state, &[Action::new(ActionType::Down).into()]);
        assert!(state.list_held());
    }
    publish(&term, Revision::default(), false, &[b"one"]);
    {
        let state = term.0.state.lock().unwrap();
        assert!(state.wait.blocked && state.wait.searching);
        assert_eq!(state.wait.pending.len(), 1);
        assert!(!state.search.pending_req_list);
    }
    publish(&term, Revision::default(), true, &[b"one", b"two"]);
    let state = term.0.state.lock().unwrap();
    assert!(!state.wait.blocked && !state.wait.searching);
    assert_eq!(state.wait.pending.len(), 1);
    assert_eq!(state.wait.pending[0].action.t, ActionType::Down);
    assert!(state.search.pending_req_list);
    assert!(state.wait.feedback.is_none());
    assert_eq!(state.info.progress, 100);
}

#[test]
fn reload_sync_restores_selection_order_by_id() {
    let term = super::super::test_terminal(Options {
        id_nth: vec![Range::new(1, 1)],
        multi: 3,
        ..Options::default()
    });
    let mut revision = Revision::default();
    publish(&term, revision, true, &[b"A old", b"B old", b"C old"]);
    {
        let mut state = term.0.state.lock().unwrap();
        state.tracking.sync = true;
        for index in [1, 0, 2] {
            let item = state.list.merger.get(index).unwrap();
            let item = OwnedItemRef::new(&state.list.merger, item);
            assert!(state.select_item(item));
        }
    }
    revision.bump_major();
    publish(&term, revision, false, &[b"A new"]);
    {
        let state = term.0.state.lock().unwrap();
        assert!(state.list.selected.is_empty());
        assert_eq!(state.selection.pending.len(), 3);
    }
    term.update_count(2, true, None);
    publish(&term, revision, true, &[b"A new", b"B new"]);
    let state = term.0.state.lock().unwrap();
    let order: Vec<_> = state
        .list
        .selected
        .ordered()
        .map(|item| (item.index(), item.item.as_bytes(false).into_owned()))
        .collect();
    assert_eq!(order, [(1, b"B new".to_vec()), (0, b"A new".to_vec())]);
    assert!(state.selection.pending.is_empty());
}

proptest::proptest! {
    #[test]
    fn scrollbar_equals_the_formula_of_fzf_for_any_list_length(
        per_line in 1..300i32, total in 1..=i32::MAX, shift in 0..31u32, height in 1..300i32,
        part in 0..=1000i64,
    ) {
        let total = (total >> shift).max(1);
        let offset = (i64::from((total - height).max(0)) * part / 1000) as i32;
        let [p, t, h, o] = [per_line, total, height, offset].map(i128::from);
        let expected = if t * p <= h {
            (0, 0)
        } else {
            let length = (h * h / (t * p)).max(1);
            let start = if t == h { 0 } else { (h - length).min((h * p - length) * o / (t * p - h)) };
            (length as i32, start as i32)
        };
        proptest::prop_assert_eq!(get_scrollbar(per_line, total, height, offset), expected);
    }
}

#[test]
fn scrollbar_reaches_the_end_of_a_long_list() {
    // These products need more than 32 bits.
    assert_eq!(get_scrollbar(11, 4_000_000, 60, 3_999_995), (1, 59));
    assert_eq!(get_scrollbar(1, 100_000_000, 60, 50_000_000), (1, 29));
    assert_eq!(get_scrollbar(3, 60, 60, 20), (20, 0));
    assert_eq!(get_scrollbar(1, 10, 0, 0), (0, 0));
}
