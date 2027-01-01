use super::{tests::random, *};
use sif_util::chars::to_chars;

const EQUIV_ALPHABET: [u8; 6] = *b"aB/1_ ";

fn compare_fast_path(
    scheme: &Scheme,
    text: &Chars,
    query: Query<'_>,
    disable: Disable,
    slab: &mut Slab,
) {
    let general = fuzzy_match_v2_inner(scheme, query, text, slab, disable);
    let fast = fuzzy_match_v2_inner(scheme, query, text, slab, Disable::default());
    assert_eq!(
        general,
        fast,
        "item={:?} pattern={:?} cs={} norm={} fwd={} wp={}",
        text.to_str(),
        query.pattern,
        query.case_sensitive,
        query.normalize,
        query.forward,
        query.with_pos
    );
}

fn lower_pattern(pat: &[char], case_sensitive: bool) -> Vec<char> {
    pat.iter()
        .map(|c| {
            if case_sensitive {
                *c
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

fn enumerate(len: usize, mut n: usize, buf: &mut [u8]) {
    for byte in &mut buf[..len] {
        *byte = EQUIV_ALPHABET[n % EQUIV_ALPHABET.len()];
        n /= EQUIV_ALPHABET.len();
    }
}

fn run_exhaustive(pattern_len: u32, max_len: u32, disable: Disable) {
    let base = EQUIV_ALPHABET.len();
    let pats: Vec<_> = (0..base.pow(pattern_len))
        .map(|i| {
            let mut buf = [0; 2];
            enumerate(pattern_len as usize, i, &mut buf);
            let p: Vec<_> = buf[..pattern_len as usize]
                .iter()
                .copied()
                .map(char::from)
                .collect();
            [lower_pattern(&p, false), p]
        })
        .collect();
    std::thread::scope(|scope| {
        for shard in 0..3 {
            let pats = &pats;
            scope.spawn(move || {
                let scheme = Scheme::default();
                let mut slab = Slab::default();
                for len in 0..=max_len {
                    for i in (shard..base.pow(len)).step_by(3) {
                        let mut buf = [0; 6];
                        enumerate(len as usize, i, &mut buf);
                        let chars = to_chars(&buf[..len as usize]);
                        for case_sensitive in [false, true] {
                            for forward in [true, false] {
                                for with_pos in [false, true] {
                                    for p in pats {
                                        let query = Query {
                                            case_sensitive,
                                            normalize: false,
                                            forward,
                                            with_pos,
                                            pattern: &p[usize::from(case_sensitive)],
                                        };
                                        compare_fast_path(
                                            &scheme, &chars, query, disable, &mut slab,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            });
        }
    });
}

#[test]
fn test_fuzzy_match_v2_single_exhaustive() {
    run_exhaustive(
        1,
        6,
        Disable {
            single: true,
            ..Disable::default()
        },
    );
}

#[test]
fn test_fuzzy_match_v2_two_exhaustive() {
    run_exhaustive(
        2,
        6,
        Disable {
            two: true,
            ..Disable::default()
        },
    );
}

fn fuzz_fast_path(pat_len: usize, disable: Disable) {
    let scheme = Scheme::default();
    let mut slab = Slab::new(200 * 1024, 4096);
    let mut check = |input: &[u8], pat: &[char]| {
        if pat.len() != pat_len || !pat.iter().all(char::is_ascii) || !input.is_ascii() {
            return;
        }
        let text = to_chars(input);
        for case_sensitive in [false, true] {
            let pattern = lower_pattern(pat, case_sensitive);
            for normalize in [false, true] {
                for forward in [true, false] {
                    for with_pos in [false, true] {
                        let query = Query {
                            case_sensitive,
                            normalize,
                            forward,
                            with_pos,
                            pattern: &pattern,
                        };
                        compare_fast_path(&scheme, &text, query, disable, &mut slab);
                    }
                }
            }
        }
    };
    let inputs = [
        "core_color/view/server.txt",
        "a                        b",
        "XyZ/123_abc.def",
        "aaaaaaaaaaaaaaaaaaaaaaaa",
    ];
    let seed_pats = if pat_len == 1 {
        ["c", "a", "/"].as_slice()
    } else {
        ["co", "ab", "z1", "aa"].as_slice()
    };
    for input in inputs {
        for p in seed_pats {
            check(input.as_bytes(), &p.chars().collect::<Vec<_>>());
        }
    }
    let mut rng = random(usize::BITS as u64 + pat_len as u64);
    for _ in 0..10_000 {
        let pat: Vec<_> = (0..pat_len).map(|_| char::from(rng(128) as u8)).collect();
        let bytes: Vec<_> = (0..rng(1024)).map(|_| rng(128) as u8).collect();
        check(&bytes, &pat);
    }
}

#[test]
fn fuzz_fuzzy_match_v2_single() {
    fuzz_fast_path(
        1,
        Disable {
            single: true,
            ..Disable::default()
        },
    );
}

#[test]
fn fuzz_fuzzy_match_v2_two() {
    fuzz_fast_path(
        2,
        Disable {
            two: true,
            ..Disable::default()
        },
    );
}
