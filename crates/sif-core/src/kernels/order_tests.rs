use super::*;
use crate::{
    Item,
    cache::ChunkCache,
    chunklist::{Chunk, ChunkList, get_items, skip_items},
    merger::{Merger, Revision},
    result::{RankedItem, radix_sort_results},
};
use std::{cmp::Ordering, sync::Arc};

#[test]
fn comparator_orders_lanes_then_coordinates_and_retains_go_equality() {
    let rank = |chunk, item, points| RankedItem {
        chunk,
        item,
        points,
    };
    let a = rank(3, u32::MAX, [0x3210, 0xfedc, 0, 1]);
    let b = rank(4, 0, a.points);
    let c = rank(3, u32::MAX - 1, a.points);
    let d = rank(0, 0, [0, 0, 1, 1]);
    assert_eq!(a.sort_key(), 0x0001_0000_fedc_3210);
    for tac in [false, true] {
        let order = if tac {
            Ordering::Greater
        } else {
            Ordering::Less
        };
        assert_eq!(a.compare(b, tac), order);
        assert_eq!(c.compare(a, tac), order);
        assert_eq!(c.compare(b, tac), order);
        assert_eq!(a.compare(d, tac), Ordering::Less);
        assert_eq!(a.compare(a, tac), Ordering::Equal);
        assert_eq!(a.precedes(a, tac), !tac);
        assert_eq!(a.precedes(b, tac), !tac);
        assert!(!d.precedes(a, tac));
    }
}

#[test]
fn radix_composition_preserves_occurrences_and_reverses_only_ties() {
    // Descending coordinates ensure that a coordinate sort would not be stable.
    let make = |points: fn(u32) -> [u16; 4]| {
        (0..272)
            .rev()
            .map(|i| RankedItem {
                chunk: i % 4,
                item: i / 4,
                points: points(i),
            })
            .collect::<Vec<_>>()
    };
    let mut scratch = vec![RankedItem::default(); 300];
    assert_eq!(keys_or(&[]), 0);
    assert_eq!(
        keys_or(&make(|i| [0x0100, (i % 8) as u16, 0, 0x0020])),
        0x0020_0000_0007_0100
    );
    for input in [
        make(|_| [0; 4]),                                    // No pass writes.
        make(|_| [u16::MAX; 4]),                             // Every digit is uniform, nonzero.
        make(|i| [0, i as u16 % 5, 1, 0]), // One pass writes, so copy-back is required.
        make(|i| [i as u16 % 5, 0, 8, (i as u16 % 3) << 8]), // Two writing passes.
        make(|i| [i as u16, (i as u16 % 2) << 8, i as u16 % 3, u16::MAX]),
    ] {
        for tac in [false, true] {
            let mut expected = input.clone();
            if tac {
                expected.reverse();
            }
            expected.sort_by_key(|r| r.sort_key());
            let mut actual = input.clone();
            radix_sort_results(&mut actual, tac, &mut scratch);
            assert_eq!(actual, expected);
        }
    }
    // Exercise the individual run endpoints, including a singleton and an all-tie slice.
    let mut group = make(|i| [0, 0, 0, (i == 0) as u16]);
    assert_eq!(equal_key_run(&group), group.len() - 1);
    let input = group.clone();
    reverse_ties(&mut group);
    assert!(group[..271].iter().eq(input[..271].iter().rev()));
    assert_eq!(group[271], input[271]);
    assert_eq!(equal_key_run(&group[271..]), 1);
    radix_lsd(&mut group, &mut scratch);
    assert!(group.windows(2).all(|w| w[0].sort_key() <= w[1].sort_key()));
}

#[test]
fn bounds_use_only_nonempty_offsets_and_keep_the_go_minimum_cap() {
    let mut bounds = bounds_collect(&[[2, 4], [1, 1], [7, 11], [5, 3], [0, 9]]);
    assert!(bounds.valid);
    assert_eq!(
        (bounds.min_begin, bounds.min_end, bounds.max_end),
        (0, 4, 11)
    );
    bounds_add(&mut bounds, [0, 0]);
    assert_eq!(
        (bounds.min_begin, bounds.min_end, bounds.max_end),
        (0, 4, 11)
    );
    let bounds = bounds_collect(&[[80_001, 90_001], [99_000, 100_000]]);
    assert_eq!(
        (bounds.min_begin, bounds.min_end, bounds.max_end),
        (65535, 65535, 100_000)
    );
    assert!(!bounds_collect(&[[5, 5], [9, 2]]).valid);
    let direct = bounds_direct(80_001, 90_001);
    assert_eq!(
        (direct.min_begin, direct.min_end, direct.max_end),
        (80_001, 90_001, 90_001)
    );
}

#[test]
fn rank_points_scan_both_word_edges_and_clamp_signed_scores() {
    let text = [' ', '\u{2003}', 'a', 'b', '/', 'c', 'd', ' ', 'x'];
    let get = |i| text[i];
    assert_eq!(word_left(text.len(), 6, get), 2);
    assert_eq!(word_right(text.len(), 5, get), 7);
    assert_eq!(path_separator(text.len(), get), 4);
    assert_eq!(path_separator(0, get), -1);
    assert_eq!(white_stop(text.len(), 3, get), 2);
    assert_eq!(white_stop(text.len(), 1, get), 1);
    assert_eq!(white_stop(2, 10, get), 1);
    assert_eq!(white_stop(0, 0, get), 0);
    use Criterion::*;
    let b = bounds_direct(5, 6);
    assert_eq!(
        bounds_points(
            &b,
            text.len(),
            10,
            &[Score, Begin, Pathname, Chunk, Length],
            get,
            || 7
        ),
        [5, 1, 4, 65525]
    );
    assert_eq!(
        bounds_points(&b, text.len(), i32::MIN, &[End, Length], get, || 7),
        [0, 0, 7, 32768]
    );
    assert_eq!(
        bounds_points(
            &Bounds::default(),
            text.len(),
            i32::MAX,
            &[Score, Chunk],
            get,
            || 7
        ),
        [0, 0, 65535, 0]
    );
    assert_eq!(
        [
            saturated_point(i64::MIN),
            saturated_point(13),
            saturated_point(i64::MAX)
        ],
        [0, 13, 65535]
    );
    assert_eq!(end_point(4, 5, u16::MAX), 65535);
    assert_eq!(end_point(65_537, 0, u16::MAX), 0);
    assert_eq!(end_point(1, 0, u16::MAX), 65535);
}

#[test]
fn the_first_directional_criterion_after_score_wins() {
    use Criterion::*;
    for (criteria, flags) in [
        (&[][..], (true, false)),
        (&[End][..], (true, false)),
        (&[Score, Chunk, Begin, End][..], (true, true)),
        (&[Score, Length, End, Begin][..], (false, false)),
        (&[Score, Begin, Pathname][..], (true, true)),
        (&[Score, Pathname, Begin][..], (false, true)),
    ] {
        let mut options = crate::pattern::PatternOptions::default();
        options.set_criteria(criteria.to_vec());
        assert_eq!((options.forward, options.with_pos), flags);
        assert_eq!(options.criteria, criteria);
    }
}

#[test]
fn chunk_prefixes_flatten_across_empty_and_partial_chunks() {
    let make = |indices: &[i32]| {
        Arc::new(Chunk::new(
            indices.iter().map(|&i| Item::new(b"row", i)).collect(),
        ))
    };
    let chunks = [
        make(&[]),
        make(&[1, 2]),
        make(&[]),
        make(&[3, 4, 5]),
        make(&[]),
    ];
    for n in 0..=7 {
        let wanted = n.min(5);
        let head: Vec<_> = get_items(&chunks, n).iter().map(Item::index).collect();
        assert_eq!(head, (1..=wanted as i32).collect::<Vec<_>>());
        let tail: Vec<_> = skip_items(&chunks, n)
            .iter()
            .flat_map(|c| c.items())
            .map(Item::index)
            .collect();
        assert_eq!(tail, (wanted as i32 + 1..=5).collect::<Vec<_>>());
        assert_eq!(count_chunks(&chunks, |c| c.items().len()), 5);
    }
    assert!(Arc::ptr_eq(&skip_items(&chunks, 2)[0], &chunks[3]));
}

#[test]
fn snapshot_tail_preserves_pinned_headers_when_draining_chunks_and_filling() {
    let mut list = ChunkList::new_unbuilt();
    list.header_lines = 3;
    for i in 0..CHUNK_SIZE + 5 {
        list.push_built_item(Item::new(b"row", i as i32));
    }
    let (snapshot, dropped) = list.snapshot(4);
    assert!(dropped);
    assert_eq!(list.len(), 4);
    assert_eq!(snapshot.count(), 7);
    assert_eq!(
        snapshot.pinned.iter().map(Item::index).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert!(
        snapshot.chunks[0]
            .items()
            .iter()
            .map(Item::index)
            .eq(CHUNK_SIZE as i32 + 1..CHUNK_SIZE as i32 + 5)
    );
    assert!(!list.snapshot(0).1);
    assert_eq!(after_trim(7, 4, 3, 5), (3, 0));
    assert_eq!(after_push(7, 3, 4), (8, true));
    assert_eq!(after_push(7, 2, 4), (8, false));
    assert_eq!(
        [tail_drop(5, 0), tail_drop(5, 9), tail_drop(5, 3)],
        [0, 0, 2]
    );
}

#[test]
fn lazy_merger_consumes_repeated_priorities_once_and_uses_tac_indices() {
    let r = RankedItem {
        points: [21, 0, 0, 0],
        ..RankedItem::default()
    };
    assert_eq!(
        merge_priority(r, i32::MIN, 2, true, true),
        (21, i32::MAX, 2)
    );
    assert_eq!(
        merge_priority(r, i32::MAX, 2, true, true),
        (21, i32::MIN, 2)
    );
    assert_eq!(
        merge_priority(r, i32::MAX, 2, false, true),
        (0, i32::MAX, 2)
    );
    let chunks = Arc::from([Arc::new(Chunk::new(
        (0..7).map(|i| Item::new(b"row", i)).collect(),
    ))]);
    let r = |i, key| RankedItem {
        item: i,
        points: [key, 0, 0, 0],
        ..RankedItem::default()
    };
    let lists = [
        vec![r(2, 0), r(0, 1), r(0, 1)],
        vec![],
        vec![r(4, 0), r(3, 0), r(1, 1)],
        vec![r(6, 1), r(5, 1)],
    ];
    let merger = Merger::from_lists(chunks, lists.into(), true, true, Revision::default());
    assert_eq!(merger.get(5).unwrap().index(), 1);
    assert!(
        merger
            .iter()
            .map(|r| r.index())
            .eq([4, 3, 2, 6, 5, 1, 0, 0])
    );
    assert_eq!(merger.find_index(0), Some(6));
    assert_eq!(merger.find_index(8), None);
}

#[test]
fn pass_orientation_and_dynamic_tickets_agree_with_dense_positions() {
    let chunks = Arc::from([Arc::new(Chunk::new(
        (5..13).map(|i| Item::new(b"row", i)).collect(),
    ))]);
    for tac in [true, false] {
        let p = Merger::pass(Arc::clone(&chunks), tac, Revision::default(), 3);
        assert_eq!(
            p.contiguous_pass_order(),
            Some((if tac { 12 } else { 8 }, tac))
        );
        assert_eq!(p.find_index(7), None);
        assert_eq!(p.find_index(13), None);
        for i in 0..p.len() {
            assert_eq!(p.find_index(p.get(i).unwrap().index()), Some(i));
        }
    }
    assert_eq!(
        pass_order(i32::MAX, i32::MIN + 1, 2, true),
        Some((i32::MIN, true))
    );
    assert_eq!(pass_order(i32::MAX, i32::MIN + 1, 3, true), None);
    assert_eq!(scanner_workers(9, 2), 2);
    assert_eq!(scanner_workers(2, 9), 2);
    assert_eq!(
        (0..7)
            .filter_map(|i| scan_ticket(&[11, 22, 33], i))
            .collect::<Vec<_>>(),
        [(&11, 0), (&22, 1), (&33, 2)]
    );
}

#[test]
fn cache_search_prefers_less_truncation_then_prefix() {
    let c = Arc::new(Chunk::new(vec![Item::new(b"row", 0); CHUNK_SIZE]));
    let cache = ChunkCache::new();
    cache.add(&c, "abc", [1; CHUNK_SIZE / 64], 1);
    cache.add(&c, "bcd", [2; CHUNK_SIZE / 64], 1);
    cache.add(&c, "abcd", [3; CHUNK_SIZE / 64], 1);
    cache.add(&c, "zab", [4; CHUNK_SIZE / 64], 1);
    assert_eq!(cache.search(&c, "abcd"), Some([1; CHUNK_SIZE / 64]));
    assert_eq!(cache.search(&c, "zabcd"), Some([3; CHUNK_SIZE / 64]));
    assert_eq!(cache.search(&c, "bcde"), Some([2; CHUNK_SIZE / 64]));
    assert_eq!(cache.search(&c, ""), None);
    assert_eq!(cache.search(&c, "a"), None);
}

#[test]
fn scan_bitmap_carries_denials_but_emits_only_hits_from_the_visited_prefix() {
    struct Driver(bool);
    impl ChunkDriver<usize> for Driver {
        fn eligible(&self, item: &usize, _: usize) -> bool {
            *item != 3
        }
        fn cancelled(&self, i: usize) -> bool {
            self.0 && i == 64
        }
        fn score(&mut self, _: &usize, i: usize) -> MatchDecision {
            match i {
                1 | 65 => MatchDecision::Denied,
                0 | 2 | 3 | 4 | 64 => MatchDecision::Matched([i as u16, 0, 0, 0]),
                _ => MatchDecision::Miss,
            }
        }
    }
    let items = (0..67).collect::<Vec<_>>();
    let mut cached = [u64::MAX; CHUNK_SIZE / 64];
    cached[0] &= !(1 << 2);
    let seed = RankedItem {
        chunk: 9,
        item: 99,
        points: [6; 4],
    };
    for cancel in [false, true] {
        let mut out = vec![seed];
        let bitmap = scan_items(&items, Some(cached), 9, &mut out, &mut Driver(cancel));
        assert_eq!(out[0], seed);
        assert_eq!(
            out[1..].iter().map(|r| r.item).collect::<Vec<_>>(),
            if cancel { vec![0, 4] } else { vec![0, 4, 64] }
        );
        if cancel {
            assert!(bitmap.is_none());
        } else {
            let bits = bitmap.unwrap();
            assert_eq!(bits[0], 0b10011);
            assert_eq!(bits[1], 0b11);
            assert!(bits[2..].iter().all(|&w| w == 0));
        }
    }
}

#[test]
fn batch_filter_honors_record_boundaries_case_and_repeated_needles() {
    // Two early failures retain the pending memchr hit for the next record.
    let bytes = b"z\0a\0AA\0aB\0ab\0BzA";
    let ends = [1, 3, 6, 9, 12, 16];
    let run = AsciiBatchRun {
        bytes,
        ends: &ends,
        base: 0,
        first: 62,
    };
    for (tail, sensitive, want) in [
        ('a', false, [false, false, true, false, false, false]),
        ('b', false, [false, false, false, true, true, false]),
        ('b', true, [false, false, false, false, true, false]),
    ] {
        let q = AsciiNeedle {
            head: 'a',
            tail: &[tail],
            repeated: tail == 'a',
            sensitive,
        };
        let (a, b) = ascii_pair(q.head, sensitive);
        let mut candidates = [u64::MAX; CHUNK_SIZE / 64];
        ascii_run(
            &run,
            &q,
            &mut memchr::memchr2_iter(a, b, bytes),
            memchr::memchr2,
            &mut candidates,
        );
        for i in 0..CHUNK_SIZE {
            let expected = if (62..68).contains(&i) {
                want[i - 62]
            } else {
                true
            };
            assert_eq!(
                bitmap_test(&candidates, i),
                expected,
                "tail {tail}, sensitive {sensitive}, index {i}"
            );
        }
    }
    assert!(ascii_tail(b"xBYc", &['b', 'c'], false, memchr::memchr2));
    assert!(!ascii_tail(b"xBYc", &['c', 'b'], false, memchr::memchr2));
}
