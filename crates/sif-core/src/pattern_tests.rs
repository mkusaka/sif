use super::*;

#[test]
fn decoded_nth_matches_the_encoded_loop() {
    let alphabet: &[&[u8]] = &[b"a", b" ", b"\t", "é".as_bytes(), "界".as_bytes(), b"\xff"];
    let mut slab = Slab::unbounded();
    for delimiter in [
        Delimiter::Awk,
        Delimiter::Literal(vec![]),
        Delimiter::Literal(b"a".to_vec()),
        Delimiter::Literal(b"aa".to_vec()),
        Delimiter::Literal("界".as_bytes().to_vec()),
        Delimiter::Literal("é界".as_bytes().to_vec()),
        Delimiter::Literal(vec![0xa9]),
    ] {
        for nth in [
            vec![Range::new(2, 2)],
            vec![Range::new(-1, -1), Range::default()],
            vec![Range::new(3, 4), Range::new(1, 2)],
        ] {
            for query in ["a", "é", "'界", "�", "aa"] {
                let pattern = Pattern::new(
                    query,
                    PatternOptions {
                        nth: nth.clone(),
                        delimiter: delimiter.clone(),
                        ..PatternOptions::default()
                    },
                    Arc::default(),
                );
                for mut code in 0..alphabet.len().pow(4) {
                    let mut input = Vec::new();
                    for _ in 0..4 {
                        input.extend_from_slice(alphabet[code % alphabet.len()]);
                        code /= alphabet.len();
                    }
                    let item = Item::new(&input, 0);
                    let before = pattern.transform_encoded_input(&item);
                    let after = pattern.transform_input(&item);
                    assert_eq!(before.len(), after.len());
                    for (a, b) in before.iter().zip(&after) {
                        assert_eq!(a.prefix_length, b.prefix_length, "{input:x?}");
                        assert_eq!(a.text.to_bytes(), b.text.to_bytes(), "{input:x?}");
                        assert_eq!(a.text.is_bytes(), b.text.is_bytes(), "{input:x?}");
                        assert_eq!(a.text.may_fold_to_ascii(), b.text.may_fold_to_ascii());
                    }
                    let mut find = |tokens: &[Token]| {
                        let mut matches = Vec::new();
                        let score = pattern.visit_matches(
                            &item,
                            Some(tokens),
                            true,
                            &mut slab,
                            |offset, positions| matches.push((offset, positions)),
                        );
                        (score, matches)
                    };
                    assert_eq!(find(&before), find(&after), "{input:x?}");
                }
            }
        }
    }
}
use crate::{
    chunklist::CHUNK_SIZE,
    tokenizer::{join_tokens, parse_range},
};
use TermType::*;

fn build(query: &str, fuzzy: bool, extended: bool, normalize: bool, case: Case) -> Pattern {
    Pattern::new(
        query,
        PatternOptions {
            fuzzy,
            extended,
            normalize,
            case,
            ..Default::default()
        },
        Arc::default(),
    )
}

#[test]
fn parse_terms_extended() {
    let sets = parse_terms(
        true,
        Case::Smart,
        false,
        "aaa 'bbb ^ccc ddd$ !eee !'fff !^ggg !hhh$ | ^iii$ ^xxx | 'yyy | zzz$ | !ZZZ |",
    );
    assert_eq!(sets.len(), 9);
    let get = |i: usize, j: usize| (sets[i][j].typ, sets[i][j].inv);
    for (i, expected) in [
        (Fuzzy, false),
        (Exact, false),
        (Prefix, false),
        (Suffix, false),
        (Exact, true),
        (Fuzzy, true),
        (Prefix, true),
        (Suffix, true),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(get(i, 0), expected);
        assert_eq!(sets[i][0].text.len(), 3);
    }
    assert_eq!(get(7, 1), (Equal, false));
    for (i, expected) in [
        (Prefix, false),
        (Exact, false),
        (Suffix, false),
        (Exact, true),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(get(8, i), expected);
    }
}

#[test]
fn parse_terms_extended_exact() {
    let sets = parse_terms(
        false,
        Case::Smart,
        false,
        "aaa 'bbb ^ccc ddd$ !eee !'fff !^ggg !hhh$",
    );
    assert_eq!(sets.len(), 8);
    for (set, (typ, inv)) in sets.iter().zip([
        (Exact, false),
        (Fuzzy, false),
        (Prefix, false),
        (Suffix, false),
        (Exact, true),
        (Fuzzy, true),
        (Prefix, true),
        (Suffix, true),
    ]) {
        assert_eq!((set[0].typ, set[0].inv, set[0].text.len()), (typ, inv, 3));
    }
}

#[test]
fn parse_terms_empty() {
    assert!(parse_terms(true, Case::Smart, false, "' ^ !' !^").is_empty());
}

#[test]
fn exact() {
    let p = build("'abc", true, true, false, Case::Smart);
    let term = &p.term_sets[0][0];
    let (m, pos) = algo::exact_match_naive(
        &p.options.scheme,
        true,
        false,
        true,
        &to_chars(b"aabbcc abc"),
        &term.text,
        true,
        &mut Slab::unbounded(),
    )
    .unwrap();
    assert_eq!((m.start, m.end), (7, 10));
    assert!(pos.is_none());
}

#[test]
fn equal() {
    let p = build("^AbC$", true, true, false, Case::Smart);
    for (text, expected) in [
        ("ABC", None),
        ("AbC", Some((0, 3))),
        ("AbC  ", Some((0, 3))),
        (" AbC ", Some((1, 4))),
        ("  AbC", Some((2, 5))),
    ] {
        let res = algo::equal_match(
            &p.options.scheme,
            true,
            false,
            true,
            &to_chars(text),
            &p.term_sets[0][0].text,
            true,
            &mut Slab::unbounded(),
        );
        assert_eq!(
            res.map(|(m, pos)| {
                assert!(pos.is_none());
                (m.start, m.end)
            }),
            expected
        );
    }
}

#[test]
fn case_sensitivity() {
    for (case, query, text, sensitive) in [
        (Case::Smart, "abc", "abc", false),
        (Case::Smart, "Abc", "Abc", true),
        (Case::Ignore, "abc", "abc", false),
        (Case::Ignore, "Abc", "abc", false),
        (Case::Respect, "abc", "abc", true),
        (Case::Respect, "Abc", "Abc", true),
    ] {
        let p = build(query, true, false, false, case);
        assert_eq!(p.as_str(), text);
        assert_eq!(p.basic.unwrap().case_sensitive, sensitive);
    }
}

#[test]
fn ascii_batch_prefilter_keeps_scores_and_record_boundaries() {
    use sif_util::chars::TextArena;

    let records: Vec<&[u8]> = (0..CHUNK_SIZE)
        .map(|i| -> &[u8] {
            match i {
                2 => b"p...FZM",
                15 | 16 => b"z",
                17 => b"Zz",
                18 => b"zzzZ",
                19 => b"",
                123 => "żŻż".as_bytes(),
                127 => b"fz",
                128 => b"m",
                351 => b"\xffp",
                _ => b"an ordinary record with no letters from the query",
            }
        })
        .collect();
    let make_chunk = |shared| {
        let mut bytes = Vec::new();
        let mut ranges = Vec::new();
        for record in &records {
            let start = bytes.len();
            bytes.extend_from_slice(record);
            ranges.push(start..bytes.len());
            bytes.push(0);
        }
        let arena = TextArena::new(&bytes);
        Arc::new(Chunk::new(
            ranges
                .into_iter()
                .enumerate()
                .map(|(i, range)| {
                    let mut text = if shared {
                        arena.view(range)
                    } else {
                        to_chars(&bytes[range])
                    };
                    text.index = i as i32;
                    Item {
                        text,
                        ..Item::default()
                    }
                })
                .collect(),
        ))
    };
    let (batch, single) = (make_chunk(true), make_chunk(false));
    assert_eq!(batch.ascii_runs().len(), 3);
    assert!(single.ascii_runs().is_empty());
    for case in [Case::Respect, Case::Ignore, Case::Smart] {
        for query in ["p", "a", "fzm", "P", "zzz", "zzzz", "zz", "żż", "FZM"] {
            for algo in [FuzzyAlgo::V1, FuzzyAlgo::V2] {
                let options = PatternOptions {
                    case,
                    fuzzy_algo: algo,
                    normalize: true,
                    with_pos: true,
                    start_index: 2,
                    ..PatternOptions::default()
                };
                let pattern = Pattern::new(query, options, Arc::default());
                let slab = &mut Slab::unbounded();
                assert_eq!(
                    chunk_matches(&pattern, &batch, slab),
                    chunk_matches(&pattern, &single, slab),
                    "{query}"
                );
            }
        }
    }
}

fn chunk_matches(p: &Pattern, c: &Arc<Chunk>, slab: &mut Slab) -> Vec<RankedItem> {
    let mut matches = Vec::new();
    p.match_chunk(c, 0, slab, &mut matches, || false);
    matches
}

#[test]
fn orig_text_and_transformed() {
    let ranges = vec![parse_range("1").unwrap()];
    let trans = transform(&crate::tokenize(b"junegunn", &Delimiter::Awk), &ranges);
    let mut slab = Slab::default();
    for extended in [false, true] {
        let p = Pattern::new(
            "jg",
            PatternOptions {
                extended,
                normalize: false,
                nth: ranges.clone(),
                ..Default::default()
            },
            Arc::default(),
        );
        let chunk = Arc::new(Chunk::new(vec![Item {
            text: to_chars(b"junegunn"),
            orig_text: Some(b"junegunn.choi".as_slice().into()),
            colors: None,
        }]));
        let chunks = [Arc::clone(&chunk)];
        let ranks = chunk_matches(&p, &chunk, &mut slab);
        let matched = ranks[0].resolve(&chunks);
        assert_eq!(&*matched.text.to_bytes(), b"junegunn");
        assert_eq!(matched.orig_text.as_deref().unwrap(), b"junegunn.choi");
        let slots = chunk.token_slots(p.options.revision);
        let cached = slots[0].get().expect("transformed input was not cached");
        assert_eq!(cached[0].prefix_length, trans[0].prefix_length);
        assert_eq!(join_tokens(cached), join_tokens(&trans));
        let m = p.match_item(&chunk.items()[0], true, &mut slab).unwrap();
        assert_eq!(&*matched.text.to_bytes(), b"junegunn");
        assert_eq!(matched.orig_text.as_deref().unwrap(), b"junegunn.choi");
        assert_eq!(m.offsets[0], [0, 5]);
        let transformed = p.transform_input(&chunk.items()[0]);
        assert_eq!(transformed[0].prefix_length, trans[0].prefix_length);
        assert_eq!(join_tokens(&transformed), join_tokens(&trans));
        assert_eq!(&m.positions.unwrap()[..2], &[4, 0]);
    }
}

#[test]
fn cache_key() {
    for (extended, query, expected, cacheable) in [
        (false, "foo !bar", "foo !bar", true),
        (false, "foo | bar !baz", "foo | bar !baz", true),
        (true, "foo  bar  baz", "foo\tbar\tbaz", true),
        (true, "foo !bar", "foo", false),
        (true, "foo !bar   baz", "foo\tbaz", false),
        (true, "foo | bar baz", "baz", false),
        (true, "foo | bar | baz", "", false),
        (true, "foo | bar !baz", "", false),
        (true, "| | foo", "", false),
        (true, "| | | foo", "foo", false),
    ] {
        let p = build(query, true, extended, false, Case::Smart);
        assert_eq!(p.cache_key(), expected, "{query}");
        assert_eq!(p.cacheable(), cacheable, "{query}");
    }
}

#[test]
fn cacheable() {
    for (fuzzy, query, expected, cacheable) in [
        (true, "foo bar", "foo\tbar", true),
        (true, "foo 'bar", "foo\tbar", false),
        (true, "foo !bar", "foo", false),
        (false, "foo bar", "foo\tbar", true),
        (false, "foo 'bar", "foo", false),
        (false, "foo '", "foo", true),
        (false, "foo 'bar", "foo", false),
        (false, "foo !bar", "foo", false),
    ] {
        let p = build(query, fuzzy, true, true, Case::Smart);
        assert_eq!(p.cache_key(), expected, "{query}");
        assert_eq!(p.cacheable(), cacheable, "{query}");
    }
}

#[test]
fn normalization_forms() {
    let nfc = "über";
    let nfd = "u\u{0308}ber";
    let a = "\u{212b}";
    let mut items = vec![nfc, nfd, "uber"];
    let matches = |items: &[&'static str], normalize, fuzzy, extended, query: &str| {
        let p = build(query, fuzzy, extended, normalize, Case::Smart);
        let mut slab = Slab::default();
        items
            .iter()
            .copied()
            .filter(|t| {
                p.match_item(&Item::new(t.as_bytes(), 0), false, &mut slab)
                    .is_some()
            })
            .collect::<Vec<_>>()
    };
    for fuzzy in [true, false] {
        for extended in [true, false] {
            for q in [nfc, nfd] {
                assert_eq!(matches(&items, true, fuzzy, extended, q), [nfc, nfd]);
                assert_eq!(matches(&items, false, fuzzy, extended, q), [q]);
            }
        }
    }
    for q in [
        format!("'{nfc}"),
        format!("^{nfd}"),
        format!("{nfc}$"),
        format!("xyz | {nfd}"),
    ] {
        assert_eq!(matches(&items, true, true, true, &q), [nfc, nfd]);
    }
    items.push(a);
    for extended in [true, false] {
        assert_eq!(matches(&items, true, true, extended, a), [a]);
    }
    for q in [format!("!{nfc}"), format!("!{nfd}")] {
        assert_eq!(matches(&items, true, true, true, &q), ["uber", a]);
    }
}

#[test]
fn normalization_forms_cache() {
    let mut slab = Slab::default();
    for pair in [["über", "u\u{0308}ber"], ["한글", "한글"]] {
        let chunk = Arc::new(Chunk::new(
            (0..CHUNK_SIZE)
                .map(|i| Item::new(pair[i % 2].as_bytes(), i as i32))
                .collect(),
        ));
        let cache = Arc::new(ChunkCache::new());
        let mut q = String::new();
        let mut matches = Vec::new();
        for c in pair[1].chars() {
            q.push(c);
            matches = chunk_matches(
                &Pattern::new(&q, PatternOptions::default(), Arc::clone(&cache)),
                &chunk,
                &mut slab,
            );
        }
        assert_eq!(matches.len(), CHUNK_SIZE);
    }
}

#[test]
fn restore_excluded_with_cached_bitmap() {
    let cache = Arc::new(ChunkCache::new());
    let mut items = vec![Item::default(); CHUNK_SIZE];
    items[0] = Item::new(b"example", 0);
    let chunk = Arc::new(Chunk::new(items));
    let mut slab = Slab::default();
    let previous = Pattern::new(
        "exam",
        PatternOptions {
            normalize: false,
            denylist: HashSet::from([0]),
            ..Default::default()
        },
        Arc::clone(&cache),
    );
    assert!(chunk_matches(&previous, &chunk, &mut slab).is_empty());
    let restored = Pattern::new(
        "example",
        PatternOptions {
            normalize: false,
            ..Default::default()
        },
        cache,
    );
    assert_eq!(chunk_matches(&restored, &chunk, &mut slab).len(), 1);
}

#[test]
fn bitmap_cache_benefit() {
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
    let chunks: Vec<_> = (0..100)
        .map(|ci| {
            Arc::new(Chunk::new(
                (0..CHUNK_SIZE)
                    .map(|i| {
                        let idx = ci * CHUNK_SIZE + i;
                        Item::new(words[idx % words.len()].as_bytes(), idx as i32)
                    })
                    .collect(),
            ))
        })
        .collect();
    let queries = ["s", "se", "ser", "serv", "servi"];
    let options = PatternOptions {
        normalize: false,
        ..Default::default()
    };
    let mut slab = Slab::default();
    let mut populate = |cache: &Arc<ChunkCache>| {
        for q in queries {
            let p = Pattern::new(q, options.clone(), Arc::clone(cache));
            for c in &chunks {
                chunk_matches(&p, c, &mut slab);
            }
        }
    };
    let cache = Arc::new(ChunkCache::new());
    populate(&cache);
    cache.clear();
    let cache = Arc::new(ChunkCache::new());
    populate(&cache);
    for q in queries {
        let cached = Pattern::new(q, options.clone(), Arc::clone(&cache));
        let fresh = Pattern::new(q, options.clone(), Arc::default());
        let (mut a, mut b) = (0, 0);
        for c in &chunks {
            a += chunk_matches(&cached, c, &mut slab).len();
            b += chunk_matches(&fresh, c, &mut slab).len();
        }
        assert_eq!(a, b, "{q}");
    }
}

#[test]
fn ascii_candidate_bitmap_respects_record_and_word_boundaries() {
    use sif_util::chars::TextArena;

    let mut bytes = Vec::new();
    let ranges: Vec<_> = (0..CHUNK_SIZE)
        .map(|i| {
            let start = bytes.len();
            bytes.extend_from_slice(match i {
                30 => b"Z-other-a-suffix",
                63 | 64 => b"zaz",
                69 => b"just z",
                _ => b"ordinary input",
            });
            let end = bytes.len();
            // The iterator must not admit a hit exactly at the end of a record.
            bytes.push(if matches!(i, 69 | 70) { b'z' } else { 0 });
            start..end
        })
        .collect();
    let arena = TextArena::new(&bytes);
    let chunk = Arc::new(Chunk::new(
        ranges
            .into_iter()
            .map(|range| Item {
                text: arena.view(range),
                ..Item::default()
            })
            .collect(),
    ));
    for (query, expected) in [
        ("za", vec![30, 63, 64]),
        ("zz", vec![63, 64]),
        ("z", vec![30, 63, 64, 69]),
        ("zq", Vec::new()),
    ] {
        let p = build(query, true, true, false, Case::Ignore);
        let bits = ascii_batch_candidates(&chunk, &p.term_sets[0][0]).unwrap();
        let admitted: Vec<_> = (0..CHUNK_SIZE)
            .filter(|&i| bits[i / 64] & (1u64 << (i % 64)) != 0)
            .collect();
        assert_eq!(admitted, expected, "{query}");
        let mut slab = Slab::unbounded();
        let hits = chunk_matches(&p, &chunk, &mut slab);
        assert_eq!(
            hits.iter().map(|hit| hit.item as usize).collect::<Vec<_>>(),
            expected,
            "{query}"
        );
        #[cfg(feature = "profiling")]
        {
            assert_eq!(slab.scan_counters.chunks_scanned, 1);
            assert_eq!(
                slab.scan_counters.prefilter_rejected,
                CHUNK_SIZE - expected.len()
            );
            assert_eq!(slab.scan_counters.candidates_scored, expected.len());
            let first_len = hits.len();
            let mut hits = hits;
            p.match_chunk(&chunk, 0, &mut slab, &mut hits, || false);
            assert_eq!(hits[..first_len], hits[first_len..]);
            assert_eq!(slab.scan_counters.candidates_scored, 2 * expected.len());
            assert_eq!(
                slab.scan_counters.chunks_skipped_by_cache,
                usize::from(expected.is_empty())
            );
        }
    }
}

/// Records the batch filter admits, or `None` if it leaves the run to the scorer.
fn batch_admits(records: &[&str], offset: usize, query: &str) -> Option<Vec<usize>> {
    let mut bytes = vec![b'#'; offset];
    let ranges: Vec<_> = records
        .iter()
        .map(|record| {
            let start = bytes.len();
            bytes.extend_from_slice(record.as_bytes());
            bytes.push(0);
            start..start + record.len()
        })
        .collect();
    let arena = sif_util::chars::TextArena::new(&bytes);
    let chunk = Chunk::new(
        ranges
            .into_iter()
            .map(|range| Item {
                text: arena.view(range),
                ..Item::default()
            })
            .collect(),
    );
    let p = build(query, true, true, false, Case::Ignore);
    let bits = ascii_batch_candidates(&chunk, &p.term_sets[0][0])?;
    Some(
        (0..records.len())
            .filter(|&i| bits[i / 64] & (1u64 << (i % 64)) != 0)
            .collect(),
    )
}

#[test]
fn ascii_batch_filter_consumes_each_matched_byte_once() {
    let mut records = ["ordinary"; 20];
    records[3] = "xxazxxxx";
    records[5] = "xzaxxxxx";
    for offset in [0, 10] {
        for (query, expected) in [("za", vec![5]), ("zza", vec![]), ("zaa", vec![])] {
            assert_eq!(
                batch_admits(&records, offset, query),
                Some(expected),
                "{query} at {offset}"
            );
        }
    }
}

#[test]
fn ascii_batch_filter_skips_short_and_dense_runs() {
    // Sixteen records and their separators: 127 bytes, then 128.
    let mut records = ["ordinar"; 16];
    assert_eq!(batch_admits(&records, 0, "za"), None);
    records[15] = "ordinary";
    assert_eq!(batch_admits(&records, 0, "za"), Some(vec![]));

    let dense = ["zordinary"; 20];
    assert_eq!(batch_admits(&dense, 0, "za"), None);
    assert_eq!(batch_admits(&dense, 0, "z"), None);
    // Repeated bytes are counted in the same pass, so density does not matter.
    assert_eq!(batch_admits(&dense, 0, "zz"), Some(vec![]));
}
