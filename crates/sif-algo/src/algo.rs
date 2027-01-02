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
        best_v2_single,
        class::{new_scheme, rune_fuzzy_index},
        fill_v2_matrix, scan_v2, scan_v2_two,
        scans::{
            aligned_score, equal_scored, exact_scored, first_folded, fold_char, folded_subsequence,
            folded_subsequence_scalar, fuzzy_index, prefilterable, v1_scored,
        },
        score_split,
        text::{MIN_FOLD_CANDIDATE, ascii_pair, next_folded_candidate, rune_chunk_hits},
        v2_allowed,
    },
    normalize::normalize_rune,
    runeindex::{index_ascii_rune, index_rune, last_index_ascii_rune, last_index_rune},
    unicode::{category, scorer_class, to_lower, to_upper},
};

pub(crate) use crate::kernels::scans::CharClass;
#[cfg(test)]
use crate::kernels::{BONUS_BOUNDARY, MAX_BONUS};
use CharClass::{Delimiter, Upper};
#[cfg(test)]
use CharClass::{Lower, Number, White};

pub use crate::kernels::class::Scheme;

impl Scheme {
    pub fn new(name: &str) -> Option<Self> {
        new_scheme(name.as_bytes(), cfg!(windows))
    }

    #[inline]
    fn class(&self, c: char) -> CharClass {
        scorer_class(self, c)
    }

    #[inline]
    fn bonus(&self, prev: CharClass, class: CharClass) -> i16 {
        self.bonuses[prev as usize][class as usize]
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

#[inline]
fn sparse_fold_candidates(runes: &[char]) -> bool {
    let n = runes.len();
    // A short ASCII prefix or suffix alone is not evidence of sparse text.
    n >= 64
        && runes[n / 4] < MIN_FOLD_CANDIDATE
        && runes[n / 2] < MIN_FOLD_CANDIDATE
        && runes[n / 2 + 1] < MIN_FOLD_CANDIDATE
        && runes[n - n / 4] < MIN_FOLD_CANDIDATE
}

// Reject a foldable rune line without filling the DP's first row. Leave one
// predecessor before the first possible match to seed its character bonus.
fn folded_ascii_start(runes: &[char], query: Query<'_>) -> Option<usize> {
    let accept = |c, needle, upper| folded_ascii_hit(query, c, needle, upper);
    if sparse_fold_candidates(runes) {
        folded_subsequence(runes, query.pattern, query.case_sensitive, accept)
            .map(|i| i.saturating_sub(1))
    } else {
        folded_subsequence_scalar(runes, query.pattern, query.case_sensitive, accept).then_some(0)
    }
}

#[inline]
fn folded_ascii_hit(query: Query<'_>, c: char, needle: char, upper: char) -> bool {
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
    let (score, best, _) = best_v2_single(
        bytes,
        b,
        query.case_sensitive,
        query.forward,
        |from| try_skip(&bytes[from..], query.case_sensitive, b).map(|i| from + i),
        |i| {
            let class = scheme.ascii[bytes[i] as usize];
            let prev = if i == 0 {
                scheme.initial
            } else {
                scheme.ascii[bytes[i - 1] as usize]
            };
            scheme.bonus(prev, class)
        },
    );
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
    let (best, best_at, start, positions) = scan_v2_two(
        &bytes[scope.clone()],
        p0,
        p1,
        query.case_sensitive,
        query.forward,
        scope.start,
        &mut h0,
        &mut c0,
        &mut h1,
        &mut c1,
        query.with_pos,
        scheme.initial as usize,
        |b, previous| {
            let class = scheme.ascii[b as usize] as usize;
            let bonus = scheme.bonuses[previous][class];
            let b = if query.case_sensitive {
                b
            } else {
                b.to_ascii_lowercase()
            };
            (b, class, bonus)
        },
    )?;
    matched(start, scope.start + best_at + 1, best.into(), positions)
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
    if !v2_allowed(m, n, slab.score_limit()) {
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
        let Some(start) = folded_ascii_start(input.runes().unwrap(), query) else {
            #[cfg(feature = "profiling")]
            {
                slab.scan_counters.prefilter_rejected += 1;
            }
            return None;
        };
        start..n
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
    let (count, _, best, best_at, _, shape) = scan_v2(
        &mut text,
        query.pattern,
        &mut bonuses,
        &mut h0,
        &mut c0,
        &mut first,
        scheme.initial as usize,
        query.forward,
        |c, previous| {
            let class = scheme.class(c);
            let lower = !query.case_sensitive && class == Upper;
            let folded = if lower { to_lower(c) } else { c };
            let replacement = if query.normalize && !folded.is_ascii() {
                Some(normalize_rune(folded))
            } else {
                lower.then_some(folded)
            };
            let class = class as usize;
            (replacement, class, scheme.bonuses[previous][class])
        },
    );
    if count != m {
        return None;
    }
    if m == 1 {
        let i = offset + best_at;
        return matched(i, i + 1, best.into(), query.with_pos.then(|| vec![i]));
    }

    // Phase 3: fill the score and consecutive-length matrices, without omissions.
    let (width, cells) = shape.expect("V2 score matrix size overflow");
    let mut h = Scratch::take(&mut pool, cells, 0);
    let mut c = Scratch::take(&mut pool, cells, 0);
    let (best, best_at, start, positions) = fill_v2_matrix(
        &mut h,
        &mut c,
        &h0,
        &c0,
        &text,
        query.pattern,
        &bonuses,
        &first,
        width,
        offset,
        query.forward,
        query.with_pos,
    );
    matched(start, offset + best_at + 1, best.into(), positions)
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
    // Pick the text representation and the byte scan direction once.
    let (start, end, score) = if let Some(bytes) = text.bytes() {
        if query.forward {
            exact_bytes::<true>(scheme, query, bytes, boundary)
        } else {
            exact_bytes::<false>(scheme, query, bytes, boundary)
        }
    } else {
        let scope = ascii_fuzzy_index(
            text,
            query.pattern,
            query.case_sensitive,
            disable_rune_prefilter,
        )?;
        let offset = if query.forward {
            scope.start
        } else {
            n - scope.end
        };
        let runes = text.runes().unwrap();
        let get = |i| runes[i];
        let fold = |i| query.fold(get(i));
        // The fold-safe raw prefilter returns a full scope on bypass. With
        // an ASCII head, a separate conservative search can still jump.
        let head = || query.pattern[if query.forward { 0 } else { m - 1 }];
        if n >= 64
            && offset == 0
            && !disable_rune_prefilter
            && text.may_fold_to_ascii()
            && head().is_ascii()
            && sparse_fold_candidates(runes)
        {
            let (a, b) = ascii_pair(query.case_sensitive, head() as u8);
            let sample = if query.forward {
                &runes[..8]
            } else {
                &runes[n - 8..]
            };
            let mask = rune_chunk_hits::<true>(sample.first_chunk().unwrap(), a, b);
            if mask & mask.wrapping_sub(1) == 0 {
                let (start, end, score) =
                    exact_match_by(scheme, query, n, boundary, get, fold, |i| {
                        next_folded_candidate(runes, a, b, i, query.forward)
                    })?;
                return matched(start, end, score, None);
            }
            // A repeated head defeats jumps (e.g. aaab in a run of a's).
            // Check the other end before attempting each such prefix.
            if mask == 255 && (sample[0] == a || sample[0] == b) {
                let tail = query.pattern[if query.forward { m - 1 } else { 0 }];
                if tail != a && tail != b && tail.is_ascii() {
                    let (x, y) = ascii_pair(query.case_sensitive, tail as u8);
                    first_folded(runes, 0, x, y, &|c, p, _| query.fold(c) == p)?;
                }
            }
        }
        let find = |runes: &[char], head: char, from| {
            if head.is_ascii() {
                index_ascii_rune(runes, query.case_sensitive, head as u8, from)
            } else {
                index_rune(runes, head, from)
            }
        };
        let first = offset + usize::from(query.forward && offset != 0);
        let seek = n >= 64
            && offset >= 16
            && (first / 2 >= n - first || {
                let lo = first + 1;
                let hi = (lo + 8).min(n);
                let sample = if query.forward {
                    &runes[lo..hi]
                } else {
                    &runes[n - hi..n - lo]
                };
                find(sample, head(), 0).is_none()
            });
        if seek {
            let head = head();
            exact_match_by(scheme, query, n, boundary, get, fold, |i| {
                if i == 0 {
                    Some(first)
                } else if query.forward {
                    find(runes, head, i)
                } else {
                    let prefix = &runes[..n - i];
                    let last = if head.is_ascii() {
                        last_index_ascii_rune(prefix, query.case_sensitive, head as u8, 0)
                    } else {
                        last_index_rune(prefix, head, 0)
                    };
                    last.map(|at| n - 1 - at)
                }
            })
        } else {
            exact_match_by(scheme, query, n, boundary, get, fold, Some)
        }
    }?;
    matched(start, end, score, None)
}

fn exact_bytes<const FORWARD: bool>(
    scheme: &Scheme,
    q: Query<'_>,
    bytes: &[u8],
    boundary: bool,
) -> Option<(usize, usize, i32)> {
    let query = Query {
        forward: FORWARD,
        ..q
    };
    let (n, m) = (bytes.len(), query.pattern.len());
    if !query.pattern.iter().all(char::is_ascii) {
        return None;
    }
    let head = query.pattern[if FORWARD { 0 } else { m - 1 }] as u8;
    let find = |b, i| try_skip(&bytes[i..], query.case_sensitive, b).map(|at| i + at);
    let next = |i| {
        if FORWARD {
            find(head, i)
        } else {
            try_skip_backwards(&bytes[..n - i], query.case_sensitive, head).map(|at| n - 1 - at)
        }
    };
    let first = if m == 1 {
        // One directional search already answers feasibility for a singleton.
        next(0)?
    } else {
        let scope = fuzzy_index(
            n,
            query.pattern,
            |c, i| find(c as u8, i),
            |c, i| try_skip_backwards(&bytes[i..], query.case_sensitive, c as u8).map(|at| i + at),
        )?;
        // The forward scope includes the predecessor when there is one;
        // zero is conservative if the first candidate is at byte one.
        if FORWARD {
            scope.start + usize::from(scope.start != 0)
        } else {
            n - scope.end
        }
    };
    let get = |i| char::from(bytes[i]);
    // Byte storage is ASCII only, so normalization and Unicode case mapping
    // are unnecessary here, including during scoring.
    let fold = |i: usize| {
        let b = bytes[i];
        char::from(if query.case_sensitive {
            b
        } else {
            b.to_ascii_lowercase()
        })
    };
    let seek = first / 2 >= n - first || {
        let early = if n < 64 {
            first < 4
        } else {
            m == 1 && first < 16
        };
        !early && {
            // Frequent heads make repeated search calls costlier than
            // stepping. Probe the neighborhood on the scanning side.
            let lo = first + 1;
            let hi = (lo + 8).min(n);
            let sample = if FORWARD {
                &bytes[lo..hi]
            } else {
                &bytes[n - hi..n - lo]
            };
            try_skip(sample, query.case_sensitive, head).is_none()
        }
    };
    if seek {
        exact_match_by(scheme, query, n, boundary, get, fold, |i| {
            if i == 0 { Some(first) } else { next(i) }
        })
    } else {
        exact_match_by(scheme, query, n, boundary, get, fold, Some)
    }
}

#[inline]
fn exact_match_by(
    scheme: &Scheme,
    query: Query<'_>,
    len: usize,
    boundary: bool,
    get: impl Fn(usize) -> char,
    fold: impl Fn(usize) -> char,
    next: impl Fn(usize) -> Option<usize>,
) -> Option<(usize, usize, i32)> {
    exact_scored(
        len,
        query.pattern,
        query.forward,
        boundary,
        scheme.initial,
        scheme.white,
        &fold,
        next,
        |i| (fold(i), scheme.class(get(i))),
        |i| scheme.class(get(i)),
        |prev, class| scheme.bonus(prev, class),
        |i| {
            if i == 0 {
                scheme.white
            } else {
                scheme.bonus(scheme.class(get(i - 1)), scheme.class(get(i)))
            }
        },
        |i| scheme.class(get(i)) <= Delimiter,
        |i| get(i) == '_',
    )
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
#[cfg(test)]
mod v2_kernel_tests;
