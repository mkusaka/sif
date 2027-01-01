use std::sync::Arc;

use proptest::prelude::*;
use sif_core::{
    Chunk, Delimiter, Item, Merger, RankedItem, Revision,
    actions::{
        Action, ActionType, Keymap, parse_key_chords, parse_keymap, parse_single_action_list,
    },
    ansi::{AnsiState, extract_color, strip_ansi},
    cache::ChunkCache,
    chunklist::{CHUNK_SIZE, ChunkList, Chunks},
    matcher::{MatchRequest, Scanner},
    options::{parse_options_with_env, parse_size, split_nth},
    pattern::{Pattern, PatternCache, PatternOptions},
    result::radix_sort_results,
    tokenizer::{join_tokens, ranges_to_string, tokenize, transform},
};

fn rune_count(bytes: &[u8]) -> usize {
    bytes
        .utf8_chunks()
        .map(|c| c.valid().chars().count() + c.invalid().len())
        .sum()
}

fn comparable_style(
    state: Option<&AnsiState>,
) -> Option<(AnsiState, Option<Arc<sif_core::ansi::Url>>)> {
    state.map(|state| {
        let mut state = state.clone();
        // AnsiState intentionally compares hyperlinks by allocation identity.
        let url = state.url.take();
        (state, url)
    })
}

fn styled_text(
    bytes: &[u8],
    initial: Option<&AnsiState>,
) -> (Vec<u8>, Vec<Option<AnsiState>>, Option<AnsiState>) {
    let mut styles = Vec::new();
    let (stripped, _, state) = extract_color(
        bytes,
        initial,
        Some(&mut |part, state| {
            styles.resize(styles.len() + rune_count(part), state.cloned());
            true
        }),
    );
    (stripped.into_owned(), styles, state)
}

proptest! {
    #[test]
    fn tokens_preserve_bytes_and_rune_coordinates(
        bytes in prop::collection::vec(any::<u8>(), 0..250),
        literal in prop::collection::vec(any::<u8>(), 0..4),
        delimiter in 0..6u8,
    ) {
        let d = match delimiter {
            0 => Delimiter::Awk,
            1 => Delimiter::Literal(literal),
            2 => Delimiter::Literal(b":".to_vec()),
            n => Delimiter::Regex(regex::bytes::Regex::new([r"", r"[: ]+", r"\x{FFFD}"][usize::from(n - 3)]).unwrap()),
        };
        let start = if d.is_awk() {
            bytes.iter().take_while(|b| matches!(b, b' ' | b'\t' | b'\n')).count()
        } else { 0 };
        let tokens = tokenize(&bytes, &d);
        prop_assert_eq!(join_tokens(&tokens), &bytes[start..]);
        let mut offset = start;
        for token in tokens {
            prop_assert_eq!(token.prefix_length as usize, offset);
            offset += rune_count(&token.text.to_bytes());
        }
    }

    #[test]
    fn ranges_round_trip_and_select_by_ordinal(
        fields in prop::collection::vec("[a-zé]{1,5}", 1..18),
        bounds in prop::collection::vec(((-25i32..26), (-25i32..26)), 1..12),
    ) {
        let show = |n: i32| if n == 0 { String::new() } else { n.to_string() };
        let expressions = bounds.iter().filter(|&&(a,b)| a >= 0 || b <= 0)
            .map(|&(a,b)| format!("{}..{}", show(a), show(b))).collect::<Vec<_>>();
        let ranges = if expressions.is_empty() { Vec::new() } else { split_nth(&expressions.join(",")).unwrap() };
        let canonical = ranges_to_string(&ranges);
        if !canonical.is_empty() {
            // Go's formatter abbreviates *every* range starting at -1.
            let printed = split_nth(&canonical).unwrap();
            prop_assert_eq!(ranges_to_string(&printed), canonical);
            for (original, parsed) in ranges.iter().zip(printed) {
                if original.begin == -1 {
                    prop_assert_eq!(parsed, sif_core::Range::new(-1, -1));
                } else {
                    prop_assert_eq!(*original, parsed);
                }
            }
        }
        let source = fields.join(":");
        let tokens = tokenize(source.as_bytes(), &Delimiter::Literal(b":".to_vec()));
        let actual = transform(&tokens, &ranges);
        let n = fields.len() as i32;
        let from_end = |i| if i < 0 { n + 1 + i } else { i };
        for (bound, token) in bounds.into_iter().filter(|&(a,b)| a >= 0 || b <= 0).zip(actual) {
            let (a,b) = bound;
            let expected = source.split_inclusive(':').enumerate().filter_map(|(i, part)| {
                let i = i as i32 + 1;
                ((a == 0 || i >= from_end(a)) && (b == 0 || i <= from_end(b))).then_some(part)
            }).collect::<String>();
            prop_assert_eq!(token.text.to_bytes(), expected.as_bytes());
        }
    }

    #[test]
    fn ansi_spans_and_state_carry(
        atoms in prop::collection::vec(0..12usize, 0..80), split in any::<usize>(),
    ) {
        let pieces = ["a", "é", "界", "\x1b[0m", "\x1b[31m", "\x1b[44m", "\x1b[1m", "\x1b[2J",
            "\x1b[38;2;10;20;30m", "\x1b]8;;https://example.org\x1b\\", "\x1b]8;;\x1b\\", "\n"];
        let split = split % (atoms.len() + 1);
        let build = |atoms: &[usize]| atoms.iter().map(|&i| pieces[i]).collect::<String>();
        let left = build(&atoms[..split]);
        let right = build(&atoms[split..]);
        let whole = format!("{left}{right}");
        let (text, offsets, _) = extract_color(whole.as_bytes(), None, None);
        prop_assert_eq!(&text, &strip_ansi(whole.as_bytes()));
        prop_assert!(!text.contains(&0x1b));
        let mut last = 0;
        for span in offsets {
            let [a, b] = span.offset;
            prop_assert!(last <= a && a <= b && b as usize <= rune_count(&text));
            last = b;
        }
        let (mut text, mut styles, state) = styled_text(left.as_bytes(), None);
        let (rest, more, state) = styled_text(right.as_bytes(), state.as_ref());
        text.extend(rest);
        styles.extend(more);
        let (expected_text, expected_styles, expected_end) = styled_text(whole.as_bytes(), None);
        prop_assert_eq!(text, expected_text);
        prop_assert!(styles.iter().map(|s| comparable_style(s.as_ref())).eq(expected_styles.iter().map(|s| comparable_style(s.as_ref()))));
        prop_assert_eq!(comparable_style(state.as_ref()), comparable_style(expected_end.as_ref()));
    }

    #[test]
    fn integral_size_round_trip(size in 0..=100000i32, percent in any::<bool>()) {
        let raw = format!("+{size}{}", if percent { "%" } else { "" });
        let parsed = parse_size(&raw, 100000.0, "size").unwrap();
        prop_assert_eq!(parsed.size, f64::from(size));
        prop_assert_eq!(parsed.percent, percent);
        prop_assert_eq!(parse_size(&parsed.to_string(), 100000.0, "size").unwrap(), parsed);
    }

    #[test]
    fn option_and_binding_parsers_are_total(flag in prop::sample::select(vec![
        "--height", "--preview-window", "--color", "--nth", "--delimiter", "--bind",
        "--margin", "--layout", "--tmux", "--tiebreak", "--info", "--with-nth",
    ]), value in ".{0,80}") {
        let _ = parse_options_with_env(false, &[format!("{flag}={value}")], &|_| None, false);
        let _ = parse_keymap(&mut Keymap::default(), &value);
        let _ = parse_single_action_list(&value, false);
    }

    #[test]
    fn binding_parses_ordered_action_chain(
        actions in prop::collection::vec(0..5usize, 1..12), key in "[a-z]",
    ) {
        use ActionType::*;
        let pool = [Up, Down, BackwardChar, ForwardChar, EndOfLine];
        let expected: Vec<_> = actions.iter().map(|&i| Action::new(pool[i])).collect();
        let binding = format!("ctrl-{key}:{}", expected.iter().map(|a| a.name()).collect::<Vec<_>>().join("+"));
        let mut map = Keymap::default();
        parse_keymap(&mut map, &binding).unwrap();
        let (chords, _) = parse_key_chords(&format!("ctrl-{key}"), "key").unwrap();
        prop_assert_eq!(map.len(), 1);
        prop_assert_eq!(map.get(chords.keys().next().unwrap()), Some(&expected));
    }

    #[test]
    fn tail_snapshots_match_a_vec(
        tail in prop::sample::select(vec![0, 1, 17, CHUNK_SIZE - 1, CHUNK_SIZE, CHUNK_SIZE + 1, 2 * CHUNK_SIZE]),
        headers in 0..20usize, batches in prop::collection::vec(0..1400usize, 1..5),
        skip in 0..2300usize, tac in any::<bool>(),
    ) {
        let mut list = ChunkList::new(|data: &[u8]| Some(Item::new(data, i32::from_le_bytes(data.try_into().unwrap()))));
        list.tail = tail;
        list.header_lines = headers;
        let mut source = Vec::new();
        let mut snapshots = Vec::new();
        for batch in batches {
            for _ in 0..batch {
                let id = source.len() as i32;
                prop_assert!(list.push(&id.to_le_bytes()));
                source.push(id);
            }
            let cut = if tail == 0 { 0 } else { source.len().saturating_sub(tail) };
            let (snapshot, _) = list.snapshot(tail);
            let pinned = cut.min(headers);
            let expected: Vec<_> = source[..pinned].iter().chain(&source[cut..]).copied().collect();
            prop_assert_eq!(snapshot.count(), expected.len());
            prop_assert_eq!(list.len(), source.len() - cut);
            prop_assert_eq!(snapshot.header(headers).iter().map(Item::index).collect::<Vec<_>>(), &expected[..headers.min(expected.len())]);
            let body = snapshot.body(headers);
            prop_assert!(body.iter().flat_map(|c| c.items()).map(Item::index).eq(expected.iter().copied().skip(headers)));
            let pass = Merger::pass(snapshot.chunks.clone(), tac, Revision::default(), skip);
            let mut indices = source[cut..].iter().skip(skip).copied().collect::<Vec<_>>();
            if tac { indices.reverse(); }
            prop_assert!(pass.iter().map(|i| i.index()).eq(indices.iter().copied()));
            prop_assert!(pass.get(indices.len()).is_none());
            for (i, id) in indices.into_iter().enumerate() {
                prop_assert_eq!(pass.find_index(id), Some(i));
            }
            snapshots.push((snapshot, expected));
        }
        list.clear();
        prop_assert!(list.is_empty());
        for (snapshot, expected) in snapshots {
            prop_assert!(snapshot.items().map(Item::index).eq(expected));
        }
    }

    #[test]
    fn merger_and_radix_compare_to_sorted_vec(
        values in prop::collection::vec((prop::array::uniform4(0..6u16), 0..6usize), 0..160),
        tac in any::<bool>(), sorted in any::<bool>(), read in 0..160usize,
    ) {
        let items = values.iter().enumerate().map(|(i,_)| Item::new(b"", i as i32)).collect();
        let chunks: Chunks = vec![Arc::new(Chunk::new(items))].into();
        let mut lists = vec![Vec::new(); 6];
        let mut expected: Vec<_> = values.iter().enumerate().map(|(i, &(points,_))| RankedItem {chunk: 0, item: i as u32, points}).collect();
        let key = |r: &RankedItem| {
            let [a,b,c,d] = if sorted { r.points } else { [0; 4] };
            (d,c,b,a, if tac && sorted { u32::MAX - r.item } else { r.item })
        };
        for (&rank, &(_, list)) in expected.iter().zip(&values) { lists[list].push(rank); }
        for list in &mut lists { list.sort_by_key(key); }
        let merger = Merger::from_lists(chunks, lists, sorted, tac, Revision::default());
        let mut radix = expected.clone();
        expected.sort_by_key(key);
        if tac && !sorted { expected.reverse(); }
        prop_assert_eq!(merger.get(read).map(|r| r.rank), expected.get(read).copied());
        prop_assert!(merger.iter().map(|r| r.rank).eq(expected.iter().copied()));
        if sorted {
            radix_sort_results(&mut radix, tac, &mut Vec::new());
            prop_assert_eq!(radix, expected);
        }
    }

    #[test]
    fn incremental_matcher_equals_fresh_scans(
        records in prop::collection::vec("[abABé/ ]{0,14}", 1..55),
        query in "[abABé]{1,5}", extended in any::<bool>(), tac in any::<bool>(),
    ) {
        let real_items = records.iter().map(String::as_bytes).chain(std::iter::repeat_n(b"xxx".as_slice(), CHUNK_SIZE - records.len()));
        let chunks: Chunks = vec![Arc::new(Chunk::new(real_items.enumerate().map(|(i, line)| Item::new(line, i as i32)).collect()))].into();
        let options = PatternOptions { extended, ..PatternOptions::default() };
        let bitmap_cache = Arc::new(ChunkCache::new());
        let mut patterns = PatternCache::default();
        let mut scanner = Scanner::new(tac, 1);
        let ranks = |scanner: &mut Scanner, pattern| scanner.scan(&MatchRequest::new(chunks.clone(), pattern, true))
            .merger.unwrap().iter().map(|r| r.rank).collect::<Vec<_>>();
        let mut queries: Vec<_> = query.char_indices().skip(1).map(|(i, _)| &query[..i]).collect();
        queries.extend([query.as_str(), query.as_str()]);
        for text in queries {
            let cached = patterns.build(text, &options, &bitmap_cache);
            let fresh = Arc::new(Pattern::new(text, options.clone(), Arc::new(ChunkCache::new())));
            prop_assert_eq!(ranks(&mut scanner, cached), ranks(&mut Scanner::new(tac, 1), fresh), "query {:?}", text);
        }
        prop_assert!(bitmap_cache.lookup(&chunks[0], &query.to_lowercase()).is_some() || bitmap_cache.lookup(&chunks[0], &query).is_some());
    }
}

proptest! {
    #[test]
    fn ansi_arbitrary_bytes_are_total(
        bytes in prop::collection::vec(any::<u8>(), 0..200),
        text in "[a\\x08\\x0e\\n\\[\\];:m0-9é\\x1b\\x07]{0,60}",
    ) {
        for (bytes, tight) in [(bytes.as_slice(), false), (text.as_bytes(), true)] {
            let (plain, spans, _) = extract_color(bytes, None, None);
            prop_assert_eq!(&plain, &strip_ansi(bytes));
            // Runes are counted before a sequence is removed between them, as in Go.
            // Two invalid parts can then join into one rune.
            let len = if tight { rune_count(&plain) } else { plain.len() };
            let in_bounds = spans.iter().all(|s| 0 <= s.offset[0] && s.offset[0] <= s.offset[1] && s.offset[1] as usize <= len);
            prop_assert!(in_bounds);
        }
    }
}
