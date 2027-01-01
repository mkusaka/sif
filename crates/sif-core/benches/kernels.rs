use std::{fs::File, hint::black_box, io, sync::Arc, time::Duration};

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use sif_algo::{
    Algo, Scheme, equal_match, exact_match_boundary, exact_match_naive, fuzzy_match_v1,
    fuzzy_match_v2, prefix_match, suffix_match,
};
use sif_core::{
    Chunk, Delimiter, Item, Merger, Range, RankedItem, Revision,
    ansi::extract_color,
    chunklist::Chunks,
    result::radix_sort_results,
    terminal::bench_support::ListKernel,
    tokenizer::{join_tokens, tokenize, transform},
};
use sif_tui::{ColorTheme, Palette, light::LightRenderer};
use sif_util::{chars::to_chars, slab::Slab, string_width};

fn matchers(c: &mut Criterion) {
    let algorithms: [(&str, Algo); 7] = [
        ("v1", fuzzy_match_v1),
        ("v2", fuzzy_match_v2),
        ("exact", exact_match_naive),
        ("boundary", exact_match_boundary),
        ("prefix", prefix_match),
        ("suffix", suffix_match),
        ("equal", equal_match),
    ];
    let scheme = Scheme::new("default").unwrap();
    let cases = [
        (
            "ascii",
            b"main src/components/fuzzy_match.rs main".to_vec(),
            "main",
        ),
        (
            "folded",
            "main résumé/Crème/ﬁnd.rs main".as_bytes().to_vec(),
            "main",
        ),
        ("cjk", "東京 大阪🧑‍💻 東京".as_bytes().to_vec(), "東京"),
        (
            "invalid",
            b"main directory/\xff/entry main".to_vec(),
            "main",
        ),
        (
            "long",
            format!("main {} main", "a/b/c/aaaa.rs ".repeat(100)).into_bytes(),
            "main",
        ),
        ("miss", b"source/components/select.rs".to_vec(), "zxq"),
    ];
    let mut group = c.benchmark_group("matcher");
    for (class, bytes, pattern) in &cases {
        let input = to_chars(bytes);
        group.throughput(Throughput::Bytes(bytes.len() as u64));
        for (name, algo) in algorithms {
            let query: Vec<_> = if name == "equal" && *class != "miss" {
                input.to_str().chars().collect()
            } else {
                pattern.chars().collect()
            };
            let mut slab = Slab::default();
            group.bench_function(BenchmarkId::new(name, class), |b| {
                b.iter(|| {
                    black_box(algo(
                        &scheme,
                        true,
                        false,
                        true,
                        black_box(&input),
                        black_box(&query),
                        false,
                        &mut slab,
                    ))
                });
            });
        }
    }
    group.finish();
    let mut group = c.benchmark_group("chars");
    for (name, input, _) in &cases {
        group.throughput(Throughput::Bytes(input.len() as u64));
        group.bench_function(*name, |b| b.iter(|| black_box(to_chars(black_box(input)))));
    }
    group.finish();
}

fn text(c: &mut Criterion) {
    let plain = "one résumé 東京 three last field".as_bytes();
    let escapes = b"\x1b[32mgreen\x1b[0m plain \x1b[1;38;2;30;60;90mbold\x1b[0m\x1b[K";
    for (class, bytes) in [("plain", plain), ("sgr", escapes.as_slice())] {
        c.bench_function(&format!("ansi/{class}"), |b| {
            b.iter(|| black_box(extract_color(black_box(bytes), None, None)));
        });
    }
    let ranges = [Range::new(2, 3), Range::new(-1, -1)];
    for (name, delim) in [
        ("awk", Delimiter::Awk),
        ("literal", Delimiter::Literal(" ".into())),
        (
            "regex",
            Delimiter::Regex(regex::bytes::Regex::new(r"[ \t]+").unwrap()),
        ),
    ] {
        let tokens = tokenize(plain, &delim);
        c.bench_function(&format!("tokenize/{name}"), |b| {
            b.iter(|| black_box(tokenize(black_box(plain), black_box(&delim))));
        });
        c.bench_function(&format!("nth/{name}"), |b| {
            b.iter(|| {
                black_box(join_tokens(&transform(
                    black_box(&tokens),
                    black_box(&ranges),
                )))
            });
        });
    }
    let wide = "tabs\there and 東京🧑‍💻 e\u{301} ".repeat(30);
    let line = ListKernel::new(plain, false);
    let wrapped = ListKernel::new(wide.as_bytes(), true);
    c.bench_function("width/graphemes", |b| {
        b.iter(|| black_box(string_width(black_box(&wide))))
    });
    c.bench_function("wrap/graphemes", |b| b.iter(|| black_box(wrapped.wrap())));
    c.bench_function("list_row/sink", |b| b.iter(|| line.render()));
    c.bench_function("list_wrapped/sink", |b| b.iter(|| wrapped.render()));
    c.bench_function("placeholder/quoted_nth", |b| {
        b.iter(|| black_box(line.expand()))
    });
}

fn keys(c: &mut Criterion) {
    let (_, mut input) = LightRenderer::with_output(
        File::open("/dev/null").unwrap(),
        Box::new(io::sink()),
        ColorTheme::default(),
        Palette::default(),
        false,
        8,
        false,
        true,
        Box::new(|height| height),
    );
    let mut group = c.benchmark_group("key");
    for (class, frame) in [
        ("ascii", b"a".as_slice()),
        ("utf8", "東".as_bytes()),
        ("control", b"\x15"),
        ("csi", b"\x1b[1;5B"),
        ("paste_start", b"\x1b[200~"),
    ] {
        group.bench_function(class, |b| {
            b.iter(|| black_box(input.bench_parse(black_box(frame))))
        });
    }
    group.finish();
}

fn ordering(c: &mut Criterion) {
    const CHUNKS: usize = 16;
    const ROWS: usize = 1024;
    let chunks: Chunks = (0..CHUNKS)
        .map(|chunk| {
            Arc::new(Chunk::new(
                (0..ROWS)
                    .map(|i| Item::new(b"matching row", (chunk * ROWS + i) as i32))
                    .collect(),
            ))
        })
        .collect();
    let ranks: Vec<_> = (0..CHUNKS * ROWS)
        .map(|i| {
            let key = (i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            RankedItem {
                chunk: (i / ROWS) as u32,
                item: (i % ROWS) as u32,
                points: std::array::from_fn(|j| (key >> (j * 16)) as u16),
            }
        })
        .collect();
    let mut group = c.benchmark_group("ordering");
    group.throughput(Throughput::Elements(ranks.len() as u64));
    let mut scratch = Vec::new();
    group.bench_function("radix_sort", |b| {
        b.iter_batched_ref(
            || ranks.clone(),
            |input| {
                radix_sort_results(black_box(input), false, &mut scratch);
            },
            BatchSize::SmallInput,
        );
    });
    let lists: Vec<_> = ranks
        .chunks(ROWS)
        .map(|chunk| {
            let mut sorted = chunk.to_vec();
            radix_sort_results(&mut sorted, false, &mut scratch);
            sorted
        })
        .collect();
    for (name, limit) in [("full_drain", ranks.len()), ("first_page", 24)] {
        group.throughput(Throughput::Elements(limit as u64));
        group.bench_function(name, |b| {
            b.iter_batched_ref(
                || {
                    Merger::from_lists(
                        Arc::clone(&chunks),
                        lists.clone(),
                        true,
                        false,
                        Revision::default(),
                    )
                },
                |merger| {
                    for item in merger.iter().take(limit) {
                        black_box(item);
                    }
                },
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

criterion_group! {
    name = kernels;
    config = Criterion::default()
        .warm_up_time(Duration::from_millis(200))
        .measurement_time(Duration::from_millis(500))
        .sample_size(20);
    targets = matchers, text, keys, ordering
}
criterion_main!(kernels);
