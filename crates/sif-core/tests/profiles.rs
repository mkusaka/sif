//! Cost budgets for the main paths: allocations per record are exact, CPU shares are sampled.
//! See "Profile assertions" in docs/testing.md.

use std::sync::Arc;

use profile_assert::{Counting, Profile};
use sif_core::{
    Chunk, Delimiter, Item,
    chunklist::{CHUNK_SIZE, Chunks},
    filter::ItemBuilder,
    matcher::{MatchRequest, Scanner},
    options::{NthTransform, parse_options},
    parse_range,
    pattern::{Pattern, PatternOptions},
};

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const RECORDS: usize = 20 * CHUNK_SIZE;
const SAMPLES: usize = 400;

fn records(corpus: &str) -> Vec<String> {
    (0..RECORDS)
        .map(|i| match corpus {
            "paths" => format!("src/module{}/component_{i}/main.test.rs", i % 97),
            "mixed" => format!("src/módulo{}/コンポーネント_{i}/main.test.rs", i % 97),
            "cjk" => format!("東京都港区/日本語の文書/第{i}号/検索対象のファイル"),
            "ansi" => format!("\x1b[3{}msrc/module\x1b[0m/component_{i}/main.rs", i % 8),
            "fields" => format!("{i}\tsrc/module{}/main.rs\tfoo bar\tlast", i % 97),
            _ => unreachable!(),
        })
        .collect()
}

fn build(records: &[String], ansi: bool, with_nth: Option<&str>) -> Chunks {
    let delimiter = Delimiter::Literal(b"\t".to_vec());
    let transform: Option<NthTransform> = with_nth.map(|template| {
        let options = parse_options(false, &[format!("--with-nth={template}")]).unwrap();
        options.with_nth.unwrap()(&delimiter)
    });
    let mut builder = ItemBuilder::new(ansi, delimiter, transform);
    records
        .chunks(CHUNK_SIZE)
        .map(|chunk| {
            Arc::new(Chunk::new(
                chunk.iter().map(|r| builder.build(r.as_bytes())).collect(),
            ))
        })
        .collect()
}

fn scan(corpus: &str, query: &str, nth: Option<&str>) -> Profile {
    let chunks = build(&records(corpus), corpus == "ansi", None);
    let options = PatternOptions {
        cacheable: false,
        nth: nth
            .map(|n| vec![parse_range(n).unwrap()])
            .unwrap_or_default(),
        delimiter: Delimiter::Literal(b"\t".to_vec()),
        ..PatternOptions::default()
    };
    let pattern = Arc::new(Pattern::new(query, options, Arc::default()));
    let request = MatchRequest::new(chunks, pattern, true);
    let mut scanner = Scanner::new(false, 1);
    Profile::of(SAMPLES, || scanner.scan(&request))
}

/// A scan allocates result vectors and sort buffers, never for a record.
const SCAN: u64 = 40;

fn per_record(allocations: u64) -> u64 {
    allocations * RECORDS as u64 + 100
}

#[test]
#[ignore = "profiles an optimized build"]
fn scans_do_not_allocate_per_record() {
    for (corpus, query) in [
        ("paths", "main"),
        ("paths", "zq"),
        ("paths", "'main"),
        ("mixed", "main"),
        ("cjk", "日本"),
    ] {
        scan(corpus, query, None).allocates_at_most(SCAN);
    }
    scan("fields", "main", Some("2")).allocates_at_most(SCAN);
}

#[test]
#[ignore = "profiles an optimized build"]
fn classes_of_common_text_are_looked_up_without_a_search() {
    for (corpus, query) in [("mixed", "main"), ("cjk", "日本"), ("cjk", "'検索")] {
        scan(corpus, query, None)
            .spends_at_most(0.02, "search_category|unicode_category|interval_entry");
    }
}

#[test]
#[ignore = "profiles an optimized build"]
fn decoded_nth_allocates_only_spans_and_selected_text() {
    let items: Vec<_> = (0..RECORDS)
        .map(|i| Item::new(format!("café/かな{i}\t日本語\ttail").as_bytes(), i as i32))
        .collect();
    let pattern = Pattern::new(
        "日本",
        PatternOptions {
            nth: vec![parse_range("2").unwrap()],
            delimiter: Delimiter::Literal(b"\t".to_vec()),
            ..PatternOptions::default()
        },
        Arc::default(),
    );
    Profile::of(SAMPLES, || {
        for item in &items {
            std::hint::black_box(pattern.transform_input(item));
        }
    })
    .allocates_at_most(per_record(3));
}

#[test]
#[ignore = "profiles an optimized build"]
fn exact_matching_does_not_dispatch_on_the_representation() {
    for (corpus, query) in [("paths", "'main"), ("mixed", "'main"), ("cjk", "'検索")] {
        scan(corpus, query, None).spends_at_most(0.03, "^(sif_util::chars::Chars::)?get$");
    }
}

#[test]
#[ignore = "profiles an optimized build"]
fn building_records_stays_within_its_allocations() {
    for (corpus, ansi, with_nth, allocations) in [
        ("paths", false, None, 1),
        ("mixed", false, None, 1),
        ("cjk", false, None, 1),
        // One owned text per record, and one Arc for styled spans when present.
        ("paths", true, None, 1),
        ("ansi", true, None, 2),
        // Two for the retained record, one for the final text. The field vector
        // and template output buffer are reused; fields share the retained record.
        ("fields", false, Some("{2} {1}"), 3),
    ] {
        let records = records(corpus);
        let profile = Profile::of(SAMPLES, || build(&records, ansi, with_nth));
        profile.allocates_at_most(per_record(allocations));
    }
}
