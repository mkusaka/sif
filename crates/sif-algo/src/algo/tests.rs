use super::*;
use crate::kernels::{
    BONUS_CAMEL_123, BONUS_CONSECUTIVE, BONUS_FIRST_CHAR_MULTIPLIER, BONUS_NON_WORD,
    SCORE_GAP_EXTENSION, SCORE_GAP_START, SCORE_MATCH, V2_MAX_PATTERN, first_match_score,
    first_row, gap, matrix_index, score_cell,
};
use sif_util::chars::to_chars;

const WHITE: i16 = BONUS_BOUNDARY + 2;
const DELIMITER: i16 = BONUS_BOUNDARY + 1;

#[test]
fn scoring_kernels_cover_gap_chunk_and_row_limits() {
    let mut in_gap = false;
    assert_eq!(gap(false, 1), -2);
    assert_eq!(gap(true, 1), 0);
    assert_eq!(first_match_score(MAX_BONUS), 36);
    assert_eq!(first_row(true, 0, MAX_BONUS, &mut in_gap), (36, 1));
    assert_eq!(first_row(false, 36, 0, &mut in_gap), (33, 0));
    assert!(in_gap);
    assert_eq!(first_row(false, 33, 0, &mut in_gap), (32, 0));
    assert_eq!(first_row(false, 0, 0, &mut in_gap), (0, 0));
    assert_eq!(first_row(true, 0, 0, &mut in_gap), (16, 1));
    assert!(!in_gap);

    let (mut score, mut length) = (36, 1);
    for row in 2..=V2_MAX_PATTERN {
        (score, length) = score_cell(true, (score, length), 0, |_| MAX_BONUS, 0, &mut in_gap);
        assert_eq!(i32::from(score), 10 + 26 * row as i32);
        assert_eq!(length as usize, row);
        assert!(!in_gap);
    }
    // An improved boundary resets the chunk; equal scores favor the hit.
    assert_eq!(
        score_cell(true, (20, 1), 10, |_| 4, 49, &mut in_gap),
        (46, 1)
    );
    assert!(!in_gap);
    assert_eq!(
        score_cell(true, (20, 1), 10, |_| 4, 50, &mut in_gap),
        (47, 0)
    );
    assert!(in_gap);
    assert_eq!(
        score_cell(false, (20, 1), 10, |_| panic!(), 1, &mut in_gap),
        (0, 0)
    );
}

#[test]
fn matrix_offsets_cover_rectangular_storage_without_aliasing() {
    let (f0, rows, width) = (7, 3, 5);
    let indexes: Vec<_> = (0..rows)
        .flat_map(|row| (f0..f0 + width).map(move |col| matrix_index(row, width, col, f0)))
        .collect();
    assert_eq!(indexes, (0..rows * width).collect::<Vec<_>>());
}

fn assert_match(
    matcher: Algo,
    case_sensitive: bool,
    forward: bool,
    input: &str,
    pattern: &str,
    start: isize,
    end: isize,
    score: i16,
) {
    assert_match2(
        matcher,
        case_sensitive,
        false,
        forward,
        input,
        pattern,
        start,
        end,
        score,
    );
}

fn assert_match2(
    matcher: Algo,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    input: &str,
    pattern: &str,
    start: isize,
    end: isize,
    score: i16,
) {
    let pat: Vec<_> = pattern
        .chars()
        .map(|c| if case_sensitive { c } else { to_lower(c) })
        .collect();
    let result = matcher(
        &Scheme::default(),
        case_sensitive,
        normalize,
        forward,
        &to_chars(input),
        &pat,
        true,
        &mut Slab::unbounded(),
    );
    let (s, e, actual_score) = match result {
        None => (-1, -1, 0),
        Some((m, Some(mut pos))) if !pos.is_empty() => {
            pos.sort_unstable();
            (pos[0] as isize, (pos[pos.len() - 1] + 1) as isize, m.score)
        }
        Some((m, _)) => (m.start as isize, m.end as isize, m.score),
    };
    assert_eq!(s, start, "start: {input:?} / {pattern:?}");
    assert_eq!(e, end, "end: {input:?} / {pattern:?}");
    assert_eq!(
        actual_score,
        i32::from(score),
        "score: {input:?} / {pattern:?}"
    );
}

#[test]
fn test_fuzzy_match() {
    for matcher in [fuzzy_match_v1 as Algo, fuzzy_match_v2] {
        for forward in [true, false] {
            assert_match(
                matcher,
                false,
                forward,
                "fooBarbaz1",
                "oBZ",
                2,
                9,
                SCORE_MATCH * 3 + BONUS_CAMEL_123 + SCORE_GAP_START + SCORE_GAP_EXTENSION * 3,
            );
            assert_match(
                matcher,
                false,
                forward,
                "foo bar baz",
                "fbb",
                0,
                9,
                SCORE_MATCH * 3
                    + WHITE * BONUS_FIRST_CHAR_MULTIPLIER
                    + WHITE * 2
                    + 2 * SCORE_GAP_START
                    + 4 * SCORE_GAP_EXTENSION,
            );
            assert_match(
                matcher,
                false,
                forward,
                "/AutomatorDocument.icns",
                "rdoc",
                9,
                13,
                SCORE_MATCH * 4 + BONUS_CAMEL_123 + BONUS_CONSECUTIVE * 2,
            );
            assert_match(
                matcher,
                false,
                forward,
                "/man1/zshcompctl.1",
                "zshc",
                6,
                10,
                SCORE_MATCH * 4 + DELIMITER * BONUS_FIRST_CHAR_MULTIPLIER + DELIMITER * 3,
            );
            assert_match(
                matcher,
                false,
                forward,
                "/.oh-my-zsh/cache",
                "zshc",
                8,
                13,
                SCORE_MATCH * 4
                    + BONUS_BOUNDARY * BONUS_FIRST_CHAR_MULTIPLIER
                    + BONUS_BOUNDARY * 2
                    + SCORE_GAP_START
                    + DELIMITER,
            );
            // Non-word character at start of input is treated as a strong boundary
            assert_match(
                matcher,
                false,
                forward,
                ".vimrc",
                ".vimrc",
                0,
                6,
                SCORE_MATCH * 6 + WHITE * (BONUS_FIRST_CHAR_MULTIPLIER + 5),
            );
            // Non-word character right after a delimiter inherits the delimiter boundary
            assert_match(
                matcher,
                false,
                forward,
                "/.vimrc",
                ".vimrc",
                1,
                7,
                SCORE_MATCH * 6 + DELIMITER * (BONUS_FIRST_CHAR_MULTIPLIER + 5),
            );
            // Non-word character in the middle of a word stays at BONUS_NON_WORD
            assert_match(
                matcher,
                false,
                forward,
                "a.vimrc",
                ".vimrc",
                1,
                7,
                SCORE_MATCH * 6 + BONUS_BOUNDARY * (BONUS_FIRST_CHAR_MULTIPLIER + 5),
            );
            assert_match(
                matcher,
                false,
                forward,
                "ab0123 456",
                "12356",
                3,
                10,
                SCORE_MATCH * 5 + BONUS_CONSECUTIVE * 3 + SCORE_GAP_START + SCORE_GAP_EXTENSION,
            );
            assert_match(
                matcher,
                false,
                forward,
                "abc123 456",
                "12356",
                3,
                10,
                SCORE_MATCH * 5
                    + BONUS_CAMEL_123 * BONUS_FIRST_CHAR_MULTIPLIER
                    + BONUS_CAMEL_123 * 2
                    + BONUS_CONSECUTIVE
                    + SCORE_GAP_START
                    + SCORE_GAP_EXTENSION,
            );
            assert_match(
                matcher,
                false,
                forward,
                "foo/bar/baz",
                "fbb",
                0,
                9,
                SCORE_MATCH * 3
                    + WHITE * BONUS_FIRST_CHAR_MULTIPLIER
                    + DELIMITER * 2
                    + 2 * SCORE_GAP_START
                    + 4 * SCORE_GAP_EXTENSION,
            );
            assert_match(
                matcher,
                false,
                forward,
                "fooBarBaz",
                "fbb",
                0,
                7,
                SCORE_MATCH * 3
                    + WHITE * BONUS_FIRST_CHAR_MULTIPLIER
                    + BONUS_CAMEL_123 * 2
                    + 2 * SCORE_GAP_START
                    + 2 * SCORE_GAP_EXTENSION,
            );
            assert_match(
                matcher,
                false,
                forward,
                "foo barbaz",
                "fbb",
                0,
                8,
                SCORE_MATCH * 3
                    + WHITE * BONUS_FIRST_CHAR_MULTIPLIER
                    + WHITE
                    + SCORE_GAP_START * 2
                    + SCORE_GAP_EXTENSION * 3,
            );
            assert_match(
                matcher,
                false,
                forward,
                "fooBar Baz",
                "foob",
                0,
                4,
                SCORE_MATCH * 4 + WHITE * BONUS_FIRST_CHAR_MULTIPLIER + WHITE * 3,
            );
            assert_match(
                matcher,
                false,
                forward,
                "xFoo-Bar Baz",
                "foo-b",
                1,
                6,
                SCORE_MATCH * 5
                    + BONUS_CAMEL_123 * BONUS_FIRST_CHAR_MULTIPLIER
                    + BONUS_CAMEL_123 * 2
                    + BONUS_NON_WORD
                    + BONUS_BOUNDARY,
            );

            assert_match(
                matcher,
                true,
                forward,
                "fooBarbaz",
                "oBz",
                2,
                9,
                SCORE_MATCH * 3 + BONUS_CAMEL_123 + SCORE_GAP_START + SCORE_GAP_EXTENSION * 3,
            );
            assert_match(
                matcher,
                true,
                forward,
                "Foo/Bar/Baz",
                "FBB",
                0,
                9,
                SCORE_MATCH * 3
                    + WHITE * BONUS_FIRST_CHAR_MULTIPLIER
                    + DELIMITER * 2
                    + SCORE_GAP_START * 2
                    + SCORE_GAP_EXTENSION * 4,
            );
            assert_match(
                matcher,
                true,
                forward,
                "FooBarBaz",
                "FBB",
                0,
                7,
                SCORE_MATCH * 3
                    + WHITE * BONUS_FIRST_CHAR_MULTIPLIER
                    + BONUS_CAMEL_123 * 2
                    + SCORE_GAP_START * 2
                    + SCORE_GAP_EXTENSION * 2,
            );
            assert_match(
                matcher,
                true,
                forward,
                "FooBar Baz",
                "FooB",
                0,
                4,
                SCORE_MATCH * 4
                    + WHITE * BONUS_FIRST_CHAR_MULTIPLIER
                    + WHITE * 2
                    + BONUS_CAMEL_123.max(WHITE),
            );

            // Consecutive bonus updated
            assert_match(
                matcher,
                true,
                forward,
                "foo-bar",
                "o-ba",
                2,
                6,
                SCORE_MATCH * 4 + BONUS_BOUNDARY * 3,
            );

            // Non-match
            assert_match(matcher, true, forward, "fooBarbaz", "oBZ", -1, -1, 0);
            assert_match(matcher, true, forward, "Foo Bar Baz", "fbb", -1, -1, 0);
            assert_match(matcher, true, forward, "fooBarbaz", "fooBarbazz", -1, -1, 0);
        }
    }
}

#[test]
fn test_fuzzy_match_backward() {
    assert_match(
        fuzzy_match_v1,
        false,
        true,
        "foobar fb",
        "fb",
        0,
        4,
        SCORE_MATCH * 2
            + WHITE * BONUS_FIRST_CHAR_MULTIPLIER
            + SCORE_GAP_START
            + SCORE_GAP_EXTENSION,
    );
    assert_match(
        fuzzy_match_v1,
        false,
        false,
        "foobar fb",
        "fb",
        7,
        9,
        SCORE_MATCH * 2 + WHITE * BONUS_FIRST_CHAR_MULTIPLIER + WHITE,
    );
}

#[test]
fn test_exact_match_naive() {
    for dir in [true, false] {
        assert_match(exact_match_naive, true, dir, "fooBarbaz", "oBA", -1, -1, 0);
        assert_match(
            exact_match_naive,
            true,
            dir,
            "fooBarbaz",
            "fooBarbazz",
            -1,
            -1,
            0,
        );

        assert_match(
            exact_match_naive,
            false,
            dir,
            "fooBarbaz",
            "oBA",
            2,
            5,
            SCORE_MATCH * 3 + BONUS_CAMEL_123 + BONUS_CONSECUTIVE,
        );
        assert_match(
            exact_match_naive,
            false,
            dir,
            "/AutomatorDocument.icns",
            "rdoc",
            9,
            13,
            SCORE_MATCH * 4 + BONUS_CAMEL_123 + BONUS_CONSECUTIVE * 2,
        );
        assert_match(
            exact_match_naive,
            false,
            dir,
            "/man1/zshcompctl.1",
            "zshc",
            6,
            10,
            SCORE_MATCH * 4 + DELIMITER * (BONUS_FIRST_CHAR_MULTIPLIER + 3),
        );
        assert_match(
            exact_match_naive,
            false,
            dir,
            "/.oh-my-zsh/cache",
            "zsh/c",
            8,
            13,
            SCORE_MATCH * 5 + BONUS_BOUNDARY * (BONUS_FIRST_CHAR_MULTIPLIER + 3) + DELIMITER,
        );
    }
}

#[test]
fn test_exact_match_naive_backward() {
    assert_match(
        exact_match_naive,
        false,
        true,
        "foobar foob",
        "oo",
        1,
        3,
        SCORE_MATCH * 2 + BONUS_CONSECUTIVE,
    );
    assert_match(
        exact_match_naive,
        false,
        false,
        "foobar foob",
        "oo",
        8,
        10,
        SCORE_MATCH * 2 + BONUS_CONSECUTIVE,
    );
}

#[test]
fn test_prefix_match() {
    let score = SCORE_MATCH * 3 + WHITE * BONUS_FIRST_CHAR_MULTIPLIER + WHITE * 2;
    for dir in [true, false] {
        assert_match(prefix_match, true, dir, "fooBarbaz", "Foo", -1, -1, 0);
        assert_match(prefix_match, false, dir, "fooBarBaz", "baz", -1, -1, 0);
        assert_match(prefix_match, false, dir, "fooBarbaz", "Foo", 0, 3, score);
        assert_match(prefix_match, false, dir, "foOBarBaZ", "foo", 0, 3, score);
        assert_match(prefix_match, false, dir, "f-oBarbaz", "f-o", 0, 3, score);

        assert_match(prefix_match, false, dir, " fooBar", "foo", 1, 4, score);
        assert_match(prefix_match, false, dir, " fooBar", " fo", 0, 3, score);
        assert_match(prefix_match, false, dir, "     fo", "foo", -1, -1, 0);
    }
}

#[test]
fn test_suffix_match() {
    for dir in [true, false] {
        assert_match(suffix_match, true, dir, "fooBarbaz", "Baz", -1, -1, 0);
        assert_match(suffix_match, false, dir, "fooBarbaz", "Foo", -1, -1, 0);

        assert_match(
            suffix_match,
            false,
            dir,
            "fooBarbaz",
            "baz",
            6,
            9,
            SCORE_MATCH * 3 + BONUS_CONSECUTIVE * 2,
        );
        assert_match(
            suffix_match,
            false,
            dir,
            "fooBarBaZ",
            "baz",
            6,
            9,
            (SCORE_MATCH + BONUS_CAMEL_123) * 3
                + BONUS_CAMEL_123 * (BONUS_FIRST_CHAR_MULTIPLIER - 1),
        );

        // Strip trailing white space from the string
        assert_match(
            suffix_match,
            false,
            dir,
            "fooBarbaz ",
            "baz",
            6,
            9,
            SCORE_MATCH * 3 + BONUS_CONSECUTIVE * 2,
        );

        // Only when the pattern doesn't end with a space
        assert_match(
            suffix_match,
            false,
            dir,
            "fooBarbaz ",
            "baz ",
            6,
            10,
            SCORE_MATCH * 4 + BONUS_CONSECUTIVE * 2 + WHITE,
        );
    }
}

#[test]
fn test_empty_pattern() {
    for dir in [true, false] {
        assert_match(fuzzy_match_v1, true, dir, "foobar", "", 0, 0, 0);
        assert_match(fuzzy_match_v2, true, dir, "foobar", "", 0, 0, 0);
        assert_match(exact_match_naive, true, dir, "foobar", "", 0, 0, 0);
        assert_match(prefix_match, true, dir, "foobar", "", 0, 0, 0);
        assert_match(suffix_match, true, dir, "foobar", "", 6, 6, 0);
    }
}

#[test]
fn test_normalize() {
    let test = |input, pattern, start, end, score, matchers: &[Algo]| {
        for &matcher in matchers {
            assert_match2(
                matcher, false, true, true, input, pattern, start, end, score,
            );
        }
    };
    test(
        "Só Danço Samba",
        "So",
        0,
        2,
        62,
        &[
            fuzzy_match_v1,
            fuzzy_match_v2,
            prefix_match,
            exact_match_naive,
        ],
    );
    test(
        "Só Danço Samba",
        "sodc",
        0,
        7,
        97,
        &[fuzzy_match_v1, fuzzy_match_v2],
    );
    test(
        "Danço",
        "danco",
        0,
        5,
        140,
        &[
            fuzzy_match_v1,
            fuzzy_match_v2,
            prefix_match,
            suffix_match,
            exact_match_naive,
            equal_match,
        ],
    );
}

#[test]
fn test_long_string() {
    let mut bytes = vec![b'x'; usize::from(u16::MAX) * 2];
    bytes[usize::from(u16::MAX)] = b'z';
    assert_match(
        fuzzy_match_v2,
        true,
        true,
        str::from_utf8(&bytes).unwrap(),
        "zx",
        u16::MAX as isize,
        u16::MAX as isize + 2,
        SCORE_MATCH * 2 + BONUS_CONSECUTIVE,
    );
}

#[test]
fn test_long_string_with_normalize() {
    let input = "x".repeat(30_000) + " Minímal example";
    assert_match2(
        fuzzy_match_v1,
        false,
        true,
        false,
        &input,
        "minim",
        30_001,
        30_006,
        140,
    );
}

#[test]
fn v2_scores_and_backtraces_ambiguous_matches() {
    // Expected triples and reverse-order positions from fzf's FuzzyMatchV2.
    // Check interior positions too: an incorrect backtrace can keep both endpoints.
    let cases: &[(_, _, _, _, &[_])] = &[
        ("  b", " b", false, 62, &[2, 1]),
        ("BbB", "bb", false, 62, &[1, 0]),
        ("0bb_", "b_", true, 40, &[3, 1]),
        ("AbBa", "aba", true, 75, &[3, 1, 0]),
        ("a_A /A", "a/", true, 55, &[4, 0]),
        ("b_ _bb", "b_b", false, 84, &[4, 1, 0]),
        ("0BB_A/b", "bb", false, 36, &[6, 1]),
        ("Ωζ", "ωζ", true, 62, &[1, 0]),
    ];
    let mut slab = Slab::default();
    for &(text, pattern, forward, score, pos) in cases {
        let pattern: Vec<_> = pattern.chars().collect();
        assert_eq!(
            fuzzy_match_v2(
                &Scheme::default(),
                false,
                false,
                forward,
                &to_chars(text),
                &pattern,
                true,
                &mut slab,
            ),
            matched(*pos.last().unwrap(), pos[0] + 1, score, Some(pos.to_vec())),
            "{text:?} / {pattern:?}"
        );
    }
    // The score decays to zero between `a` and `b`. A tie at zero is not a hit,
    // even if the consecutive tail makes backtracking prefer a hit on ties.
    let text = to_chars(format!("a{}bc", "x".repeat(36)));
    assert_eq!(
        fuzzy_match_v2(
            &Scheme::default(),
            true,
            false,
            true,
            &text,
            &['a', 'b', 'c'],
            true,
            &mut slab
        ),
        matched(0, 39, 36, Some(vec![38, 37, 0]))
    );
}

#[test]
fn exact_matches_respect_trimming_and_backward_boundaries() {
    let scheme = Scheme::default();
    let mut slab = Slab::unbounded();
    let mut run = |algo: Algo, text, pattern: &[_], forward| {
        algo(
            &scheme,
            true,
            false,
            forward,
            &to_chars(text),
            pattern,
            false,
            &mut slab,
        )
    };
    assert_eq!(
        run(equal_match, " a  ", &['a'], true),
        matched(1, 2, 36, None)
    );
    let foo = ['f', 'o', 'o'];
    assert_eq!(
        run(exact_match_boundary, "xfoo foo!z", &foo, false),
        matched(5, 8, 98, None)
    );
    assert_eq!(run(exact_match_boundary, "xfoobar", &foo, false), None);
}

#[test]
fn test_result_positions_with_reused_slab() {
    // Equal-score ties must not depend on a previous match's slab contents.
    let pattern = ['c', 'o', '/'];
    let scheme = Scheme::default();
    let target = to_chars("core_color/view/server.txt");
    let dirty = to_chars("completion/keybinding/client/handler/writer_index.txt");
    let mut slab = Slab::default();
    let run = |text, slab: &mut Slab| {
        fuzzy_match_v2(&scheme, false, false, true, text, &pattern, true, slab)
    };
    let fresh = run(&target, &mut Slab::default()).unwrap().1.unwrap();
    run(&dirty, &mut slab);
    let reused = run(&target, &mut slab).unwrap().1.unwrap();
    assert_eq!(fresh, reused);
}

#[test]
fn test_fuzzy_match_v2_two_equivalence() {
    let words = [
        "src", "main", "core", "config", "parser", "render", "server", "client", "index",
        "handler", "util", "list", "cache", "reader",
    ];
    let exts = [".go", ".rb", ".py", ".md", ".c", ".txt"];
    let mut seed = 12345u32;
    let mut next = |n| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as usize % n
    };
    let mut corpus = Vec::new();
    for _ in 0..4000 {
        let depth = 2 + next(4);
        let mut s = String::new();
        for d in 0..depth {
            if d > 0 {
                s.push('/');
            }
            s.push_str(words[next(words.len())]);
            if next(5) == 0 {
                s.push('_');
                s.push_str(words[next(words.len())]);
            }
        }
        s.push_str(exts[next(exts.len())]);
        corpus.push(to_chars(s));
    }
    corpus.extend(
        [
            "", "a", "ab", "aa", "aXb", "a/b", "//", "..", "abcabc", "AaBb", "x.y.z", "a_b_c",
            "CoreCore", "  co",
        ]
        .map(to_chars),
    );
    let pats = [
        "co", "ab", "aa", "//", "..", "sr", "a/", "_c", "oo", "Ab", "z.", "b.", "1a", "ll", "re",
        "er", "Co",
    ];
    let mut slab = Slab::default();
    let scheme = Scheme::default();
    for case_sensitive in [false, true] {
        for forward in [true, false] {
            for with_pos in [false, true] {
                for p in pats {
                    let pattern: Vec<_> = p.chars().collect();
                    let query = Query {
                        case_sensitive,
                        forward,
                        with_pos,
                        pattern: &pattern,
                        normalize: false,
                    };
                    for text in &corpus {
                        let general = fuzzy_match_v2_inner(
                            &scheme,
                            query,
                            text,
                            &mut slab,
                            Disable {
                                two: true,
                                ..Disable::default()
                            },
                        );
                        let fast = fuzzy_match_v2_inner(
                            &scheme,
                            query,
                            text,
                            &mut slab,
                            Disable::default(),
                        );
                        assert_eq!(
                            general,
                            fast,
                            "cs={case_sensitive} fwd={forward} wp={with_pos} pat={p:?} item={:?}",
                            text.to_str()
                        );
                    }
                }
            }
        }
    }
}

// Reproducible arbitrary inputs for the translated fuzz properties.
pub(crate) fn random(seed: u64) -> impl FnMut(usize) -> usize {
    let mut state = seed;
    move |n| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    }
}

#[test]
fn test_normalize_vietnamese_literals() {
    for matcher in [
        fuzzy_match_v1 as Algo,
        fuzzy_match_v2,
        exact_match_naive,
        prefix_match,
        suffix_match,
        equal_match,
    ] {
        assert_match2(matcher, true, true, true, "ẮệỠự", "AeOu", 0, 4, 114);
    }
    assert_eq!(
        crate::normalize_runes(&['Ắ', 'ệ', 'Ỡ', 'ự']),
        ['A', 'e', 'O', 'u']
    );
}

#[test]
fn test_scoring_schemes_and_boundaries() {
    let mut slab = Slab::default();
    let default = Scheme::default();
    let path = Scheme::new("path").unwrap();
    let history = Scheme::new("history").unwrap();
    assert!(Scheme::new("other").is_none());
    let text = to_chars("x_foo_y /foo ");
    let p = ['f', 'o', 'o'];
    for (scheme, start, score, boundary_score) in [
        (&default, 9, 84, 93),
        (&path, 9, 84, 85),
        (&history, 2, 80, 85),
        (&default, 9, 84, 93),
    ] {
        let (m, pos) =
            fuzzy_match_v2(scheme, true, false, true, &text, &p, true, &mut slab).unwrap();
        assert_eq!(
            m,
            Match {
                start,
                end: start + 3,
                score
            }
        );
        assert_eq!(pos.unwrap(), [start + 2, start + 1, start]);
        assert_eq!(
            exact_match_boundary(scheme, true, false, true, &text, &p, true, &mut slab),
            Some((
                Match {
                    start: 2,
                    end: 5,
                    score: boundary_score
                },
                None
            ))
        );
    }
    assert_eq!(
        exact_match_boundary(
            &default,
            true,
            false,
            true,
            &to_chars("seafood"),
            &p,
            true,
            &mut slab
        ),
        None
    );
}

#[test]
fn test_v2_falls_back_at_slab_budget_and_pattern_limit() {
    let scheme = Scheme::default();
    let text = to_chars("foobar fb");
    let pat = ['f', 'b'];
    let run = |matcher: Algo, slab: &mut Slab| {
        matcher(&scheme, true, false, true, &text, &pat, true, slab)
    };
    assert_eq!(
        run(fuzzy_match_v2, &mut Slab::new(17, 0)),
        run(fuzzy_match_v1, &mut Slab::unbounded())
    );
    assert_ne!(
        run(fuzzy_match_v2, &mut Slab::new(18, 0)),
        run(fuzzy_match_v1, &mut Slab::unbounded())
    );
    let text = to_chars("a".repeat(1024));
    let pat = vec!['a'; 1001];
    let run = |matcher: Algo| {
        matcher(
            &scheme,
            true,
            false,
            false,
            &text,
            &pat,
            true,
            &mut Slab::unbounded(),
        )
    };
    assert_eq!(run(fuzzy_match_v2), run(fuzzy_match_v1));

    // Exactly 1000 runes still use V2, which prefers the second, word-boundary hit.
    let text = to_chars(format!("x{0} {0}", "a".repeat(1000)));
    let pat = vec!['a'; 1000];
    assert_eq!(
        fuzzy_match_v2(
            &scheme,
            true,
            false,
            true,
            &text,
            &pat,
            true,
            &mut Slab::unbounded()
        ),
        matched(1002, 2002, 26010, Some((1002..2002).rev().collect()))
    );
}

#[test]
fn go_scores_and_positions_for_noncontiguous_and_normalized_matches() {
    // Captured from Go FuzzyMatchV1 and FuzzyMatchV2 with the default scheme.
    let cases = [
        (
            "a/élxλ Eλ",
            "elλ",
            true,
            (2, 6, 72, [2, 3, 5]),
            (2, 6, 72, [5, 3, 2]),
        ),
        (
            "a\tfoo/foó",
            "foo",
            false,
            (6, 9, 84, [6, 7, 8]),
            (2, 5, 88, [4, 3, 2]),
        ),
        (
            "before,a---b--c,abc",
            "abc",
            true,
            (7, 15, 73, [7, 11, 14]),
            (16, 19, 84, [18, 17, 16]),
        ),
        (
            "  a==b---c  ",
            "abc",
            false,
            (2, 10, 75, [2, 5, 9]),
            (2, 10, 75, [9, 5, 2]),
        ),
        (
            "a--------bc",
            "abc",
            true,
            (0, 11, 74, [0, 9, 10]),
            (0, 11, 74, [10, 9, 0]),
        ),
    ];
    let scheme = Scheme::default();
    let mut slab = Slab::unbounded();
    for (input, query, forward, v1, v2) in cases {
        let text = to_chars(input);
        let pattern: Vec<_> = query.chars().collect();
        for (matcher, (start, end, score, pos)) in
            [(fuzzy_match_v1 as Algo, v1), (fuzzy_match_v2, v2)]
        {
            assert_eq!(
                matcher(
                    &scheme, false, true, forward, &text, &pattern, true, &mut slab
                ),
                matched(start, end, score, Some(pos.to_vec())),
                "{input:?} {query:?} {forward}"
            );
        }
    }
}

#[cfg(feature = "profiling")]
#[test]
fn prefilter_counts_each_rejected_item() {
    // The Kelvin sign may fold to ASCII, so that text takes the folded feasibility pass.
    for input in ["abc", "ab\u{212a}"] {
        let text = to_chars(input.as_bytes());
        let mut slab = Slab::unbounded();
        for count in 1..=3 {
            let result = fuzzy_match_v2(
                &Scheme::default(),
                false,
                false,
                true,
                &text,
                &['x', 'z'],
                false,
                &mut slab,
            );
            assert!(result.is_none());
            assert_eq!(slab.scan_counters.prefilter_rejected, count, "{input}");
        }
    }
}

#[test]
fn v1_scan_and_fuzzy_scope_cover_all_small_alignments() {
    use crate::kernels::scans::{fuzzy_index, v1_scan};

    fn letters(len: usize, mask: usize) -> Vec<char> {
        (0..len)
            .map(|i| if mask & (1 << i) == 0 { 'a' } else { 'b' })
            .collect()
    }

    for n in 0..=6 {
        for text_mask in 0..(1 << n) {
            let text = letters(n, text_mask);
            for m in 1..=4 {
                for pattern_mask in 0..(1 << m) {
                    let pattern = letters(m, pattern_mask);
                    let spans = (1..(1usize << n))
                        .filter(|mask| mask.count_ones() as usize == m)
                        .filter_map(|mask| {
                            let mut picks = (0..n).filter(|i| mask & (1 << i) != 0);
                            picks
                                .clone()
                                .map(|i| text[i])
                                .eq(pattern.iter().copied())
                                .then(|| {
                                    (
                                        picks.clone().next().unwrap(),
                                        picks.next_back().unwrap() + 1,
                                    )
                                })
                        })
                        .collect::<Vec<_>>();
                    for forward in [true, false] {
                        let expected = spans
                            .iter()
                            .copied()
                            .min_by_key(|&(s, e)| if forward { (e, n - s) } else { (n - s, e) });
                        assert_eq!(
                            v1_scan(n, m, forward, |p| pattern[p], |i, c| text[i] == c),
                            expected
                        );
                    }
                    let scope = fuzzy_index(
                        n,
                        &pattern,
                        |c, from| (from..n).find(|&i| text[i] == c),
                        |c, from| (from..n).rfind(|&i| text[i] == c),
                    );
                    if let Some(scope) = scope {
                        assert!(!spans.is_empty());
                        assert!(
                            spans
                                .iter()
                                .all(|&(s, e)| scope.start <= s && e <= scope.end)
                        );
                        assert_eq!(
                            scope.start,
                            text.iter()
                                .position(|c| *c == pattern[0])
                                .unwrap()
                                .saturating_sub(1)
                        );
                        assert_eq!(
                            scope.end,
                            text.iter().rposition(|c| *c == pattern[m - 1]).unwrap() + 1
                        );
                    } else {
                        assert!(spans.is_empty());
                    }
                }
            }
        }
    }
}

#[test]
fn scoring_window_carries_and_resets_the_chunk_bonus() {
    use crate::kernels::scans::calculate_score;
    let runes: Vec<char> = "xAB..CD".chars().collect();
    let pattern = ['a', 'b', 'c', 'd'];
    let raw = [0, 6, 9, 0, 0, 2, 0];
    let score = |with_pos| {
        calculate_score(
            1,
            runes.len(),
            &pattern,
            with_pos,
            0,
            |i| (runes[i].to_ascii_lowercase(), i),
            |i| i,
            |_, i| raw[i],
        )
    };
    assert_eq!(score(true), (87, Some(vec![1, 2, 5, 6])));
    assert_eq!(score(false), (87, None));
}

#[test]
fn exact_restart_keeps_improving_overlaps_but_stops_at_the_boundary_threshold() {
    use crate::kernels::scans::exact_scan;
    let scheme = Scheme::default();
    let text = sif_util::chars::to_chars("xaAa");
    for forward in [true, false] {
        let (m, pos) = exact_match_naive(
            &scheme,
            false,
            false,
            forward,
            &text,
            &['a', 'a'],
            true,
            &mut Slab::default(),
        )
        .unwrap();
        assert_eq!((m.start, m.end, m.score, pos), (2, 4, 53, None));
    }
    assert_eq!(
        exact_scan(5, 2, true, |_, _| true, Some, |i| [0, 8, 10, 10, 0][i]),
        Some((1, 3, 8))
    );
    assert_eq!(
        exact_scan(5, 2, false, |_, _| true, Some, |i| [10, 8, 7, 0, 0][i]),
        Some((1, 3, 8))
    );
    let hit = |i, p| i == 4 && p == 0;
    assert_eq!(exact_scan(5, 2, true, hit, Some, |_| 0), None);
    assert_eq!(exact_scan(5, 2, true, hit, |_| Some(4), |_| 0), None);
}

// Exact matching before the skip callback: check every position when no prefix
// is pending. Keep its physical indexing, bonus update and restart independent.
fn scalar_exact(scheme: &Scheme, q: Query<'_>, text: &Chars, boundary: bool) -> MatchResult {
    use crate::kernels::scans::{boundary_score, calculate_score};

    let (n, m) = (text.len(), q.pattern.len());
    if m == 0 {
        return matched(0, 0, 0, None);
    }
    if m > n {
        return None;
    }
    ascii_fuzzy_index(text, q.pattern, q.case_sensitive, false)?;
    let class = |i| scheme.class(text.get(i));
    let bonus = |i| {
        if i == 0 {
            scheme.white
        } else {
            scheme.bonus(class(i - 1), class(i))
        }
    };
    let (mut i, mut p, mut raw) = (0, 0, 0);
    let (mut best, mut best_bonus) = (None, -1);
    while i < n {
        let (t, k) = if q.forward {
            (i, p)
        } else {
            (n - 1 - i, m - 1 - p)
        };
        if q.fold(text.get(t)) == q.pattern[k]
            && (!boundary
                || (k != 0 || t == 0 || class(t - 1) <= Delimiter)
                    && (k != m - 1 || t == n - 1 || class(t + 1) <= Delimiter))
        {
            if k == 0 {
                raw = bonus(t);
            }
            p += 1;
            if p == m {
                if raw > best_bonus {
                    (best, best_bonus) = (Some(i), raw);
                }
                if raw >= BONUS_BOUNDARY {
                    break;
                }
                i -= p - 1;
                (p, raw) = (0, 0);
            }
        } else {
            i -= p;
            (p, raw) = (0, 0);
        }
        i += 1;
    }
    let end = best? + 1;
    let (s, e) = if q.forward {
        (end - m, end)
    } else {
        (n - end, n - end + m)
    };
    let score = if boundary {
        boundary_score(
            m,
            scheme.white,
            best_bonus,
            s != 0 && text.get(s - 1) == '_',
            e != n && text.get(e) == '_',
        )
    } else {
        calculate_score(
            s,
            e,
            q.pattern,
            false,
            scheme.initial,
            |i| (q.fold(text.get(i)), class(i)),
            class,
            |prev, c| scheme.bonus(prev, c),
        )
        .0
    };
    matched(s, e, score, None)
}

#[test]
fn exact_rune_jump_gate_covers_non_ascii_fold_preimages() {
    use sif_util::chars::to_chars;

    let clean = to_chars("漢字");
    for raw in (0..=0x10ffff).filter_map(char::from_u32) {
        for case_sensitive in [true, false] {
            for normalize in [true, false] {
                let q = Query {
                    case_sensitive,
                    normalize,
                    forward: true,
                    pattern: &[],
                    with_pos: false,
                };
                let folded = q.fold(raw);
                if folded.is_ascii() {
                    let (a, b) = ascii_pair(case_sensitive, folded as u8);
                    assert!(
                        crate::kernels::text::rune_candidate::<true>(raw, a, b),
                        "{raw:?} folds to {folded:?} but would be skipped"
                    );
                    if !raw.is_ascii() {
                        assert!(may_fold_to_ascii(raw), "{raw:?} folds to {folded:?}");
                    }
                } else if folded != raw {
                    assert!(
                        !rune_prefilterable(&clean, &[folded], case_sensitive),
                        "raw rune {raw:?} folds to jump-eligible {folded:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn exact_candidate_search_matches_the_scalar_loop() {
    fn words(alphabet: &[char], max_len: usize) -> Vec<Vec<char>> {
        let mut words = vec![Vec::new()];
        let (mut start, mut end) = (0, 1);
        for _ in 0..max_len {
            for i in start..end {
                for &c in alphabet {
                    let mut w = words[i].clone();
                    w.push(c);
                    words.push(w);
                }
            }
            (start, end) = (end, words.len());
        }
        words
    }

    let scheme = Scheme::default();
    let check = |text: &Chars, inputs: &[Vec<char>]| {
        for pattern in inputs {
            for case_sensitive in [true, false] {
                for normalize in [true, false] {
                    let fold = Query {
                        pattern: &[],
                        case_sensitive,
                        normalize,
                        forward: true,
                        with_pos: false,
                    };
                    let pattern: Vec<_> = pattern.iter().map(|&c| fold.fold(c)).collect();
                    for forward in [true, false] {
                        let query = Query {
                            pattern: &pattern,
                            forward,
                            ..fold
                        };
                        for boundary in [true, false] {
                            assert_eq!(
                                exact_match(&scheme, query, text, boundary, false),
                                scalar_exact(&scheme, query, text, boundary),
                                "{pattern:?} {case_sensitive} {normalize} {forward} {boundary}"
                            );
                        }
                    }
                }
            }
        }
    };
    let inputs = words(&['a', 'A', 'b', 'é', 'É', 'カ', '_'], 2);
    for runes in words(&['a', 'A', 'b', 'é', 'É', 'カ', '/', '_'], 4) {
        check(
            &sif_util::chars::to_chars(runes.iter().collect::<String>()),
            &inputs,
        );
    }
    // Exercise the accelerated adapters beyond the short-line cutover, at
    // every alignment of the forward and backward rune chunks.
    let inputs = words(&['a', 'b', 'é', 'カ'], 3);
    for offset in 0..8 {
        for prefix in ["x", "漢", "K", "á", "a"] {
            let before = prefix.repeat(128 + offset);
            let after = prefix.repeat(128);
            for middle in ["xaAa/ab_", "カé_カÉ/a", "aaba_aaab", "aAba_aa"] {
                for (left, right) in [(&*before, &*after), (&*before, ""), ("", &*after)] {
                    check(
                        &sif_util::chars::to_chars(format!("{left}{middle}{right}")),
                        &inputs,
                    );
                }
            }
        }
    }
}

#[test]
fn dense_exact_head_checks_the_other_end_using_real_folds() {
    let scheme = Scheme::default();
    let sources = [
        format!("{}é", "a".repeat(80)),
        format!("é{}", "a".repeat(80)),
    ];
    for (text, forward) in sources.into_iter().zip([true, false]) {
        let text = sif_util::chars::to_chars(text);
        let pattern = if forward {
            ['a', 'a', 'a', 'e']
        } else {
            ['e', 'a', 'a', 'a']
        };
        for normalize in [false, true] {
            let query = Query {
                case_sensitive: false,
                normalize,
                forward,
                pattern: &pattern,
                with_pos: false,
            };
            let expect = scalar_exact(&scheme, query, &text, false);
            assert_eq!(expect.is_some(), normalize);
            assert_eq!(exact_match(&scheme, query, &text, false, false), expect);
        }
    }
}

#[test]
fn aligned_windows_choose_the_requested_trim_and_fold_both_sides_for_equal() {
    use crate::kernels::scans::{equal_span, prefix_span, suffix_span};
    assert_eq!(prefix_span(9, 4, 2), Some((2, 6)));
    assert_eq!(prefix_span(4, 4, 1), None);
    assert_eq!(suffix_span(9, 4, 2), Some((3, 7)));
    assert_eq!(suffix_span(4, 4, 1), None);
    assert_eq!(equal_span(9, 4, 2, 3), Some((2, 6)));
    assert_eq!(equal_span(4, 0, 4, 4), None);

    let text = sif_util::chars::to_chars(" É \t");
    let scheme = Scheme::default();
    let mut slab = Slab::default();
    let (m, pos) = equal_match(&scheme, false, true, true, &text, &['é'], true, &mut slab).unwrap();
    assert_eq!((m.start, m.end, m.score, pos), (1, 2, 36, None));
    assert!(equal_match(&scheme, true, true, true, &text, &['é'], false, &mut slab).is_none());
}

#[test]
fn boundary_and_class_kernels_distinguish_separator_and_chunk_kinds() {
    use crate::kernels::scans::{boundary_ok, boundary_score, class_bonus, equal_score};
    assert!(boundary_ok(1, 1, 0, 0, |_| unreachable!()));
    assert!(boundary_ok(4, 1, 1, 0, |i| i != 1));
    assert!(!boundary_ok(4, 1, 1, 0, |i| i == 0));
    assert_eq!(boundary_score(2, 10, 10, true, true), 67);
    assert_eq!(boundary_score(2, 10, 10, false, false), 72);
    assert_eq!(equal_score(2, 8), 56);
    assert_eq!(class_bonus(White, Number, 10, 9), 10);
    assert_eq!(class_bonus(Delimiter, Upper, 10, 9), 9);
    assert_eq!(class_bonus(Delimiter, White, 10, 9), 10);
    assert_eq!(class_bonus(Lower, Upper, 10, 9), 7);
    assert_eq!(class_bonus(Number, Number, 10, 9), 0);
}

#[test]
fn folded_subsequence_and_prefilter_use_the_declared_predicates() {
    use crate::kernels::scans::{fold_char, folded_subsequence, prefilterable};
    let eq_ascii_pair = |c, p, upper| c == p || c == upper;
    let text = ['A', 'x', 'B'];
    assert_eq!(
        folded_subsequence(&text, &['a', 'b'], false, eq_ascii_pair),
        Some(0)
    );
    assert!(folded_subsequence(&text, &['a', 'b'], true, eq_ascii_pair).is_none());
    assert!(folded_subsequence(&text, &['b', 'a'], false, eq_ascii_pair).is_none());
    assert_eq!(folded_subsequence(&[], &[], true, eq_ascii_pair), Some(0));
    assert!(!prefilterable(&['é', 'a'], true, true, |_| unreachable!()));
    assert!(prefilterable(&['é'], true, true, |_| unreachable!()));
    assert!(prefilterable(&['x', 'é'], false, false, |c| c == 'é'));
    assert!(!prefilterable(&['É'], false, false, |_| false));
    assert_eq!(fold_char('É', false, true, to_lower, normalize_rune), 'e');
    assert_eq!(
        fold_char('É', true, false, |_| unreachable!(), |_| unreachable!()),
        'É'
    );
}
