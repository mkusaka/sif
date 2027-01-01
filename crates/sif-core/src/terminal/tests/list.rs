use super::*;
use crate::Revision;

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
    let selected = state.list.sort_selected();
    assert_eq!(selected.len(), COUNT);
    for (i, selected) in selected.into_iter().enumerate() {
        let expected = merger.get((i + 1) % COUNT).unwrap();
        assert!(
            std::ptr::eq(selected.item.as_ref().item, expected.item),
            "selection {i}: got {}, want {}",
            selected.item.as_ref().index(),
            expected.index()
        );
    }
}
