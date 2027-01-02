use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use sif_core::chunklist::{CHUNK_SIZE, Chunks};
use sif_core::constants::{EventType, PROGRESS_MIN_DURATION};
use sif_core::events::Event;
use sif_core::matcher::{MatchRequest, Matcher, report_progress};
use sif_core::options::Criterion::*;
use sif_core::pattern::{Pattern, PatternOptions};
use sif_core::result::{build_points, color_offsets, radix_sort_results as radix};
use sif_core::{AnsiOffset, AnsiState, Item, Merger, RankedItem, Revision};
use sif_tui::{Attr, Color, ColorPair, DARK256};
use sif_util::{
    chars::{runes_to_chars, to_chars},
    eventbox::EventBox,
};

fn rank(points: [u16; 4], item: u32) -> RankedItem {
    RankedItem {
        points,
        item,
        chunk: 0,
    }
}

#[test]
fn offset_sort() {
    let mut offsets = [[3, 5], [2, 7], [1, 3], [2, 9]];
    offsets.sort();
    assert_eq!(offsets, [[1, 3], [2, 7], [2, 9], [3, 5]]);
}

#[test]
fn rank_comparison() {
    let a = rank([3, 0, 0, 0], 5);
    let b = rank([2, 0, 0, 0], 7);
    let c = rank([3, 0, 0, 0], 6);
    let d = rank([1, 2, 0, 0], 3);
    let e = rank([1, 3, 0, 0], 2);
    let z = rank([0; 4], 0);
    for tac in [false, true] {
        assert!(!a.precedes(b, tac));
        assert!(a.precedes(c, false));
        assert!(d.precedes(e, tac));
        assert!(z.precedes(z, false));
    }
}

#[test]
fn result_rank() {
    let item = Item::new(b"foo", 1);
    let make = |item: &Item, offs: &mut [[i32; 2]], score, slot| {
        rank(build_points(item, offs, score, &[Score, Length]), slot)
    };
    let a = make(&item, &mut [], 2, item.index() as u32);
    assert_eq!(a.points, [0, 0, 3, u16::MAX - 2]);
    assert_eq!(a.item, 1);
    let b = make(&Item::new(b"foo", 0), &mut [], 2, 0);
    let sort = |a: &mut [RankedItem]| a.sort_by(|a, b| a.compare(*b, false));
    let mut xs = [a, b];
    sort(&mut xs);
    assert_eq!(xs, [b, a]);
    let mut xs = [b, a, a, b];
    sort(&mut xs);
    assert_eq!(xs, [b, b, a, a]);
    let item = Item::new(b"", 2);
    let c = make(&item, &mut [[1, 3], [5, 7]], 3, 2);
    let d = make(&item, &mut [[1, 2], [6, 7]], 4, 2);
    let e = make(&item, &mut [[1, 3], [5, 7]], 5, 2);
    let f = make(&item, &mut [[1, 2], [6, 7]], 6, 2);
    let mut xs = [a, b, c, d, e, f];
    sort(&mut xs);
    assert_eq!(xs, [f, e, d, c, b, a]);
}

#[test]
fn chunk_tiebreak() {
    let item = Item::new(b"hello foobar goodbye", 1);
    for (offset, word) in [
        ([8, 9], "foobar"),
        ([7, 18], "foobar goodbye"),
        ([0, 1], "hello"),
        ([5, 7], "hello foobar"),
    ] {
        let pts = build_points(&item, &mut [offset], 100, &[Score, Chunk]);
        assert_eq!((pts[3], pts[2]), (u16::MAX - 100, word.len() as u16));
    }
}

#[test]
fn color_offset() {
    let colors = [
        ([0, 20], 1, 5, Attr::UNDEFINED),
        ([22, 27], 2, 6, Attr::BOLD),
        ([30, 32], 3, 7, Attr::UNDEFINED),
        ([33, 40], 4, 8, Attr::BOLD),
    ]
    .map(|(offset, fg, bg, attr)| AnsiOffset {
        offset,
        color: AnsiState {
            fg: Color(fg),
            bg: Color(bg),
            attr,
            ..Default::default()
        },
    });
    let item = Item {
        colors: Some(Arc::from(colors)),
        ..Default::default()
    };
    let offsets = [[5, 15], [10, 12], [25, 35]];
    let none = Attr::UNDEFINED;
    let bold = Attr::BOLD;
    let underline = Attr::UNDERLINE;
    let pair = |fg, bg, attr| ColorPair::new(Color(fg), Color(bg), attr);
    let base = pair(89, 189, none);
    let col_match = pair(99, 199, none);
    let colors = color_offsets(
        &item,
        &offsets,
        &[],
        &DARK256,
        base,
        col_match,
        none,
        none,
        none,
        false,
    );
    let expected = [
        ([0, 5], pair(1, 5, none)),
        ([5, 15], col_match),
        ([15, 20], pair(1, 5, none)),
        ([22, 25], pair(2, 6, bold)),
        ([25, 27], col_match.with_attr(bold)),
        ([27, 30], col_match),
        ([30, 32], col_match),
        ([32, 33], col_match),
        ([33, 35], col_match.with_attr(bold)),
        ([35, 40], pair(4, 8, bold)),
    ];
    for (i, (offset, color)) in expected.into_iter().enumerate() {
        assert_eq!((colors[i].offset, colors[i].color), (offset, color));
    }
    let nth = [[37, 39], [42, 45]];
    let reg = pair(-1, -1, none);
    let ul = pair(-1, -1, underline);
    for (attr, overlay) in [
        (Attr::REGULAR, none),
        (Attr::STRIKE_THROUGH, none),
        (Attr::REGULAR, underline),
        (Attr::STRIKE_THROUGH, bold),
    ] {
        let colors = color_offsets(
            &item, &offsets, &nth, &DARK256, reg, ul, none, attr, overlay, false,
        );
        let nth_attrs = bold | (attr & !Attr::REGULAR) | overlay;
        let expected = [
            ([0, 5], pair(1, 5, none)),
            ([5, 15], pair(1, 5, underline)),
            ([15, 20], pair(1, 5, none)),
            ([22, 25], pair(2, 6, bold)),
            ([25, 27], pair(2, 6, bold | underline)),
            ([27, 30], ul),
            ([30, 32], pair(3, 7, underline)),
            ([32, 33], ul),
            ([33, 35], pair(4, 8, bold | underline)),
            ([35, 37], pair(4, 8, bold)),
            ([37, 39], pair(4, 8, nth_attrs)),
            ([39, 40], pair(4, 8, bold)),
        ];
        for (i, (offset, color)) in expected.into_iter().enumerate() {
            assert_eq!((colors[i].offset, colors[i].color), (offset, color));
        }
    }
}

fn rng(state: &mut u64, n: u32) -> u32 {
    *state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
    (*state >> 32) as u32 % n
}

#[test]
fn radix_sort_results() {
    let mut state = 42;
    for n in [128, 256, 500, 1000] {
        for tac in [false, true] {
            let mut ranks: Vec<_> = (0..n)
                .map(|i| rank(std::array::from_fn(|_| rng(&mut state, 256) as u16), i))
                .collect();
            for _ in 0..n / 4 {
                let j = rng(&mut state, n) as usize;
                let k = rng(&mut state, n) as usize;
                ranks[j].points = ranks[k].points;
            }
            let mut expected = ranks.clone();
            expected.sort_by(|a, b| a.compare(*b, tac));
            radix(&mut ranks, tac, &mut Vec::new());
            assert_eq!(ranks, expected, "n={n} tac={tac}");
        }
    }
}

#[test]
fn pathname_tiebreak() {
    for (text, offset, expected) in [
        ("x/foo/foo.txt", [6, 9], 1),
        ("x/foo/aa.txt", [2, 5], u16::MAX),
        ("一x/foo/foo.txt", [7, 10], 1),
        ("一x/foo/aa.txt", [3, 6], u16::MAX),
    ] {
        for mut chars in [
            to_chars(text),
            runes_to_chars(text.chars().collect::<Vec<_>>()),
        ] {
            chars.index = 1;
            let pts = build_points(
                &Item {
                    text: chars,
                    ..Default::default()
                },
                &mut [offset],
                100,
                &[Score, Pathname],
            );
            assert_eq!((pts[3], pts[2]), (u16::MAX - 100, expected), "{text}");
        }
    }
}

#[test]
fn empty_merger() {
    let m = Merger::empty(Revision::default());
    assert_eq!(m.len(), 0);
    assert!(m.is_empty());
    assert!(m.get(0).is_none());
    assert_eq!(m.iter().count(), 0);
}

#[test]
fn merger_same_items() {
    let make = |xs: &[i32]| {
        let chunks: Chunks = Arc::from([Arc::new(sif_core::Chunk::new(
            xs.iter().map(|&i| Item::new(b"", i)).collect(),
        ))]);
        Merger::new(
            chunks,
            (0..xs.len() as u32).map(|i| rank([0; 4], i)).collect(),
            true,
            false,
            Revision::default(),
            0,
            3,
        )
    };
    let m = make(&[0, 1, 2]);
    assert!(m.same_items(&make(&[0, 1, 2])));
    assert!(!m.same_items(&make(&[0, 2, 1])));
    assert!(!m.same_items(&make(&[0, 1])));
    let mut reloaded = make(&[0, 1, 2]);
    reloaded.revision.bump_major();
    assert!(!m.same_items(&reloaded));
}

fn lists() -> (Chunks, Vec<Vec<RankedItem>>, Vec<RankedItem>) {
    let mut state = 81;
    let chunks: Chunks = (0..4)
        .map(|_| {
            Arc::new(sif_core::Chunk::new(
                (0..rng(&mut state, 20))
                    .map(|_| {
                        Item::new(
                            rng(&mut state, u32::MAX).to_string().as_bytes(),
                            rng(&mut state, i32::MAX as u32) as i32,
                        )
                    })
                    .collect(),
            ))
        })
        .collect();
    let lists: Vec<Vec<_>> = chunks
        .iter()
        .enumerate()
        .map(|(c, chunk)| {
            (0..chunk.items().len())
                .map(|i| RankedItem {
                    chunk: c as u32,
                    item: i as u32,
                    points: [0; 4],
                })
                .collect()
        })
        .collect();
    let flat = lists.iter().flatten().copied().collect();
    (chunks, lists, flat)
}

#[test]
fn merger_unsorted() {
    let (chunks, mut lists, mut flat) = lists();
    let key = |r: &RankedItem| r.resolve(&chunks).index();
    for list in &mut lists {
        list.sort_by_key(key);
    }
    flat.sort_by_key(key);
    let m = Merger::from_lists(chunks, lists, false, false, Revision::default());
    assert_eq!(m.len(), flat.len());
    for (i, r) in flat.into_iter().enumerate() {
        assert_eq!(m.get(i).unwrap().rank, r);
    }
}

#[test]
fn merger_sorted() {
    let (chunks, mut lists, mut flat) = lists();
    let key = |r: &RankedItem| (r.sort_key(), r.resolve(&chunks).index());
    for list in &mut lists {
        list.sort_by_key(key);
    }
    flat.sort_by_key(key);
    let m = Merger::from_lists(
        Arc::clone(&chunks),
        lists.clone(),
        true,
        false,
        Revision::default(),
    );
    assert_eq!(m.len(), flat.len());
    for (i, r) in flat.iter().enumerate() {
        assert_eq!(m.get(i).unwrap().rank, *r);
    }
    let m = Merger::from_lists(chunks, lists, true, false, Revision::default());
    for (i, r) in flat.into_iter().enumerate().rev() {
        assert_eq!(m.get(i).unwrap().rank, r);
    }
}

#[test]
fn merger_pass_inverts_coordinates_across_a_short_first_chunk() {
    let lengths = [3, CHUNK_SIZE, 2];
    let mut items = (0..lengths.iter().sum::<usize>()).map(|i| Item::new(b"line", i as i32));
    let chunks: Chunks = lengths
        .into_iter()
        .map(|len| Arc::new(sif_core::Chunk::new(items.by_ref().take(len).collect())))
        .collect();
    let mut coords: Vec<_> = lengths
        .into_iter()
        .enumerate()
        .flat_map(|(c, len)| (0..len).map(move |i| (c as u32, i as u32)))
        .enumerate()
        .collect();
    for skip in [0, 1, 3, CHUNK_SIZE + 3] {
        for tac in [false, true] {
            let view = Merger::pass(Arc::clone(&chunks), tac, Revision::default(), skip);
            let len = coords.len() - skip;
            assert_eq!(view.len(), len);
            assert!(view.get(len).is_none());
            if tac {
                coords[skip..].reverse();
            }
            for (row, &(absolute, (chunk, item))) in coords[skip..].iter().enumerate() {
                let found = view.get(row).unwrap();
                assert_eq!((found.rank.chunk, found.rank.item), (chunk, item));
                assert_eq!(found.index(), absolute as i32);
                assert_eq!(view.find_index(absolute as i32), Some(row));
            }
            if tac {
                coords[skip..].reverse();
            }
        }
    }
}

#[test]
fn matcher_progress_does_not_block() {
    let events = Arc::new(EventBox::<Event>::new());
    let started = Instant::now() - 2 * PROGRESS_MIN_DURATION;
    let key = EventType::SearchProgress;
    report_progress(&events, started, 1, 4);
    assert!(events.peek(key));
    events.wait(|pending| {
        let (send, recv) = std::sync::mpsc::channel();
        let events = Arc::clone(&events);
        thread::spawn(move || {
            report_progress(&events, started, 2, 4);
            send.send(()).unwrap();
        });
        recv.recv_timeout(Duration::from_secs(1))
            .expect("progress update blocked on the coordinator");
        assert!(matches!(pending.get(&key),Some(Event::SearchProgress(p)) if *p == 0.25));
    });
}

#[test]
fn matcher_keeps_latest_request() {
    for cancel_last in [false, true] {
        let cache = Arc::default();
        let events = Arc::new(EventBox::<Event>::new());
        let mut m = Matcher::new(false, 1, Arc::clone(&events));
        let request = |q| {
            MatchRequest::new(
                Chunks::default(),
                Arc::new(Pattern::new(
                    q,
                    PatternOptions::default(),
                    Arc::clone(&cache),
                )),
                false,
            )
        };
        m.cancel_scan();
        m.reset(request("old"), !cancel_last);
        m.reset(
            MatchRequest {
                final_: true,
                header_lines: 1,
                revision: Revision { minor: 1, major: 0 },
                ..request("new")
            },
            cancel_last,
        );
        m.resume_scan();
        events.wait(|pending| {
            let Event::SearchFin(result) = pending.remove(&EventType::SearchFin).unwrap() else {
                panic!("incorrect event")
            };
            assert_eq!(result.query, "new");
            assert_eq!(result.header_lines, 1);
            assert!(result.is_final());
            assert_eq!(result.merger.unwrap().revision.minor, 1);
        });
        m.stop();
    }
}

#[test]
fn criteria_measure_the_match() {
    const MAX: u16 = u16::MAX;
    let item = Item::new(b"src/foo bar", 0);
    let point = |item: &Item, offsets: &[[i32; 2]], criterion| {
        build_points(item, &mut offsets.to_vec(), 9, &[Score, criterion])[2]
    };
    for (offsets, chunk, pathname, begin, end) in [
        (&[[4, 7]][..], 7, 1, 7, MAX - 38228),
        (&[[1, 2]], 7, MAX, 2, MAX - 10922),
        (&[[8, 9]], 3, 5, 9, MAX - 49151),
        (&[[8, 9], [5, 6]], 11, 2, 6, MAX - 49151),
        // Terms that match nothing, such as inverse ones, have no place.
        (&[[0, 0], [4, 7]], 7, 1, 7, MAX - 38228),
        (&[[0, 0]], MAX, MAX, MAX, MAX),
        (&[], MAX, MAX, MAX, MAX),
    ] {
        assert_eq!(point(&item, offsets, Length), 11);
        assert_eq!(point(&item, offsets, Chunk), chunk, "{offsets:?}");
        assert_eq!(point(&item, offsets, Pathname), pathname, "{offsets:?}");
        assert_eq!(point(&item, offsets, Begin), begin, "{offsets:?}");
        assert_eq!(point(&item, offsets, End), end, "{offsets:?}");
    }
    let item_without_path = Item::new(b"foo bar", 0);
    assert_eq!(point(&item_without_path, &[], Pathname), MAX);
    assert_eq!(point(&item_without_path, &[[4, 6]], Pathname), 5);
    // Leading white space does not count.
    let item = Item::new(b"  a\\ab ", 0);
    assert_eq!(point(&item, &[[4, 6]], Length), 4);
    assert_eq!(point(&item, &[[4, 6]], Begin), 4);
    assert_eq!(point(&item, &[[4, 6]], End), MAX - 52428);
    assert_eq!(point(&item, &[[4, 6]], Pathname), 1);
    assert_eq!(point(&item, &[[4, 6]], Chunk), 4);
    assert_eq!(point(&item, &[[1, 3]], Begin), 2);
}

#[test]
fn radix_sort_with_any_number_of_passes() {
    let mut state = 7;
    for used in 0..=8 {
        let mut ranks: Vec<_> = (0..300)
            .map(|i| {
                // Only `used` bytes of the key differ from zero.
                let key = (0..used).fold(0u64, |key, _| key << 8 | u64::from(rng(&mut state, 256)));
                rank([0, 16, 32, 48].map(|shift| (key >> shift) as u16), i)
            })
            .collect();
        let mut expected = ranks.clone();
        expected.sort_by(|a, b| a.compare(*b, false));
        radix(&mut ranks, false, &mut Vec::new());
        assert_eq!(ranks, expected, "{used} bytes");
    }
}

#[test]
fn background_markers_and_matched_nth_colors() {
    let none = Attr::UNDEFINED;
    let pair = |fg, bg, attr| ColorPair::new(Color(fg), Color(bg), attr);
    let span = |offset, lbg, attr| AnsiOffset {
        offset,
        color: AnsiState {
            fg: Color(1),
            bg: Color(5),
            lbg: Color(lbg),
            attr,
            ..Default::default()
        },
    };
    let item = Item {
        colors: Some(Arc::from([
            span([0, 2], -1, none),
            span([2, 2], 6, none),
            span([3, 3], 0, Attr::FULL_BG),
        ])),
        ..Default::default()
    };
    let strike = Attr::STRIKE_THROUGH;
    let found = color_offsets(
        &item,
        &[[0, 1]],
        &[[0, 1]],
        &DARK256,
        pair(-1, -1, none),
        pair(-1, -1, Attr::UNDERLINE),
        none,
        Attr::REGULAR | strike,
        none,
        false,
    );
    let offsets: Vec<_> = found.iter().map(|span| span.offset).collect();
    assert_eq!(
        offsets,
        [[0, 1], [1, 2], [3, 3]],
        "the empty span is no marker"
    );
    let matched = found[0].color;
    assert_eq!((matched.fg(), matched.bg()), (Color(1), Color(5)));
    assert!(matched.attr().intersects(strike) && matched.attr().intersects(Attr::UNDERLINE));
    assert!(!matched.attr().intersects(Attr::REGULAR));

    let marker = &found[2];
    assert_eq!(marker.color, pair(-1, 0, Attr::FULL_BG));
    assert!(marker.is_full_bg_marker(3) && !marker.is_full_bg_marker(2));
    assert!(!found[1].is_full_bg_marker(1));
    let mut wide = marker.clone();
    wide.offset = [3, 4];
    assert!(!wide.is_full_bg_marker(3));
    let mut plain = marker.clone();
    plain.color = pair(-1, 0, none);
    assert!(!plain.is_full_bg_marker(3));
}
