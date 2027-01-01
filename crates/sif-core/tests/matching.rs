//! Query syntax, and matching a chunk compared with matching its items one by one.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use proptest::prelude::*;
use sif_core::{
    Chunk, Delimiter, Item, Range, RankedItem,
    cache::ChunkCache,
    chunklist::{CHUNK_SIZE, Chunks},
    matcher::{MatchRequest, Scanner},
    options::{Case, Criterion, FuzzyAlgo},
    pattern::{Pattern, PatternCache, PatternOptions, TermType, parse_terms},
};
use sif_util::slab::Slab;

fn slab() -> Slab {
    Slab::new(100 * 1024, 2048)
}

#[test]
fn term_operators() {
    use TermType::*;
    for (query, fuzzy, exact) in [
        ("ab", (Fuzzy, false, "ab"), (Exact, false, "ab")),
        ("'ab", (Exact, false, "ab"), (Fuzzy, false, "ab")),
        (
            "'ab'",
            (ExactBoundary, false, "ab"),
            (ExactBoundary, false, "ab"),
        ),
        (
            "!'ab'",
            (ExactBoundary, true, "ab"),
            (ExactBoundary, true, "ab"),
        ),
        ("!'ab", (Fuzzy, true, "ab"), (Fuzzy, true, "ab")),
        ("!ab", (Exact, true, "ab"), (Exact, true, "ab")),
        ("^ab", (Prefix, false, "ab"), (Prefix, false, "ab")),
        ("!^ab", (Prefix, true, "ab"), (Prefix, true, "ab")),
        ("ab$", (Suffix, false, "ab"), (Suffix, false, "ab")),
        ("^ab$", (Equal, false, "ab"), (Equal, false, "ab")),
        ("!^ab$", (Equal, true, "ab"), (Equal, true, "ab")),
        // Operators without a term of their own.
        ("''", (Exact, false, "'"), (Fuzzy, false, "'")),
        (
            "'''",
            (ExactBoundary, false, "'"),
            (ExactBoundary, false, "'"),
        ),
        ("$", (Fuzzy, false, "$"), (Exact, false, "$")),
        ("|", (Fuzzy, false, "|"), (Exact, false, "|")),
        ("a\\ b", (Fuzzy, false, "a b"), (Exact, false, "a b")),
    ] {
        for (is_fuzzy, expected) in [(true, fuzzy), (false, exact)] {
            let sets = parse_terms(is_fuzzy, Case::Smart, true, query);
            assert_eq!((sets.len(), sets[0].len()), (1, 1), "{query}");
            let term = &sets[0][0];
            let text: String = term.text.iter().collect();
            assert_eq!((term.typ, term.inv, text.as_str()), expected, "{query}");
        }
    }
    for query in ["", "!", "'", "^", "!'", "!^", "^$"] {
        assert!(
            parse_terms(true, Case::Smart, true, query).is_empty(),
            "{query}"
        );
    }
}

#[test]
fn case_handling_of_terms() {
    for (case, query, sensitive, expected) in [
        (Case::Smart, "ab", false, "ab"),
        (Case::Smart, "aB", true, "aB"),
        (Case::Ignore, "ab", false, "ab"),
        (Case::Ignore, "aB", false, "ab"),
        (Case::Respect, "ab", true, "ab"),
        (Case::Respect, "aB", true, "aB"),
    ] {
        let term = &parse_terms(true, case, true, query)[0][0];
        let text: String = term.text.iter().collect();
        assert_eq!((term.case_sensitive, text.as_str()), (sensitive, expected));
    }
}

#[test]
fn surrounding_spaces_do_not_change_an_extended_query() {
    let cache = Arc::new(ChunkCache::new());
    let text = |query, extended| {
        let options = PatternOptions {
            extended,
            ..PatternOptions::default()
        };
        Pattern::new(query, options, Arc::clone(&cache))
            .as_str()
            .to_owned()
    };
    assert_eq!(text("  a b   ", true), "a b");
    assert_eq!(text("a\\  ", true), "a\\ ", "an escaped space stays");
    assert_eq!(text("   ", true), "");
    assert_eq!(text(" a ", false), " a ");

    let mut patterns = PatternCache::default();
    let options = PatternOptions::default();
    let first = patterns.build("a ", &options, &cache);
    assert!(Arc::ptr_eq(&first, &patterns.build(" a", &options, &cache)));
    assert!(!Arc::ptr_eq(&first, &patterns.build("b", &options, &cache)));
    patterns.clear();
    assert!(!Arc::ptr_eq(&first, &patterns.build("a", &options, &cache)));
}

#[test]
fn bars_join_terms() {
    let shape = |query| -> Vec<String> {
        parse_terms(true, Case::Smart, true, query)
            .iter()
            .map(|set| {
                let texts: Vec<String> = set.iter().map(|t| t.text.iter().collect()).collect();
                texts.join("|")
            })
            .collect()
    };
    assert_eq!(shape("a b"), ["a", "b"]);
    assert_eq!(shape("a | b c"), ["a|b", "c"]);
    assert_eq!(shape("a | b | c"), ["a|b|c"]);
    // A bar needs a term on its left; a second bar is a term.
    assert_eq!(shape("| a"), ["|", "a"]);
    assert_eq!(shape("a | | b"), ["a||", "b"]);
    assert_eq!(shape("a |"), ["a"]);
}

#[test]
fn criteria_choose_the_direction_of_the_scan() {
    use Criterion::*;
    for (criteria, forward, with_pos) in [
        (vec![Score], true, false),
        (vec![Score, Length], true, false),
        (vec![Score, Chunk], true, true),
        (vec![Score, Pathname, Length], false, true),
        (vec![Score, End], false, false),
        (vec![Score, Begin], true, false),
        // The first one wins.
        (vec![Score, Begin, End], true, false),
        (vec![Score, End, Begin], false, false),
        (vec![Score, Begin, Pathname], true, true),
    ] {
        let mut options = PatternOptions {
            forward: false,
            with_pos: true,
            ..PatternOptions::default()
        };
        options.set_criteria(criteria.clone());
        assert_eq!(
            (options.forward, options.with_pos),
            (forward, with_pos),
            "{criteria:?}"
        );
        assert_eq!(options.criteria, criteria);
    }
}

#[test]
fn a_cancelled_scan_stops_and_is_not_cached() {
    let items = (0..CHUNK_SIZE as i32).map(|i| Item::new(if i % 4 == 0 { b"a" } else { b"b" }, i));
    let chunk = Arc::new(Chunk::new(items.collect()));
    let cache = Arc::new(ChunkCache::new());
    let pattern = Pattern::new("a", PatternOptions::default(), Arc::clone(&cache));
    // The check runs every 64 items.
    for (limit, found) in [(0, 0), (1, 16), (3, 48)] {
        let calls = AtomicUsize::new(0);
        let mut out = Vec::new();
        pattern.match_chunk(&chunk, 0, &mut slab(), &mut out, || {
            calls.fetch_add(1, Ordering::Relaxed) >= limit
        });
        assert_eq!(out.len(), found);
        assert!(cache.lookup(&chunk, "a").is_none());
    }
    let mut out = Vec::new();
    pattern.match_chunk(&chunk, 0, &mut slab(), &mut out, || false);
    assert_eq!(out.len(), CHUNK_SIZE / 4);
    assert!(cache.lookup(&chunk, "a").is_some());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: ProptestConfig::default().cases.min(1000), ..ProptestConfig::default() })]
    #[test]
    fn a_chunk_matches_like_its_items(
        records in prop::collection::vec("[abB:/ é]{0,12}", 1..40),
        query in "[abBé]{1,3}|[!^']?[abB]{1,2}[$']?( \\| b)?( [!^]?[ab:/é]{1,2}){0,2}",
        (extended, fuzzy, v1, full, normalize) in any::<(bool, bool, bool, bool, bool)>(),
        nth in prop::sample::select(vec![None, None, None, Some((1, 1)), Some((2, 0)), Some((-1, -1))]),
        denied in prop_oneof![Just(Default::default()), prop::collection::hash_set(0..40i32, 0..4)],
        start_index in prop::sample::select(vec![0usize, 0, 7]),
        last in prop::sample::select(vec![
            Criterion::Length, Criterion::Chunk, Criterion::Pathname, Criterion::Begin, Criterion::End,
        ]),
    ) {
        let filler = if full { CHUNK_SIZE - records.len() } else { 0 };
        let lines = records.iter().map(String::as_bytes).chain(std::iter::repeat_n(b"zz".as_slice(), filler));
        let chunk = Arc::new(Chunk::new(lines.enumerate().map(|(i, line)| Item::new(line, i as i32)).collect()));
        let mut options = PatternOptions {
            extended,
            fuzzy,
            normalize,
            fuzzy_algo: if v1 { FuzzyAlgo::V1 } else { FuzzyAlgo::V2 },
            nth: nth.map(|(begin, end)| Range::new(begin, end)).into_iter().collect(),
            delimiter: Delimiter::Literal(b":".to_vec()),
            denylist: denied.clone(),
            start_index,
            ..PatternOptions::default()
        };
        options.set_criteria(vec![Criterion::Score, last]);
        let with_pos = options.with_pos;
        let pattern = Pattern::new(&query, options, Arc::new(ChunkCache::new()));
        let mut slab = slab();
        let expected: Vec<_> = chunk.items().iter().enumerate()
            .filter(|(i, item)| *i >= start_index && !denied.contains(&item.index()))
            .filter_map(|(i, item)| {
                let found = pattern.match_item(item, with_pos, &mut slab);
                assert_eq!(found.is_some(), pattern.matches_item(item, &mut slab));
                Some(RankedItem { chunk: 3, item: i as u32, points: found?.points })
            })
            .collect();
        // The second scan reads the cache if the chunk is full.
        for _ in 0..2 {
            let mut found = vec![RankedItem::default()];
            pattern.match_chunk(&chunk, 3, &mut slab, &mut found, || false);
            prop_assert_eq!(&found[1..], &expected[..]);
        }
    }
}

fn pattern(query: &str, change: impl FnOnce(&mut PatternOptions)) -> Pattern {
    let mut options = PatternOptions::default();
    change(&mut options);
    Pattern::new(query, options, Arc::new(ChunkCache::new()))
}

#[test]
fn properties_of_a_query() {
    for (query, sortable, empty, sets) in [
        ("", false, true, 0),
        (" ", false, true, 0),
        ("!a", false, false, 1),
        ("!a b", true, false, 2),
        ("a | !b", true, false, 1),
    ] {
        let found = pattern(query, |_| ());
        assert_eq!(
            (found.sortable(), found.is_empty(), found.term_sets().len()),
            (sortable, empty, sets),
            "{query}"
        );
    }
    let plain = |query| pattern(query, |options| options.extended = false);
    assert!(plain("").is_empty() && plain("").sortable());
    assert!(!plain("a").is_empty() && !plain(" ").is_empty());
    // Excluded items have to be filtered out even without a query.
    assert!(!pattern("", |options| options.denylist.extend([1])).is_empty());
}

#[test]
fn the_last_selected_field_loses_its_delimiter() {
    let parts = |delimiter: Delimiter, nth: &[(i64, i64)], text: &str| -> Vec<(String, i32)> {
        pattern("a", |options| {
            options.delimiter = delimiter;
            options.nth = nth
                .iter()
                .map(|&(begin, end)| Range::new(begin, end))
                .collect();
        })
        .transform_input(&Item::new(text.as_bytes(), 0))
        .iter()
        .map(|token| (token.text.to_str().into_owned(), token.prefix_length))
        .collect()
    };
    let colon = || Delimiter::Literal(b":".to_vec());
    assert_eq!(parts(colon(), &[(2, 2)], "x:ab:y"), [("ab".into(), 2)]);
    assert_eq!(
        parts(colon(), &[(1, 1), (2, 2)], "x:ab:y"),
        [("x:".into(), 0), ("ab".into(), 2)]
    );
    assert_eq!(parts(colon(), &[(3, 3)], "x:ab:y"), [("y".into(), 5)]);
    assert_eq!(
        parts(Delimiter::Awk, &[(1, 1)], "x  y"),
        [("x  ".into(), 0)]
    );
}

#[test]
fn offsets_and_positions_refer_to_the_whole_item() {
    let item = Item::new(b"xb:cab:b", 0);
    let second = |query, extended| {
        let pattern = pattern(query, |options| {
            options.extended = extended;
            options.delimiter = Delimiter::Literal(b":".to_vec());
            options.nth = vec![Range::new(2, 2)];
        });
        pattern.match_item(&item, true, &mut slab()).unwrap()
    };
    for extended in [true, false] {
        let found = second("ab", extended);
        assert_eq!(found.offsets, [[4, 6]]);
        let mut positions = found.positions.unwrap();
        positions.sort_unstable();
        assert_eq!(positions, [4, 5]);
    }
    let found = second("'ab ^c", true);
    assert_eq!(found.offsets, [[3, 4], [4, 6]]);
    assert_eq!(found.positions.unwrap(), [4, 5, 3]);
    assert!(
        pattern("ab", |_| ())
            .match_item(&item, false, &mut slab())
            .unwrap()
            .positions
            .is_none()
    );
}

#[test]
fn scores_of_terms_add_up() {
    let item = Item::new(b"foo bar", 0);
    let score = |query| {
        let found = pattern(query, |_| ()).match_item(&item, false, &mut slab());
        u16::MAX - found.unwrap().points[3]
    };
    assert!(score("foo") > 0 && score("bar") > 0);
    assert_eq!(score("foo bar"), score("foo") + score("bar"));
    assert_eq!(score("foo !x"), score("foo"));
    assert_eq!(score("!x"), 0);
}

#[test]
fn a_scan_reads_and_writes_exact_bitmaps() {
    let items =
        (0..CHUNK_SIZE as i32).map(|i| Item::new(if i % 5 == 0 { b"ab" } else { b"xy" }, i));
    let chunk = Arc::new(Chunk::new(items.collect()));
    let scan = |query, cache: &Arc<ChunkCache>, before| {
        let pattern = Pattern::new(query, PatternOptions::default(), Arc::clone(cache));
        let mut out = vec![RankedItem::default(); before];
        pattern.match_chunk(&chunk, 0, &mut slab(), &mut out, || false);
        out[before..]
            .iter()
            .map(|rank| rank.item)
            .collect::<Vec<_>>()
    };
    let cache = Arc::new(ChunkCache::new());
    // Results of earlier chunks do not count as matches of this one.
    let found = scan("a", &cache, CHUNK_SIZE);
    let bitmap = cache.lookup(&chunk, "a").unwrap();
    let marked = (0..CHUNK_SIZE as u32).filter(|&i| bitmap[i as usize / 64] >> (i % 64) & 1 == 1);
    assert!(marked.eq(found.iter().copied()));
    assert_eq!(found.len(), CHUNK_SIZE.div_ceil(5));

    // A longer query only looks at the items of the shorter one.
    let cache = Arc::new(ChunkCache::new());
    let mut only = bitmap.map(|_| 0);
    only[1] = 1 << 6 | 1 << 1;
    cache.add(&chunk, "a", only, 2);
    assert_eq!(scan("ab", &cache, 0), [65, 70]);

    // Terms with operators or alternatives share the key but not the results.
    for query in ["^a", "'a", "a | x", "!x a"] {
        let cache = Arc::new(ChunkCache::new());
        scan(query, &cache, 0);
        assert!(cache.lookup(&chunk, "a").is_none(), "{query}");
    }
    // An inverse fuzzy term excludes what the fuzzy term finds.
    let cache = Arc::new(ChunkCache::new());
    assert_eq!(scan("!'xy", &cache, 0), found);
}

#[test]
fn a_scan_merges_all_chunks_for_any_number_of_threads() {
    let words: [&[u8]; 5] = [b"ab", b"a b", b"xaxb", b"xy", b"ab ab"];
    let mut index = 0;
    // Only the first and the last chunk of a list can be partly filled.
    let chunks: Chunks = [700, CHUNK_SIZE, CHUNK_SIZE, CHUNK_SIZE, 300]
        .into_iter()
        .map(|len| {
            let items = (0..len).map(|_| {
                index += 1;
                Item::new(words[index * 7 % 11 % words.len()], index as i32)
            });
            Arc::new(Chunk::new(items.collect()))
        })
        .collect();
    for (query, sort) in [("ab", true), ("ab", false), ("!b", true), ("", true)] {
        let pattern = Arc::new(pattern(query, |_| ()));
        for tac in [false, true] {
            let mut expected = Vec::new();
            for (i, chunk) in chunks.iter().enumerate() {
                pattern.match_chunk(chunk, i as u32, &mut slab(), &mut expected, || false);
            }
            if sort && pattern.sortable() {
                expected.sort_by(|a, b| a.compare(*b, tac));
            } else if tac {
                expected.reverse();
            }
            for threads in [1, 2, 3, 16] {
                let mut scanner = Scanner::new(tac, threads);
                // A scanner reuses its workers.
                for is_final in [false, true] {
                    let request = MatchRequest {
                        final_: is_final,
                        ..MatchRequest::new(chunks.clone(), pattern.clone(), sort)
                    };
                    let result = scanner.scan(&request);
                    assert!(!result.cancelled && result.cacheable());
                    assert_eq!(
                        (result.is_final(), result.query.as_str()),
                        (is_final, query)
                    );
                    let merger = result.merger.as_ref().unwrap();
                    // Without a query there are no points.
                    let place = |rank: &RankedItem| (rank.chunk, rank.item);
                    let found: Vec<_> = merger.iter().map(|item| place(&item.rank)).collect();
                    assert!(
                        found.into_iter().eq(expected.iter().map(place)),
                        "{query} {sort} {tac} {threads}"
                    );
                    assert_eq!(result.pass_merger.unwrap().len(), index);
                }
            }
        }
    }
    let empty = MatchRequest::new(Chunks::default(), Arc::new(pattern("a", |_| ())), true);
    let result = Scanner::new(false, 2).scan(&empty);
    assert!(result.merger.unwrap().is_empty());
    assert!(!sif_core::MatchResult::default().cacheable());
}

#[test]
fn the_search_loop_never_returns_a_stale_result() {
    use sif_core::{Revision, constants::EventType, events::Event, matcher::Matcher};
    use sif_util::eventbox::EventBox;

    let lists = [300, 500].map(|len| -> Chunks {
        let items = (0..len).map(|i| {
            let text: &[u8] = if i % 2 == 0 { b"xxab:b" } else { b"ab:x" };
            Item::new(text, i)
        });
        vec![Arc::new(Chunk::new(items.collect()))].into()
    });
    let caches = [(); 2].map(|()| Arc::new(ChunkCache::new()));
    let events = Arc::new(EventBox::<Event>::new());
    let matcher = Matcher::new(false, 2, Arc::clone(&events));
    // In a Gray code neighbors differ in one bit, so a wrongly kept result would be used.
    for bits in (0..64).flat_map(|i| [i % 32, i % 32]).map(|i| i ^ i >> 1) {
        let bit = |n: u32| bits >> n & 1 == 1;
        // Each bit changes one thing that a kept result depends on.
        let options = PatternOptions {
            delimiter: Delimiter::Literal(b":".to_vec()),
            nth: bit(0).then(|| Range::new(2, 2)).into_iter().collect(),
            revision: Revision {
                major: 0,
                minor: u64::from(bit(0)),
            },
            ..PatternOptions::default()
        };
        let query = if bit(4) { "b" } else { "ab" };
        let cache = Arc::clone(&caches[usize::from(bit(0))]);
        let request = MatchRequest {
            final_: bit(3),
            ..MatchRequest::new(
                lists[usize::from(bit(1))].clone(),
                Arc::new(Pattern::new(query, options.clone(), cache)),
                bit(2),
            )
        };
        let fresh = MatchRequest {
            pattern: Arc::new(Pattern::new(query, options, Arc::new(ChunkCache::new()))),
            ..request.clone()
        };
        matcher.reset(request, true);
        let found = loop {
            let mut found = None;
            events.wait(|pending| {
                found = pending.remove(&EventType::SearchFin);
                pending.clear();
            });
            if let Some(Event::SearchFin(result)) = found {
                break result;
            }
        };
        let expected = Scanner::new(false, 1).scan(&fresh);
        assert_eq!(found.is_final(), bit(3), "{bits:05b}");
        let ranks = |merger: Option<Arc<sif_core::Merger>>| -> Vec<_> {
            merger.unwrap().iter().map(|item| item.rank).collect()
        };
        assert_eq!(ranks(found.merger), ranks(expected.merger), "{bits:05b}");
    }
}
