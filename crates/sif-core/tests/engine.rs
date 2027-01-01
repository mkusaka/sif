//! Contracts of the chunk, cache and merger types that searches rely on.

use std::sync::Arc;

use sif_core::{
    Chunk, Item, Merger, RankedItem, Revision,
    cache::ChunkCache,
    chunklist::{CHUNK_SIZE, ChunkList, Chunks, get_items, skip_items},
};

fn chunk(first: i32, len: usize) -> Arc<Chunk> {
    let items = (first..).take(len).map(|i| Item::new(b"x", i)).collect();
    Arc::new(Chunk::new(items))
}

fn indexes(chunks: &Chunks) -> Vec<i32> {
    chunks
        .iter()
        .flat_map(|chunk| chunk.items())
        .map(Item::index)
        .collect()
}

#[test]
fn skipping_items_reuses_whole_chunks() {
    let chunks: Chunks = vec![chunk(0, 3), chunk(3, 2), chunk(5, 4)].into();
    for n in 0..=9 {
        let rest = skip_items(&chunks, n);
        assert_eq!(indexes(&rest), (n as i32..9).collect::<Vec<_>>(), "{n}");
        assert!(rest.iter().all(|chunk| !chunk.items().is_empty()));
        let first: Vec<_> = get_items(&chunks, n).iter().map(Item::index).collect();
        assert_eq!(first, (0..n as i32).collect::<Vec<_>>());
    }
    // Searches cache their results by the address of a chunk.
    assert!(Arc::ptr_eq(&skip_items(&chunks, 3)[0], &chunks[1]));
    assert!(Arc::ptr_eq(&skip_items(&chunks, 4)[1], &chunks[2]));
    assert!(skip_items(&chunks, 10).is_empty());
}

#[test]
fn a_list_iterates_over_pinned_full_and_filling_items() {
    let mut list = ChunkList::new(|data: &[u8]| {
        let index = i32::from_le_bytes(data.try_into().unwrap());
        (index >= 0).then(|| Item::new(data, index))
    });
    assert!(list.is_empty());
    assert!(
        !list.push(&(-1i32).to_le_bytes()),
        "rejected by the builder"
    );
    assert!(list.is_empty());
    for i in 0..CHUNK_SIZE as i32 + 10 {
        assert!(list.push(&i.to_le_bytes()));
        assert!(!list.is_empty());
    }
    list.header_lines = 2;
    list.snapshot(CHUNK_SIZE);
    assert!(
        list.items()
            .map(Item::index)
            .eq([0, 1].into_iter().chain(10..CHUNK_SIZE as i32 + 10))
    );
}

#[test]
fn last_index_is_one_past_the_end() {
    assert_eq!(chunk(7, 3).last_index(5), 10);
    assert_eq!(chunk(0, 0).last_index(5), 5);
    let merger = Merger::pass(
        vec![chunk(7, 3), chunk(10, 2)].into(),
        false,
        Revision::default(),
        1,
    );
    assert_eq!((merger.min_index, merger.max_index), (8, 12));
}

#[test]
fn cache_keeps_selective_queries_of_full_chunks() {
    let full = chunk(0, CHUNK_SIZE);
    let bitmap = |n| [n; CHUNK_SIZE.div_ceil(64)];

    let cache = ChunkCache::new();
    cache.add(&full, "a", bitmap(1), CHUNK_SIZE / 2);
    assert_eq!(cache.lookup(&full, "a"), Some(bitmap(1)));
    assert_eq!(cache.lookup(&full, "b"), None);
    cache.add(&full, "b", bitmap(2), CHUNK_SIZE / 2 + 1);
    assert_eq!(cache.lookup(&full, "b"), None, "too many matches");
    // An empty key and a chunk that still grows are refused on both sides.
    cache.add(&full, "", bitmap(3), 1);
    assert_eq!(cache.lookup(&full, ""), None);
    let partial = chunk(0, CHUNK_SIZE - 1);
    cache.add(&partial, "a", bitmap(4), 1);
    assert_eq!(cache.lookup(&partial, "a"), None);

    cache.clear();
    assert_eq!(cache.lookup(&full, "a"), None);
}

#[test]
fn cache_search_prefers_the_longest_prefix_or_suffix() {
    let full = chunk(0, CHUNK_SIZE);
    let bitmap = |n| [n; CHUNK_SIZE.div_ceil(64)];
    let cache = ChunkCache::new();
    for (n, key) in ["d", "a", "cd", "ab", "bcd", "abc"].into_iter().enumerate() {
        assert_eq!(
            cache.search(&full, "abcd"),
            n.checked_sub(1).map(|n| bitmap(n as u64))
        );
        cache.add(&full, key, bitmap(n as u64), 1);
    }
    // Only strictly shorter keys count, and nothing from the middle.
    assert_eq!(cache.search(&full, "abcd"), Some(bitmap(5)));
    assert_eq!(cache.search(&full, "a"), None);
    assert_eq!(cache.search(&full, "xabx"), None);
}

#[test]
fn cache_forgets_retired_and_dropped_chunks() {
    let (kept, retired, dropped) = (
        chunk(0, CHUNK_SIZE),
        chunk(0, CHUNK_SIZE),
        chunk(0, CHUNK_SIZE),
    );
    let bitmap = [1; CHUNK_SIZE.div_ceil(64)];
    let cache = ChunkCache::new();
    for chunk in [&kept, &retired, &dropped] {
        cache.add(chunk, "a", bitmap, 1);
    }
    cache.retire(&retired);
    assert_eq!(cache.lookup(&retired, "a"), None);
    cache.add(&retired, "a", bitmap, 1);
    assert_eq!(cache.lookup(&retired, "a"), None, "a late scan is ignored");
    drop(dropped);
    cache.prune();
    assert_eq!(cache.lookup(&kept, "a"), Some(bitmap));
}

#[test]
fn revisions_order_and_compare_by_major() {
    let first = Revision::default();
    let mut minor = first;
    minor.bump_minor();
    minor.bump_minor();
    assert_eq!((minor.major, minor.minor), (0, 2));
    let mut major = minor;
    major.bump_major();
    assert_eq!((major.major, major.minor), (1, 0));
    assert!(first.compatible(minor) && !minor.compatible(major));
    assert!(minor.after(first) && major.after(minor));
    assert!(!first.after(first) && !first.after(minor) && !minor.after(major));
}

fn ranked(items: &[u32], chunks: &Chunks, sorted: bool, tac: bool, revision: Revision) -> Merger {
    let ranks = items
        .iter()
        .map(|&item| RankedItem {
            chunk: 0,
            item,
            points: [0; 4],
        })
        .collect();
    Merger::new(chunks.clone(), ranks, sorted, tac, revision, 0, 9)
}

#[test]
fn first_is_the_first_item_read_except_when_reversed() {
    let chunks: Chunks = vec![chunk(0, 9)].into();
    let first = |sorted, tac| {
        let merger = ranked(&[3, 5, 8], &chunks, sorted, tac, Revision::default());
        merger.first().map(|item| item.index())
    };
    assert_eq!(first(false, false), Some(3));
    assert_eq!(first(true, false), Some(3));
    assert_eq!(first(true, true), Some(3));
    assert_eq!(first(false, true), Some(3), "get(0) is 8 here");
    assert!(Merger::empty(Revision::default()).first().is_none());
}

#[test]
fn find_index_covers_exactly_the_listed_items() {
    let chunks: Chunks = vec![chunk(4, 5)].into();
    for tac in [false, true] {
        let pass = Merger::pass(chunks.clone(), tac, Revision::default(), 1);
        for index in 0..12 {
            let expected = pass.iter().position(|item| item.index() == index);
            assert_eq!(pass.find_index(index), expected, "{index} {tac}");
            assert_eq!(expected.is_some(), (5..9).contains(&index));
        }
    }
    let list = ranked(&[3, 0], &chunks, true, false, Revision::default());
    assert_eq!(list.find_index(4), Some(1));
    assert_eq!(list.find_index(7), Some(0));
    assert_eq!(list.find_index(5), None);
}

#[test]
fn same_items_needs_the_same_order_and_revision() {
    let chunks: Chunks = vec![chunk(0, 9)].into();
    let old = Revision::default();
    let mut new = old;
    new.bump_minor();
    let list = |items: &[u32], revision| ranked(items, &chunks, true, false, revision);
    let base = list(&[1, 2], old);
    assert!(base.same_items(&base) && base.same_items(&list(&[1, 2], old)));
    assert!(!base.same_items(&list(&[2, 1], old)));
    assert!(!base.same_items(&list(&[1, 3], old)));
    assert!(!base.same_items(&list(&[1, 2, 3], old)));
    assert!(!base.same_items(&list(&[1, 2], new)));

    let pass = |tac, start| Merger::pass(chunks.clone(), tac, old, start);
    assert!(pass(false, 1).same_items(&pass(false, 1)));
    assert!(!pass(false, 1).same_items(&pass(true, 1)));
    assert!(!pass(false, 1).same_items(&pass(false, 2)));
    // Equal counts from different places.
    let later = Merger::pass(vec![chunk(1, 9)].into(), false, old, 1);
    assert!(!pass(false, 1).same_items(&later));
    // A pass-through list can equal a ranked one.
    assert!(pass(false, 7).same_items(&list(&[7, 8], old)));
    assert!(list(&[7, 8], old).same_items(&pass(false, 7)));
    assert!(!pass(false, 7).same_items(&list(&[0, 1], old)));
}

#[test]
fn only_short_results_are_cached() {
    let full = chunk(0, CHUNK_SIZE);
    let chunks: Chunks = vec![full; 98].into();
    let of = |count| {
        Merger::pass(
            chunks.clone(),
            false,
            Revision::default(),
            98 * CHUNK_SIZE - count,
        )
    };
    assert!(of(0).cacheable() && of(99_999).cacheable());
    assert!(!of(100_000).cacheable() && !of(100_001).cacheable());
}

#[test]
fn cache_keeps_no_trace_of_refused_or_retired_chunks() {
    let mut list = ChunkList::new(|data: &[u8]| Some(Item::new(data, 0)));
    for _ in 0..CHUNK_SIZE {
        list.push(b"x");
    }
    let (snapshot, _) = list.snapshot(0);
    let full = &snapshot.chunks[0];
    let partial = chunk(0, 1);
    let bitmap = [0; CHUNK_SIZE.div_ceil(64)];
    let cache = ChunkCache::new();
    cache.add(full, "", bitmap, 0);
    cache.add(&partial, "a", bitmap, 0);
    assert_eq!((Arc::weak_count(full), Arc::weak_count(&partial)), (0, 0));
    cache.add(full, "a", bitmap, 0);
    cache.prune();
    assert_eq!(Arc::weak_count(full), 1);
    // The list retires its chunks; the cache releases them on the next prune.
    list.clear();
    cache.prune();
    assert_eq!(Arc::weak_count(full), 0);
}

#[test]
fn a_map_finds_every_item_by_its_index() {
    let pass = Merger::pass(vec![chunk(4, 3)].into(), false, Revision::default(), 1);
    let map = pass.to_map();
    assert_eq!(map.len(), 2);
    assert!([5, 6].iter().all(|i| map[i].index() == *i));
}
