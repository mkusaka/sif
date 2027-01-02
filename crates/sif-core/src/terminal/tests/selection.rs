use super::*;
use crate::{Chunk, Item, Revision};

const ROWS: usize = 130;

fn pass(start: i32, tac: bool, header: usize) -> Arc<Merger> {
    Arc::new(Merger::pass(
        vec![Arc::new(Chunk::new(
            (0..ROWS)
                .map(|i| Item::new(b"test", start.wrapping_add(i as i32)))
                .collect(),
        ))]
        .into(),
        tac,
        Revision::default(),
        header,
    ))
}

#[test]
fn bulk_run_reselection_appends_in_both_orders_across_index_wrap() {
    for tac in [false, true] {
        let merger = pass(i32::MAX - 65, tac, 1);
        let mut selections = Selections::default();
        let count = merger.len() - 1; // finite --multi
        assert!(!selections.set_run(&merger, 2, 1));
        assert!(selections.is_empty());
        assert!(selections.set_run(&merger, count, 1));
        assert!(!selections.clear_full_run(&merger));
        assert_eq!(selections.len(), count);
        assert!(!selections.contains(merger.get(count).unwrap().index()));
        let mut expected: Vec<_> = merger.iter().take(count).map(|item| item.index()).collect();
        let first = merger.get(0).unwrap();
        assert!(selections.contains(first.index()));
        assert!(!selections.set_run(&merger, merger.len(), 200));
        assert!(!selections.insert(OwnedItemRef::new(&merger, first), 200));
        for pos in [0, 63, 64, 127] {
            let index = merger.get(pos).unwrap().index();
            assert!(selections.remove(index));
            assert!(!selections.remove(index));
            expected.retain(|&i| i != index);
        }
        assert!(!selections.contains(first.index()));
        assert!(selections.insert(OwnedItemRef::new(&merger, first), 200));
        expected.push(first.index());
        assert_eq!(selections.len(), expected.len());
        assert_eq!(
            selections
                .ordered()
                .map(|item| item.index())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            selections
                .ordered_owned()
                .map(|item| item.as_ref().index())
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn tracked_selection_can_replace_a_run_item_with_an_older_order() {
    let merger = pass(0, false, 0);
    let mut selections = Selections::default();
    assert!(selections.set_run(&merger, ROWS, 100));
    let item = merger.get(ROWS - 1).unwrap();
    selections.restore(OwnedItemRef::new(&merger, item), 2);
    assert_eq!(selections.len(), ROWS);
    assert!(
        selections
            .ordered()
            .map(|item| item.index())
            .eq([item.index()].into_iter().chain(0..item.index()),)
    );
}

#[test]
fn bulk_run_releases_expired_snapshot_and_keeps_original_order() {
    let merger = pass(0, true, 0);
    let mut selections = Selections::default();
    assert!(selections.set_run(&merger, ROWS, 100));
    assert!(selections.clear_full_run(&merger));
    assert!(selections.is_empty());
    assert!(selections.set_run(&merger, ROWS, 100));
    let owner = Arc::downgrade(&merger);
    drop(merger);
    assert!(owner.upgrade().is_some());
    // Filtering just one item should not expand the mostly intact bulk
    // selection into per-item entries, or change its selection timestamps.
    selections.retain(|index| index != 129);
    assert!(owner.upgrade().is_some());
    assert_eq!(selections.len(), ROWS - 1);
    assert_eq!(
        selections
            .unordered()
            .next()
            .map(|(order, item)| (order, item.index())),
        Some((101, 128))
    );
    selections.retain(|index| index < 65);
    assert_eq!(selections.len(), 65);
    assert!(owner.upgrade().is_none());
    selections.retain(|index| (5..=8).contains(&index));
    let mut retained: Vec<_> = selections
        .unordered()
        .map(|(order, item)| (order, item.index()))
        .collect();
    retained.sort_unstable();
    assert_eq!(retained, [(221, 8), (222, 7), (223, 6), (224, 5)]);
    assert_eq!(
        selections
            .ordered()
            .map(|item| item.index())
            .collect::<Vec<_>>(),
        [8, 7, 6, 5]
    );
}
