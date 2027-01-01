//! Query syntax, and matching a chunk compared with matching its items one by one.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use proptest::prelude::*;
use sif_core::{
    Chunk, Delimiter, Item, Range, RankedItem,
    cache::ChunkCache,
    chunklist::CHUNK_SIZE,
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
        nth in prop::sample::select(vec![None, Some((1, 1)), Some((2, 0)), Some((-1, -1))]),
        denied in prop::collection::hash_set(0..40i32, 0..4),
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
