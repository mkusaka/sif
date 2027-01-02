//! V1 finds the first fuzzy occurrence, then scans backwards to shorten it.
//! V2 uses a modified Smith–Waterman algorithm without substitutions or
//! omissions. Word boundaries, camel case and consecutive matches earn bonuses;
//! a gap penalty keeps acronym matches from always beating compact matches.

use std::ops::{Deref, DerefMut, Range};

use sif_util::{
    chars::{Chars, may_fold_to_ascii},
    slab::Slab,
};

use crate::{
    indexbyte2::{index_byte_two, last_index_byte_two},
    kernels::{
        BONUS_BOUNDARY, MAX_BONUS, V2_MAX_PATTERN, first_match_score, first_row, matrix_index,
        scans::{
            aligned_score, class_bonus, equal_scored, exact_scored, fold_char, folded_subsequence,
            fuzzy_index, prefilterable, v1_scored,
        },
        score_cell, score_split,
    },
    normalize::normalize_rune,
    runeindex::{index_ascii_rune, index_rune, last_index_ascii_rune, last_index_rune},
    unicode::{category, to_lower, to_upper},
};

const CLASS_COUNT: usize = 7;

pub(crate) use crate::kernels::scans::CharClass;
use CharClass::{Delimiter, Lower, NonWord, Number, Upper, White};
const CLASSES: [CharClass; CLASS_COUNT] = [
    White,
    NonWord,
    Delimiter,
    Lower,
    Upper,
    CharClass::Letter,
    Number,
];

/// The scoring tables for one invocation, independent of other schemes.
#[derive(Clone, Debug)]
pub struct Scheme {
    white: i16,
    initial: CharClass,
    ascii: [CharClass; 128],
    bonuses: [[i16; CLASS_COUNT]; CLASS_COUNT],
}

impl Scheme {
    pub fn new(name: &str) -> Option<Self> {
        let (white, delimiter, initial, delimiters) = match name {
            "default" => (MAX_BONUS, BONUS_BOUNDARY + 1, White, b"/,:;|".as_slice()),
            "path" => (
                BONUS_BOUNDARY,
                BONUS_BOUNDARY + 1,
                Delimiter,
                if cfg!(windows) {
                    b"/\\".as_slice()
                } else {
                    b"/".as_slice()
                },
            ),
            "history" => (BONUS_BOUNDARY, BONUS_BOUNDARY, White, b"/,:;|".as_slice()),
            _ => return None,
        };
        let ascii = std::array::from_fn(|i| match i as u8 {
            b'a'..=b'z' => Lower,
            b'A'..=b'Z' => Upper,
            b'0'..=b'9' => Number,
            b' ' | b'\t'..=b'\r' => White,
            b if delimiters.contains(&b) => Delimiter,
            _ => NonWord,
        });
        let bonuses = std::array::from_fn(|p| {
            std::array::from_fn(|c| class_bonus(CLASSES[p], CLASSES[c], white, delimiter))
        });
        Some(Self {
            white,
            initial,
            ascii,
            bonuses,
        })
    }

    #[inline]
    fn class(&self, c: char) -> CharClass {
        if c.is_ascii() {
            self.ascii[c as usize]
        } else if let Some(class) = category(c) {
            class
        } else if c.is_whitespace() {
            White
        } else {
            NonWord
        }
    }

    #[inline]
    fn bonus(&self, prev: CharClass, class: CharClass) -> i16 {
        self.bonuses[prev as usize][class as usize]
    }

    fn bonus_at(&self, text: &Chars, i: usize) -> i16 {
        if i == 0 {
            self.white
        } else {
            self.bonus(self.class(text.get(i - 1)), self.class(text.get(i)))
        }
    }
}

impl Default for Scheme {
    fn default() -> Self {
        Self::new("default").unwrap()
    }
}

/// Half-open rune offsets and score for a successful match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
    pub score: i32,
}

/// Matching positions, if computed. V2 reports them in backtrace order.
pub type MatchResult = Option<(Match, Option<Vec<usize>>)>;

/// A matcher assumes a lowercase pattern when case-insensitive and a
/// normalized pattern when normalization is enabled.
pub type Algo = fn(&Scheme, bool, bool, bool, &Chars, &[char], bool, &mut Slab) -> MatchResult;

#[derive(Clone, Copy)]
struct Query<'a> {
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    pattern: &'a [char],
    with_pos: bool,
}

impl Query<'_> {
    #[inline]
    fn fold(self, c: char) -> char {
        fold_char(
            c,
            self.case_sensitive,
            self.normalize,
            to_lower,
            normalize_rune,
        )
    }

    fn wins(self, score: i16, best: i16) -> bool {
        score > best || !self.forward && score == best
    }
}

fn matched(start: usize, end: usize, score: i32, pos: Option<Vec<usize>>) -> MatchResult {
    Some((Match { start, end, score }, pos))
}

fn try_skip(bytes: &[u8], case_sensitive: bool, b: u8) -> Option<usize> {
    if !case_sensitive && b.is_ascii_lowercase() {
        index_byte_two(bytes, b, b.to_ascii_uppercase())
    } else {
        memchr::memchr(b, bytes)
    }
}

fn try_skip_backwards(bytes: &[u8], case_sensitive: bool, b: u8) -> Option<usize> {
    if !case_sensitive && b.is_ascii_lowercase() {
        last_index_byte_two(bytes, b, b.to_ascii_uppercase())
    } else {
        memchr::memrchr(b, bytes)
    }
}

// The scan sees neither lowercase nor normalization, so each pattern rune
// must be unreachable by those transforms (except for ASCII case pairs).
fn rune_prefilterable(input: &Chars, pattern: &[char], case_sensitive: bool) -> bool {
    prefilterable(pattern, input.may_fold_to_ascii(), case_sensitive, |r| {
        to_upper(r) == r && to_lower(r) == r && !may_fold_to_ascii(r)
    })
}

fn rune_fuzzy_index(
    runes: &[char],
    pattern: &[char],
    case_sensitive: bool,
) -> Option<Range<usize>> {
    fuzzy_index(
        runes.len(),
        pattern,
        |c, from| {
            if c.is_ascii() {
                index_ascii_rune(runes, case_sensitive, c as u8, from)
            } else {
                index_rune(runes, c, from)
            }
        },
        |c, from| {
            if c.is_ascii() {
                last_index_ascii_rune(runes, case_sensitive, c as u8, from)
            } else {
                last_index_rune(runes, c, from)
            }
        },
    )
}

fn ascii_fuzzy_index(
    input: &Chars,
    pattern: &[char],
    case_sensitive: bool,
    disable_rune_prefilter: bool,
) -> Option<Range<usize>> {
    let ascii_pattern = pattern.iter().all(char::is_ascii);
    if let Some(bytes) = input.bytes() {
        if !ascii_pattern {
            return None;
        }
        return fuzzy_index(
            bytes.len(),
            pattern,
            |c, from| try_skip(&bytes[from..], case_sensitive, c as u8).map(|i| from + i),
            |c, from| try_skip_backwards(&bytes[from..], case_sensitive, c as u8).map(|i| from + i),
        );
    }
    if disable_rune_prefilter
        || ((input.may_fold_to_ascii() || !ascii_pattern)
            && !rune_prefilterable(input, pattern, case_sensitive))
    {
        return Some(0..input.len());
    }
    rune_fuzzy_index(input.runes().unwrap(), pattern, case_sensitive)
}

// Reject a foldable rune line without filling the DP's first row. Keep the
// original full-line scoring scope on success; this is only a feasibility test.
fn folded_ascii_subsequence(runes: &[char], query: Query<'_>) -> bool {
    folded_subsequence(
        runes,
        query.pattern,
        query.case_sensitive,
        |c, needle, upper| {
            c == needle
                || c == upper
                || may_fold_to_ascii(c) && {
                    let c = if !query.case_sensitive && category(c) == Some(Upper) {
                        to_lower(c)
                    } else {
                        c
                    };
                    (if query.normalize {
                        normalize_rune(c)
                    } else {
                        c
                    }) == needle
                }
        },
    )
}

// A short-lived bump slice over the reusable score array. If a request does
// not fit, use separate owned scratch without advancing the slab offset.
struct Scratch<'a, T> {
    borrowed: &'a mut [T],
    owned: Vec<T>,
}

impl<'a, T: Copy> Scratch<'a, T> {
    fn new(borrowed: &'a mut [T], len: usize, init: T) -> Self {
        let owned = if borrowed.len() < len {
            vec![init; len]
        } else {
            Vec::new()
        };
        Self { borrowed, owned }
    }

    fn take(pool: &mut &'a mut [T], len: usize, init: T) -> Self {
        if let Some(split) = score_split(pool.len(), len) {
            let (part, rest) = std::mem::take(pool).split_at_mut(split);
            *pool = rest;
            Self::new(part, len, init)
        } else {
            Self::new(&mut [], len, init)
        }
    }
}

impl<T> Deref for Scratch<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        if self.owned.is_empty() {
            self.borrowed
        } else {
            &self.owned
        }
    }
}

impl<T> DerefMut for Scratch<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] {
        if self.owned.is_empty() {
            self.borrowed
        } else {
            &mut self.owned
        }
    }
}

fn fuzzy_match_v2_single(scheme: &Scheme, query: Query<'_>, bytes: &[u8], b: u8) -> MatchResult {
    let (mut score, mut best) = (0, None);
    let mut from = 0;
    while let Some(i) = try_skip(&bytes[from..], query.case_sensitive, b) {
        let i = from + i;
        let class = scheme.ascii[bytes[i] as usize];
        let prev = if i == 0 {
            scheme.initial
        } else {
            scheme.ascii[bytes[i - 1] as usize]
        };
        let bonus = scheme.bonus(prev, class);
        let candidate = first_match_score(bonus);
        if query.wins(candidate, score) {
            score = candidate;
            best = Some(i);
            if query.forward && bonus >= BONUS_BOUNDARY {
                break;
            }
        }
        from = i + 1;
    }
    let i = best?;
    matched(i, i + 1, score.into(), query.with_pos.then(|| vec![i]))
}

// Fuse the two DP rows, saving only the scalars needed by the next column.
// If positions were requested, store both rows for the same backtrace as V2.
fn fuzzy_match_v2_two(
    scheme: &Scheme,
    query: Query<'_>,
    bytes: &[u8],
    scope: Range<usize>,
    slab: &mut Slab,
) -> MatchResult {
    let n = scope.len();
    let mut pool = slab.scores();
    let cells = if query.with_pos { n } else { 0 };
    let (mut h0, mut c0) = (
        Scratch::take(&mut pool, cells, 0),
        Scratch::take(&mut pool, cells, 0),
    );
    let (mut h1, mut c1) = (
        Scratch::take(&mut pool, cells, 0),
        Scratch::take(&mut pool, cells, 0),
    );
    let (p0, p1) = (query.pattern[0] as u8, query.pattern[1] as u8);
    let (mut f0, mut f1) = (None, None);
    let (mut best, mut best_at) = (0, 0);
    let mut previous = scheme.initial;
    let (mut prev0, mut prev_bonus, mut prev1) = ((0, 0), 0, 0);
    let (mut gap0, mut gap1) = (false, false);

    for (i, &b) in bytes[scope.clone()].iter().enumerate() {
        let class = scheme.ascii[b as usize];
        let bonus = scheme.bonus(previous, class);
        previous = class;
        let b = if query.case_sensitive {
            b
        } else {
            b.to_ascii_lowercase()
        };
        if f0.is_none() {
            if b == p0 {
                f0 = Some(i);
            }
        } else if f1.is_none() && b == p1 {
            f1 = Some(i);
        }
        let row0 = first_row(b == p0, prev0.0, bonus, &mut gap0);
        if query.with_pos {
            (h0[i], c0[i]) = row0;
        }
        if f1.is_some() {
            let row1 = score_cell(b == p1, prev0, bonus, |_| prev_bonus, prev1, &mut gap1);
            (prev1, _) = row1;
            if query.wins(prev1, best) {
                (best, best_at) = (prev1, i);
            }
            if query.with_pos {
                (h1[i], c1[i]) = row1;
            }
        }
        (prev0, prev_bonus) = (row0, bonus);
    }
    let first = [f0?, f1?];
    let (start, positions) = if query.with_pos {
        let hs = [&h0[..], &h1[..]];
        let cs = [&c0[..], &c1[..]];
        backtrace(&first, best_at, scope.start, |row, col| {
            (hs[row][col], cs[row][col])
        })
    } else {
        (scope.start + first[0], None)
    };
    matched(start, scope.start + best_at + 1, best.into(), positions)
}

fn backtrace(
    first: &[usize],
    best_at: usize,
    offset: usize,
    at: impl Fn(usize, usize) -> (i16, i16),
) -> (usize, Option<Vec<usize>>) {
    let mut positions = Vec::with_capacity(first.len());
    let (mut row, mut j, mut prefer) = (first.len() - 1, best_at, true);
    loop {
        let (s, consecutive) = at(row, j);
        let left = if j > first[row] { at(row, j - 1).0 } else { 0 };
        let old_row = row;
        // A positive cell at least as high as its left neighbor is a hit: a
        // gap always lowers the score, and a hit always adds to the diagonal.
        if s > 0 && (s > left || s == left && prefer) {
            positions.push(j + offset);
            if row == 0 {
                return (j + offset, Some(positions));
            }
            row -= 1;
        }
        // If a row below exists, we have already moved left from best_at.
        // Do not read it before its first match, where it may hold stale slab data.
        prefer = consecutive > 1
            || (first.get(old_row + 1).is_some_and(|&f| j + 1 >= f)
                && at(old_row + 1, j + 1).1 > 0);
        j -= 1;
    }
}

// Test hooks are per call, so equivalence checks can run concurrently.
#[derive(Clone, Copy, Default)]
struct Disable {
    single: bool,
    two: bool,
    rune_prefilter: bool,
}

pub fn fuzzy_match_v2(
    scheme: &Scheme,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    input: &Chars,
    pattern: &[char],
    with_pos: bool,
    slab: &mut Slab,
) -> MatchResult {
    fuzzy_match_v2_inner(
        scheme,
        Query {
            case_sensitive,
            normalize,
            forward,
            pattern,
            with_pos,
        },
        input,
        slab,
        Disable::default(),
    )
}

fn fuzzy_match_v2_inner(
    scheme: &Scheme,
    query: Query<'_>,
    input: &Chars,
    slab: &mut Slab,
    disable: Disable,
) -> MatchResult {
    let m = query.pattern.len();
    if m == 0 {
        return matched(0, 0, 0, query.with_pos.then(Vec::new));
    }
    let n = input.len();
    if m > n {
        return None;
    }
    // Avoid prohibitively expensive matrices and overflow of the i16 score.
    if m > V2_MAX_PATTERN
        || slab
            .score_limit()
            .is_some_and(|cap| n.saturating_mul(m) > cap)
    {
        return fuzzy_match_v1_inner(scheme, query, input, disable.rune_prefilter);
    }
    let bytes = input.bytes();
    if !disable.single
        && m == 1
        && query.pattern[0].is_ascii()
        && let Some(bytes) = bytes
    {
        return fuzzy_match_v2_single(scheme, query, bytes, query.pattern[0] as u8);
    }
    // Phase 1: reject impossible matches and narrow the scope.
    let scope = if !disable.rune_prefilter
        && bytes.is_none()
        && m > 1
        && input.may_fold_to_ascii()
        && query.pattern.iter().all(char::is_ascii)
    {
        if !folded_ascii_subsequence(input.runes().unwrap(), query) {
            #[cfg(feature = "profiling")]
            {
                slab.scan_counters.prefilter_rejected += 1;
            }
            return None;
        }
        0..n
    } else {
        let scope = ascii_fuzzy_index(
            input,
            query.pattern,
            query.case_sensitive,
            disable.rune_prefilter,
        );
        #[cfg(feature = "profiling")]
        if scope.is_none() {
            slab.scan_counters.prefilter_rejected += 1;
        }
        scope?
    };
    if !disable.two
        && m == 2
        && let Some(bytes) = bytes
    {
        return fuzzy_match_v2_two(scheme, query, bytes, scope, slab);
    }
    let n = scope.len();
    let offset = scope.start;
    let (mut pool, first, text) = slab.scratch(m, n);
    let mut h0 = Scratch::take(&mut pool, n, 0);
    let mut c0 = Scratch::take(&mut pool, n, 0);
    let mut bonuses = Scratch::take(&mut pool, n, 0);
    let mut first = Scratch::new(first, m, 0);
    let mut text = Scratch::new(text, n, '\0');
    input.copy_runes(&mut text, offset);

    // Phase 2: bonuses, the first row, and bounds for subsequent rows.
    let (mut count, mut last) = (0, 0);
    let (mut best, mut best_at) = (0, 0);
    let (mut previous, mut left, mut in_gap) = (scheme.initial, 0, false);
    let head = query.pattern[0];
    for (i, c) in text.iter_mut().enumerate() {
        let class = scheme.class(*c);
        if !query.case_sensitive && class == Upper {
            *c = to_lower(*c);
        }
        if query.normalize && !c.is_ascii() {
            *c = normalize_rune(*c);
        }
        let bonus = scheme.bonus(previous, class);
        bonuses[i] = bonus;
        previous = class;
        if *c == query.pattern[count.min(m - 1)] {
            if count < m {
                first[count] = i;
                count += 1;
            }
            last = i;
        }
        let hit = *c == head;
        (h0[i], c0[i]) = first_row(hit, left, bonus, &mut in_gap);
        left = h0[i];
        if hit && m == 1 && query.wins(left, best) {
            (best, best_at) = (left, i);
            if query.forward && bonus >= BONUS_BOUNDARY {
                break;
            }
        }
    }
    if count != m {
        return None;
    }
    if m == 1 {
        let i = offset + best_at;
        return matched(i, i + 1, best.into(), query.with_pos.then(|| vec![i]));
    }

    // Phase 3: fill the score and consecutive-length matrices, without omissions.
    let f0 = first[0];
    let width = last - f0 + 1;
    let mut h = Scratch::take(&mut pool, width * m, 0);
    let mut c = Scratch::take(&mut pool, width * m, 0);
    h[..width].copy_from_slice(&h0[f0..=last]);
    c[..width].copy_from_slice(&c0[f0..=last]);
    let (mut prev_h, mut next_h) = h.split_at_mut(width);
    let (mut prev_c, mut next_c) = c.split_at_mut(width);
    let (&last_needle, interior) = query.pattern[1..].split_last().unwrap();
    for (&col, &needle) in first[1..].iter().zip(interior) {
        let (row_h, rest_h) = next_h.split_at_mut(width);
        let (row_c, rest_c) = next_c.split_at_mut(width);
        let start = col - f0;
        fill_v2_row::<false>(
            &mut row_h[start..],
            &mut row_c[start..],
            &prev_h[start - 1..width - 1],
            &prev_c[start - 1..width - 1],
            &text[col..=last],
            &bonuses,
            col,
            needle,
            query.forward,
        );
        (prev_h, next_h, prev_c, next_c) = (row_h, rest_h, row_c, rest_c);
    }
    let col = first[m - 1];
    let start = col - f0;
    let (best, best_at) = fill_v2_row::<true>(
        &mut next_h[start..],
        &mut next_c[start..],
        &prev_h[start - 1..width - 1],
        &prev_c[start - 1..width - 1],
        &text[col..=last],
        &bonuses,
        col,
        last_needle,
        query.forward,
    );
    // Phase 4: the start when not backtracking is the first possible start.
    let (start, positions) = if query.with_pos {
        backtrace(&first, best_at, offset, |row, col| {
            let i = matrix_index(row, width, col, f0);
            (h[i], c[i])
        })
    } else {
        (offset + f0, None)
    };
    matched(start, offset + best_at + 1, best.into(), positions)
}

#[inline]
fn fill_v2_row<const LAST: bool>(
    h: &mut [i16],
    c: &mut [i16],
    diag_h: &[i16],
    diag_c: &[i16],
    text: &[char],
    bonuses: &[i16],
    col: usize,
    needle: char,
    forward: bool,
) -> (i16, usize) {
    let mut in_gap = false;
    let mut left = 0;
    let (mut best, mut best_at) = (0, 0);
    let previous = diag_h.iter().copied().zip(diag_c.iter().copied());
    let current = h.iter_mut().zip(c);
    let input = text.iter().copied().zip(&bonuses[col..]);
    for (i, (((h, c), diag), (ch, &bonus))) in current.zip(previous).zip(input).enumerate() {
        (*h, *c) = score_cell(
            ch == needle,
            diag,
            bonus,
            |n| bonuses[col + i + 1 - n as usize],
            left,
            &mut in_gap,
        );
        left = *h;
        if LAST && (left > best || (!forward && left == best)) {
            (best, best_at) = (left, col + i);
        }
    }
    (best, best_at)
}

/// Find the first feasible alignment in the given direction, then shorten it.
pub fn fuzzy_match_v1(
    scheme: &Scheme,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    input: &Chars,
    pattern: &[char],
    with_pos: bool,
    _slab: &mut Slab,
) -> MatchResult {
    fuzzy_match_v1_inner(
        scheme,
        Query {
            case_sensitive,
            normalize,
            forward,
            pattern,
            with_pos,
        },
        input,
        false,
    )
}

fn fuzzy_match_v1_inner(
    scheme: &Scheme,
    query: Query<'_>,
    text: &Chars,
    disable_rune_prefilter: bool,
) -> MatchResult {
    if query.pattern.is_empty() {
        return matched(0, 0, 0, None);
    }
    ascii_fuzzy_index(
        text,
        query.pattern,
        query.case_sensitive,
        disable_rune_prefilter,
    )?;
    let ((start, end), (score, pos)) = v1_scored(
        text.len(),
        query.pattern,
        query.forward,
        query.with_pos,
        scheme.initial,
        |i| query.fold(text.get(i)),
        |i| {
            let c = text.get(i);
            (query.fold(c), scheme.class(c))
        },
        |i| scheme.class(text.get(i)),
        |prev, class| scheme.bonus(prev, class),
    )?;
    matched(start, end, score, pos)
}

/// Search for the exact substring with the highest starting bonus.
pub fn exact_match_naive(
    scheme: &Scheme,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    input: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: &mut Slab,
) -> MatchResult {
    exact_match(
        scheme,
        Query {
            case_sensitive,
            normalize,
            forward,
            pattern,
            with_pos: false,
        },
        input,
        false,
        false,
    )
}

/// Search for an exact substring bounded by non-word characters.
pub fn exact_match_boundary(
    scheme: &Scheme,
    case_sensitive: bool,
    normalize: bool,
    forward: bool,
    input: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: &mut Slab,
) -> MatchResult {
    exact_match(
        scheme,
        Query {
            case_sensitive,
            normalize,
            forward,
            pattern,
            with_pos: false,
        },
        input,
        true,
        false,
    )
}

fn exact_match(
    scheme: &Scheme,
    query: Query<'_>,
    text: &Chars,
    boundary: bool,
    disable_rune_prefilter: bool,
) -> MatchResult {
    let (m, n) = (query.pattern.len(), text.len());
    if m == 0 {
        return matched(0, 0, 0, None);
    }
    if m > n {
        return None;
    }
    ascii_fuzzy_index(
        text,
        query.pattern,
        query.case_sensitive,
        disable_rune_prefilter,
    )?;
    let (start, end, score) = exact_scored(
        n,
        query.pattern,
        query.forward,
        boundary,
        scheme.initial,
        scheme.white,
        |i| query.fold(text.get(i)),
        |i| {
            let c = text.get(i);
            (query.fold(c), scheme.class(c))
        },
        |i| scheme.class(text.get(i)),
        |prev, class| scheme.bonus(prev, class),
        |i| scheme.bonus_at(text, i),
        |i| scheme.class(text.get(i)) <= Delimiter,
        |i| text.get(i) == '_',
    )?;
    matched(start, end, score, None)
}

pub fn prefix_match(
    scheme: &Scheme,
    case_sensitive: bool,
    normalize: bool,
    _forward: bool,
    text: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: &mut Slab,
) -> MatchResult {
    let Some(&head) = pattern.first() else {
        return matched(0, 0, 0, None);
    };
    let start = if head.is_whitespace() {
        0
    } else {
        text.leading_whitespaces()
    };
    aligned_match(
        scheme,
        Query {
            case_sensitive,
            normalize,
            pattern,
            forward: true,
            with_pos: false,
        },
        text,
        start,
        true,
    )
}

pub fn suffix_match(
    scheme: &Scheme,
    case_sensitive: bool,
    normalize: bool,
    _forward: bool,
    text: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: &mut Slab,
) -> MatchResult {
    let trailing = if pattern.last().is_some_and(|c| c.is_whitespace()) {
        0
    } else {
        text.trailing_whitespaces()
    };
    aligned_match(
        scheme,
        Query {
            case_sensitive,
            normalize,
            pattern,
            forward: true,
            with_pos: false,
        },
        text,
        trailing,
        false,
    )
}

fn aligned_match(
    scheme: &Scheme,
    query: Query<'_>,
    text: &Chars,
    trim: usize,
    prefix: bool,
) -> MatchResult {
    let (start, end, score) = aligned_score(
        text.len(),
        trim,
        prefix,
        query.pattern,
        scheme.initial,
        |i| query.fold(text.get(i)),
        |i| {
            let c = text.get(i);
            (query.fold(c), scheme.class(c))
        },
        |i| scheme.class(text.get(i)),
        |prev, class| scheme.bonus(prev, class),
    )?;
    matched(start, end, score, None)
}

pub fn equal_match(
    scheme: &Scheme,
    case_sensitive: bool,
    normalize: bool,
    _forward: bool,
    text: &Chars,
    pattern: &[char],
    _with_pos: bool,
    _slab: &mut Slab,
) -> MatchResult {
    let &head = pattern.first()?;
    let start = if head.is_whitespace() {
        0
    } else {
        text.leading_whitespaces()
    };
    let trailing = if pattern.last()?.is_whitespace() {
        0
    } else {
        text.trailing_whitespaces()
    };
    let query = Query {
        case_sensitive,
        normalize,
        pattern,
        forward: true,
        with_pos: false,
    };
    let (start, end, score) = equal_scored(
        text.len(),
        start,
        trailing,
        pattern,
        scheme.white,
        |i| query.fold(text.get(i)),
        |p| if normalize { normalize_rune(p) } else { p },
    )?;
    matched(start, end, score, None)
}

#[cfg(test)]
mod fastpath_equiv_tests;
#[cfg(test)]
mod runeprefilter_tests;
#[cfg(test)]
mod tests;
