//! Small candidate-enumeration oracle, shared by proptest and libFuzzer.

use std::ops::Range;

use sif_algo::algo::*;
use sif_util::{chars, slab::Slab};

pub const ALPHABET: &[char] = &[
    'a', 'b', 'A', 'B', '1', '2', ' ', '\t', '/', '_', ':', '\\', 'e', 'é', 'É', 'K', 'k', 'ａ',
    'Ａ', '界', '�', '\u{a0}',
];

fn fold(c: char, sensitive: bool, normalize: bool) -> char {
    let c = if sensitive {
        c
    } else {
        c.to_lowercase().next().unwrap()
    };
    if normalize {
        match c {
            'é' => 'e',
            'É' => 'E',
            'ａ' => 'a',
            'Ａ' => 'A',
            _ => c,
        }
    } else {
        c
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Punctuation,
    Separator,
    Lower,
    Upper,
    Letter,
    Digit,
}

fn class(c: char, name: usize) -> Class {
    use Class::*;
    match c {
        c if c.is_whitespace() => Space,
        '/' => Separator,
        ':' if name != 1 => Separator,
        '\\' if name == 1 && cfg!(windows) => Separator,
        c if c.is_lowercase() => Lower,
        c if c.is_uppercase() => Upper,
        '界' => Letter,
        '0'..='9' => Digit,
        _ => Punctuation,
    }
}

fn bonus(source: &[char], i: usize, name: usize, exact: bool) -> i32 {
    use Class::*;
    let white = if name == 0 { 10 } else { 8 };
    if i == 0 && exact {
        return white;
    }
    let before = if i > 0 {
        class(source[i - 1], name)
    } else if name == 1 {
        Separator
    } else {
        Space
    };
    let current = class(source[i], name);
    match (before, current) {
        (_, Space) | (Space, _) => white,
        (Separator, _) => {
            if name == 2 {
                8
            } else {
                9
            }
        }
        (Punctuation, _) => 8,
        (Lower, Upper) => 7,
        (c, Digit) if c != Digit => 7,
        (_, Punctuation | Separator) => 8,
        _ => 0,
    }
}

fn bounded(c: Option<&char>, name: usize) -> bool {
    c.is_none_or(|&c| {
        matches!(
            class(c, name),
            Class::Space | Class::Punctuation | Class::Separator
        )
    })
}

fn alignment(text: &[char], pattern: &[char], forward: bool) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let mut indices: Box<dyn Iterator<Item = usize>> = if forward {
        Box::new(0..text.len())
    } else {
        Box::new((0..text.len()).rev())
    };
    for i in 0..pattern.len() {
        let p = pattern[if forward { i } else { pattern.len() - 1 - i }];
        out.push(indices.find(|&j| text[j] == p)?);
    }
    Some(out)
}

fn score(source: &[char], pos: &[usize], name: usize) -> i32 {
    let mut total = 0;
    let mut run_bonus = 0;
    for (j, &i) in pos.iter().enumerate() {
        let b = bonus(source, i, name, false);
        let mut earned = b;
        if j == 0 {
            run_bonus = b;
            earned *= 2;
        } else if i == pos[j - 1] + 1 {
            if b >= 8 {
                run_bonus = run_bonus.max(b);
            }
            earned = earned.max(run_bonus).max(4);
        } else {
            total -= (i - pos[j - 1] - 1) as i32 + 2;
            run_bonus = b;
        }
        total += 16 + earned;
    }
    total
}

pub fn check(source: &[char], pattern: &[char], sensitive: bool, normalize: bool, name: usize) {
    let scheme = Scheme::new(["default", "path", "history"][name]).unwrap();
    let input = chars::to_chars(source.iter().collect::<String>());
    let runes = chars::runes_to_chars(source);
    let text: Vec<_> = source
        .iter()
        .map(|&c| fold(c, sensitive, normalize))
        .collect();
    let pattern: Vec<_> = pattern
        .iter()
        .map(|&c| fold(c, sensitive, normalize))
        .collect();
    let (m, n) = (pattern.len(), text.len());
    let left = if pattern.first().is_some_and(|c| c.is_whitespace()) {
        0
    } else {
        source.iter().position(|c| !c.is_whitespace()).unwrap_or(n)
    };
    let right = if pattern.last().is_some_and(|c| c.is_whitespace()) {
        n
    } else {
        source
            .iter()
            .rposition(|c| !c.is_whitespace())
            .map_or(0, |i| i + 1)
    };
    let mut scratch = Slab::new(8192, 128);
    let mut fresh = Slab::unbounded();
    for forward in [true, false] {
        let greedy = alignment(&text, &pattern, forward);
        let v1 = if m == 0 {
            Some(0..0)
        } else {
            greedy.as_ref().map(|p| {
                let edge = p[m - 1];
                if forward {
                    let start = *alignment(&text[..=edge], &pattern, false)
                        .unwrap()
                        .last()
                        .unwrap();
                    start..edge + 1
                } else {
                    let end = *alignment(&text[edge..], &pattern, true)
                        .unwrap()
                        .last()
                        .unwrap();
                    edge..edge + end + 1
                }
            })
        };
        let exact = |boundary: bool| -> Option<Range<usize>> {
            if m == 0 {
                return Some(0..0);
            }
            let mut candidates: Vec<_> = text
                .windows(m)
                .enumerate()
                .filter(|(_, w)| *w == pattern)
                .filter(|(i, _)| {
                    !boundary
                        || (bounded(i.checked_sub(1).and_then(|j| source.get(j)), name)
                            && bounded(source.get(i + m), name)
                            && if forward {
                                bonus(source, *i, name, true) >= 8
                            } else {
                                i + m == n || bonus(source, i + m, name, true) >= 8
                            })
                })
                .map(|(i, _)| (i, bonus(source, i, name, true)))
                .collect();
            if !forward {
                candidates.reverse();
            }
            // First strong boundary in the scan direction; otherwise best bonus, first on ties.
            candidates
                .iter()
                .find(|&&(_, b)| b >= 8)
                .copied()
                .or_else(|| candidates.into_iter().rev().max_by_key(|&(_, b)| b))
                .map(|(i, _)| i..i + m)
        };
        let prefix = if m == 0 {
            Some(0..0)
        } else {
            (text.get(left..left + m) == Some(&pattern)).then_some(left..left + m)
        };
        let suffix = right
            .checked_sub(m)
            .map(|i| i..right)
            .filter(|r| text[r.clone()] == pattern);
        let equal = (m != 0 && right.checked_sub(left) == Some(m))
            .then_some(left..right)
            .filter(|r| text[r.clone()] == pattern);
        let call = |algo: Algo, input, positions, slab: &mut Slab| {
            algo(
                &scheme, sensitive, normalize, forward, input, &pattern, positions, slab,
            )
        };
        let mut v1_score = None;
        if m != 0 {
            let mut no_space = Slab::new(0, 0);
            assert_eq!(
                call(fuzzy_match_v2, &input, true, &mut no_space),
                call(fuzzy_match_v1, &input, true, &mut no_space),
                "over-budget v2 must fall back to v1"
            );
        }
        for (id, algo, expected) in [
            (0, fuzzy_match_v1 as Algo, v1),
            (1, fuzzy_match_v2, None),
            (2, exact_match_naive, exact(false)),
            (3, exact_match_boundary, exact(true)),
            (4, prefix_match, prefix),
            (5, suffix_match, suffix),
            (6, equal_match, equal),
        ] {
            let got = call(algo, &input, true, &mut scratch);
            assert_eq!(
                got,
                call(algo, &runes, true, &mut fresh),
                "storage paths: matcher {id}"
            );
            let without = call(algo, &input, false, &mut scratch);
            let summary = |result: MatchResult| result.map(|(hit, _)| (hit.end, hit.score));
            assert_eq!(
                summary(got.clone()),
                summary(without),
                "positions changed scoring: {id}"
            );
            if id == 1 {
                assert_eq!(got.is_some(), greedy.is_some());
            } else {
                assert_eq!(
                    got.as_ref().map(|(hit, _)| hit.start..hit.end),
                    expected,
                    "matcher {id}"
                );
            }
            let Some((hit, positions)) = got else {
                continue;
            };
            assert!(hit.start <= hit.end && hit.end <= n);
            if id <= 1 && (m != 0 || id == 1) {
                let mut positions = positions.unwrap();
                if id == 1 && m > 1 {
                    positions.reverse();
                }
                assert_eq!(positions.len(), m);
                assert!(positions.windows(2).all(|w| w[0] < w[1]));
                assert!(positions.iter().all(|&i| (hit.start..hit.end).contains(&i)));
                assert!(
                    positions
                        .iter()
                        .map(|&i| text[i])
                        .eq(pattern.iter().copied())
                );
                if id == 0 {
                    assert_eq!(hit.score, score(source, &positions, name));
                }
            } else {
                assert!(positions.is_none());
                assert_eq!(text[hit.start..hit.end], pattern);
            }
            if [2, 4, 5].contains(&id) {
                assert_eq!(
                    hit.score,
                    score(source, &(hit.start..hit.end).collect::<Vec<_>>(), name)
                );
            }
            let white = if name == 0 { 10 } else { 8 };
            if id == 6 {
                assert_eq!(hit.score, (16 + white) * m as i32 + white);
            }
            if id == 3 && m != 0 {
                let b = bonus(source, hit.start, name, true);
                // Go scores with the last scan bonus, not always the winner's.
                // A strong winner stops the scan, so here those bonuses agree.
                if b >= 8 {
                    let before = hit.start.checked_sub(1).and_then(|i| source.get(i)) == Some(&'_');
                    let after = source.get(hit.end) == Some(&'_');
                    let deduction = match (before, after) {
                        (false, false) => 0,
                        (false, true) => b - 7,
                        (true, false) => b - 6,
                        (true, true) => b - 5,
                    };
                    assert_eq!(hit.score, (16 + white) * m as i32 + white + b - deduction);
                }
            }
            if id == 0 {
                v1_score = Some(hit.score);
            }
            // Do not assert this for a general multi-row DP: v2 is a heuristic,
            // including score resets and a consecutive-bonus heuristic.
            if id == 1 && m <= 1 {
                assert!(hit.score >= v1_score.unwrap());
                if m == 0 {
                    assert_eq!((hit.start, hit.end, hit.score), (0, 0, 0));
                } else {
                    let hits = || {
                        text.iter()
                            .enumerate()
                            .filter(|&(_, &c)| c == pattern[0])
                            .map(|(i, _)| (i, bonus(source, i, name, false)))
                    };
                    let (i, b) = if forward {
                        hits()
                            .find(|&(_, b)| b >= 8)
                            .or_else(|| hits().rev().max_by_key(|&(_, b)| b))
                    } else {
                        hits().max_by_key(|&(_, b)| b)
                    }
                    .unwrap();
                    assert_eq!((hit.start, hit.end, hit.score), (i, i + 1, 16 + 2 * b));
                }
            }
            if !normalize {
                let normalized: Vec<_> = pattern.iter().map(|&c| fold(c, true, true)).collect();
                assert!(
                    algo(
                        &scheme,
                        sensitive,
                        true,
                        forward,
                        &input,
                        &normalized,
                        true,
                        &mut scratch
                    )
                    .is_some()
                );
            }
        }
    }
}
