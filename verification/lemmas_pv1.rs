macro_rules! scan_imports {
    () => { use vstd::std_specs::iter::IteratorSpec; use crate::{lemmas_pv1::*, matching::{index_at, reversed_span, gap, SCORE_MATCH, BONUS_CAMEL_123, BONUS_NON_WORD, BONUS_BOUNDARY, BONUS_CONSECUTIVE, BONUS_FIRST_CHAR_MULTIPLIER, MAX_BONUS}}; };
}


macro_rules! scan_snapshot {
    ([$name:ident = $($expr:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {{ let ghost $name = $($expr)*; $body }}
    };
}

macro_rules! scan_closure {
    (|$($arg:ident: $ty:ty),*| -> [$out:ident: $ret:ty]
        requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {
            |$($arg: $ty),*| -> ($out: $ret) requires $($pre)* ensures $($post)* $body
        }
    };
}

macro_rules! scan_call {
    ($fun:ident($($arg:expr),*) ghost [$($ghost:tt)*]) => {
        vstd::prelude::verus_exec_expr! { $fun($($arg),*, $($ghost)*) }
    };
}

macro_rules! scan_while {
    ([$cond:expr] invariant [$($inv:tt)*] ensures [$($post:tt)*] decreases [$($dec:tt)*] $body:block) => {
        vstd::prelude::verus_exec_expr! {
            while $cond invariant_except_break $($inv)* ensures $($post)* decreases $($dec)* $body
        }
    };
}

use vstd::prelude::*;

verus! {

/// A subsequence witness lists, in order, one text index per pattern index.
pub open spec fn alignment(r: spec_fn(int, int) -> bool, lo: int, hi: int, a: Seq<int>) -> bool {
    &&& forall |p: int| 0 <= p < a.len() ==> lo <= #[trigger] a[p] < hi && r(a[p], p)
    &&& forall |p: int, q: int| 0 <= p < q < a.len() ==> #[trigger] a[p] < #[trigger] a[q]
}

pub open spec fn feasible(r: spec_fn(int, int) -> bool, lo: int, hi: int, m: int) -> bool {
    exists |a: Seq<int>| a.len() == m && #[trigger] alignment(r, lo, hi, a)
}

pub open spec fn endpoint(a: Seq<int>, lo: int) -> int {
    if a.len() == 0 { lo } else { a[a.len() - 1] + 1 }
}

/// `end` is the least exclusive endpoint of any alignment of the first `p` needles.
pub open spec fn frontier(r: spec_fn(int, int) -> bool, lo: int, hi: int, p: int, end: int) -> bool {
    &&& lo <= end <= hi
    &&& feasible(r, lo, end, p)
    &&& forall |a: Seq<int>| a.len() == p && #[trigger] alignment(r, lo, hi, a) ==>
        end <= endpoint(a, lo)
}

pub proof fn empty_frontier(r: spec_fn(int, int) -> bool, lo: int, hi: int)
    requires lo <= hi,
    ensures frontier(r, lo, hi, 0, lo),
{
    let a = Seq::<int>::empty();
    assert(alignment(r, lo, lo, a));
}

pub proof fn widen(r: spec_fn(int, int) -> bool, lo: int, hi: int, a: Seq<int>, l: int, h: int)
    requires alignment(r, lo, hi, a), l <= lo, hi <= h,
    ensures alignment(r, l, h, a),
{}

pub proof fn feasible_widen(r: spec_fn(int, int) -> bool, lo: int, hi: int, m: int, l: int, h: int)
    requires feasible(r, lo, hi, m), l <= lo, hi <= h,
    ensures feasible(r, l, h, m),
{
    let a = choose |a: Seq<int>| a.len() == m && #[trigger] alignment(r, lo, hi, a);
    widen(r, lo, hi, a, l, h);
}

pub proof fn prefix(r: spec_fn(int, int) -> bool, lo: int, hi: int, a: Seq<int>, k: int)
    requires alignment(r, lo, hi, a), 0 <= k <= a.len(),
    ensures alignment(r, lo, hi, a.take(k)),
{
    assert forall |p: int| 0 <= p < k implies lo <= #[trigger] a.take(k)[p] < hi && r(a.take(k)[p], p) by {
        assert(a.take(k)[p] == a[p]);
    }
    assert forall |p: int, q: int| 0 <= p < q < k implies
        #[trigger] a.take(k)[p] < #[trigger] a.take(k)[q] by {
        assert(a.take(k)[p] == a[p] && a.take(k)[q] == a[q]);
    }
}

pub proof fn push_alignment(r: spec_fn(int, int) -> bool, lo: int, end: int, a: Seq<int>, i: int)
    requires lo <= end <= i, alignment(r, lo, end, a), r(i, a.len() as int),
    ensures alignment(r, lo, i + 1, a.push(i)),
{
    assert forall |p: int| 0 <= p < a.push(i).len() implies
        lo <= #[trigger] a.push(i)[p] < i + 1 && r(a.push(i)[p], p) by {
        if p < a.len() { assert(a.push(i)[p] == a[p]); }
    }
    assert forall |p: int, q: int| 0 <= p < q < a.push(i).len() implies
        #[trigger] a.push(i)[p] < #[trigger] a.push(i)[q] by {
        assert(a.push(i)[p] == a[p]);
        if q < a.len() { assert(a.push(i)[q] == a[q]); }
    }
}

pub proof fn next_frontier(r: spec_fn(int, int) -> bool, lo: int, hi: int, p: int, end: int, i: int)
    requires frontier(r, lo, hi, p, end), 0 <= p, end <= i < hi, r(i, p),
        forall |j: int| end <= j < i ==> !(#[trigger] r(j, p)),
    ensures frontier(r, lo, hi, p + 1, i + 1),
{
    let a = choose |a: Seq<int>| a.len() == p && #[trigger] alignment(r, lo, end, a);
    push_alignment(r, lo, end, a, i);
    assert forall |b: Seq<int>| b.len() == p + 1 && #[trigger] alignment(r, lo, hi, b) implies
        i + 1 <= endpoint(b, lo) by {
        prefix(r, lo, hi, b, p);
        assert(end <= endpoint(b.take(p), lo));
        if p > 0 { assert(b[p - 1] < b[p]); }
        assert(r(b[p], p));
    }
}

pub proof fn not_complete(r: spec_fn(int, int) -> bool, lo: int, hi: int, p: int, end: int, m: int)
    requires frontier(r, lo, hi, p, end), 0 <= p < m,
        forall |j: int| end <= j < hi ==> !(#[trigger] r(j, p)),
    ensures !feasible(r, lo, hi, m),
{
    if feasible(r, lo, hi, m) {
        let b = choose |b: Seq<int>| b.len() == m && #[trigger] alignment(r, lo, hi, b);
        prefix(r, lo, hi, b, p);
        assert(end <= endpoint(b.take(p), lo));
        if p > 0 { assert(b[p - 1] < b[p]); }
        assert(r(b[p], p));
    }
}

pub open spec fn reflected(r: spec_fn(int, int) -> bool, n: int, m: int) -> spec_fn(int, int) -> bool {
    |t: int, p: int| r(n - 1 - t, m - 1 - p)
}

pub proof fn reflect(r: spec_fn(int, int) -> bool, n: int, m: int, lo: int, hi: int, a: Seq<int>)
    -> (b: Seq<int>)
    requires a.len() == m, alignment(r, lo, hi, a),
    ensures
        b.len() == m,
        alignment(reflected(r, n, m), n - hi, n - lo, b),
        forall |p: int| 0 <= p < m ==> #[trigger] b[p] == n - 1 - a[m - 1 - p],
{
    let b = Seq::new(a.len(), |p: int| n - 1 - a[m - 1 - p]);
    assert forall |p: int| 0 <= p < m implies
        n - hi <= #[trigger] b[p] < n - lo && reflected(r, n, m)(b[p], p) by {
        assert(r(a[m - 1 - p], m - 1 - p));
    }
    assert forall |p: int, q: int| 0 <= p < q < m implies
        #[trigger] b[p] < #[trigger] b[q] by {
        assert(a[m - 1 - q] < a[m - 1 - p]);
    }
    b
}

pub proof fn feasible_reflect(r: spec_fn(int, int) -> bool, n: int, m: int, lo: int, hi: int)
    ensures feasible(r, lo, hi, m) == feasible(reflected(r, n, m), n - hi, n - lo, m),
{
    if feasible(r, lo, hi, m) {
        let a = choose |a: Seq<int>| a.len() == m && #[trigger] alignment(r, lo, hi, a);
        reflect(r, n, m, lo, hi, a);
    }
    let rr = reflected(r, n, m);
    if feasible(rr, n - hi, n - lo, m) {
        let b = choose |b: Seq<int>| b.len() == m && #[trigger] alignment(rr, n - hi, n - lo, b);
        assert(reflected(rr, n, m) =~= r);
        reflect(rr, n, m, n - hi, n - lo, b);
    }
}

pub proof fn minimal_end(r: spec_fn(int, int) -> bool, lo: int, start: int, end: int, hi: int, m: int)
    requires lo <= start < end <= hi, 0 < m, frontier(r, lo, hi, m, end),
    ensures !feasible(r, start, end - 1, m),
{
    if feasible(r, start, end - 1, m) {
        let a = choose |a: Seq<int>| a.len() == m && #[trigger] alignment(r, start, end - 1, a);
        widen(r, start, end - 1, a, lo, hi);
        assert(end <= endpoint(a, lo));
    }
}

pub open spec fn oriented(r: spec_fn(int, int) -> bool, n: int, m: int, forward: bool) -> spec_fn(int, int) -> bool {
    if forward { r } else { reflected(r, n, m) }
}

pub open spec fn key_relation<T>(keys: spec_fn(usize) -> T, hit: spec_fn(usize, T) -> bool) -> spec_fn(int, int) -> bool {
    |i: int, p: int| hit(i as usize, keys(p as usize))
}

pub proof fn opposite(r: spec_fn(int, int) -> bool, n: int, m: int, forward: bool)
    ensures oriented(r, n, m, !forward) == reflected(oriented(r, n, m, forward), n, m),
{
    if !forward {
        assert(reflected(reflected(r, n, m), n, m) =~= r);
    }
}

/// V1's order on feasible alignments, expressed in physical text coordinates.
pub open spec fn v1_extremal(r: spec_fn(int, int) -> bool, n: int, m: int, forward: bool, s: int, e: int) -> bool {
    if forward {
        &&& forall |a: Seq<int>| a.len() == m && #[trigger] alignment(r, 0, n, a) ==> e <= endpoint(a, 0)
        &&& forall |a: Seq<int>| a.len() == m && #[trigger] alignment(r, 0, e, a) ==> a[0] <= s
    } else {
        &&& forall |a: Seq<int>| a.len() == m && #[trigger] alignment(r, 0, n, a) ==> a[0] <= s
        &&& forall |a: Seq<int>| a.len() == m && #[trigger] alignment(r, s, n, a) ==> e <= endpoint(a, s)
    }
}

pub proof fn v1_extrema(r: spec_fn(int, int) -> bool, n: int, m: int, forward: bool, end: int, back: int)
    requires
        0 < m,
        frontier(oriented(r, n, m, forward), 0, n, m, end),
        frontier(oriented(r, n, m, !forward), n - end, n, m, back),
    ensures if forward { v1_extremal(r, n, m, forward, n - back, end) }
        else { v1_extremal(r, n, m, forward, n - end, back) },
{
    let rev = reflected(r, n, m);
    if forward {
        assert forall |a: Seq<int>| a.len() == m && #[trigger] alignment(r, 0, end, a) implies a[0] <= n - back by {
            let b = reflect(r, n, m, 0, end, a);
            assert(alignment(rev, n - end, n, b));
            assert(back <= endpoint(b, n - end));
        }
    } else {
        assert forall |a: Seq<int>| a.len() == m && #[trigger] alignment(r, 0, n, a) implies a[0] <= n - end by {
            let b = reflect(r, n, m, 0, n, a);
            assert(alignment(rev, 0, n, b));
            assert(end <= endpoint(b, 0));
        }
    }
}

pub proof fn v1_span(r: spec_fn(int, int) -> bool, n: int, m: int, forward: bool, end: int, back: int)
    requires
        0 < m,
        frontier(oriented(r, n, m, forward), 0, n, m, end),
        frontier(oriented(r, n, m, !forward), n - end, n, m, back),
    ensures
        if forward {
            &&& 0 <= n - back < end <= n
            &&& feasible(r, n - back, end, m)
            &&& !feasible(r, n - back, end - 1, m)
        } else {
            &&& 0 <= n - end < back <= n
            &&& feasible(r, n - end, back, m)
            &&& !feasible(r, n - end, back - 1, m)
        },
{
    let s = oriented(r, n, m, !forward);
    let a = choose |a: Seq<int>| a.len() == m && #[trigger] alignment(s, n - end, back, a);
    assert(n - end <= a[0] < back);
    if forward {
        opposite(r, n, m, false);
        feasible_reflect(s, n, m, n - end, back);
        minimal_end(r, 0, n - back, end, n, m);
    } else {
        minimal_end(r, n - end, n - end, back, n, m);
    }
}

/// With `first` false the search is still restricted to the suffix at `from`.
pub open spec fn find_answer(
    hit: spec_fn(usize, char) -> bool, c: char, from: usize, n: usize,
    out: Option<usize>, first: bool,
) -> bool {
    match out {
        None => forall |i: usize| from <= i < n ==> !(#[trigger] hit(i, c)),
        Some(i) => {
            &&& from <= i < n
            &&& hit(i, c)
            &&& forall |j: usize| from <= j < n && (if first { j < i } else { i < j })
                ==> !(#[trigger] hit(j, c))
        },
    }
}

pub open spec fn rune_relation(pattern: Seq<char>, folded: spec_fn(usize) -> char) -> spec_fn(int, int) -> bool {
    |t: int, p: int| folded(t as usize) == pattern[(p as usize) as int]
}

pub open spec fn local_bonus<T>(kind: spec_fn(usize) -> T, bonus: spec_fn(T, T) -> i16, initial: T) -> spec_fn(int) -> int {
    |i: int| bonus(if i == 0 { initial } else { kind((i - 1) as usize) }, kind(i as usize)) as int
}

pub struct ScoredPrefix {
    pub points: int,
    pub positions: Seq<int>,
    pub chunk_bonus: int,
}

/// Evaluate the scoring rule on a prefix of a span. A run of misses costs
/// three for its first rune and one thereafter. An adjacent hit uses at least
/// four bonus points and carries the best boundary bonus of the current chunk.
pub open spec fn scoring(r: spec_fn(int, int) -> bool, raw: spec_fn(int) -> int, lo: int, hi: int) -> ScoredPrefix
    decreases hi - lo,
{
    if hi <= lo {
        ScoredPrefix { points: 0, positions: Seq::empty(), chunk_bonus: 0 }
    } else {
        let i = hi - 1;
        let prev = scoring(r, raw, lo, i);
        let adjacent = prev.positions.len() > 0 && endpoint(prev.positions, lo) == i;
        if r(i, prev.positions.len() as int) {
            let b = raw(i);
            let chunk_bonus = if !adjacent || b >= 8 && b > prev.chunk_bonus { b } else { prev.chunk_bonus };
            let hit_bonus = if adjacent { vstd::math::max(4, vstd::math::max(b, chunk_bonus)) } else { b };
            ScoredPrefix {
                points: prev.points + 16 + (if prev.positions.len() == 0 { 2 * hit_bonus } else { hit_bonus }),
                positions: prev.positions.push(i),
                chunk_bonus,
            }
        } else {
            ScoredPrefix {
                points: prev.points - (if i == lo || adjacent { 3int } else { 1int }),
                positions: prev.positions,
                chunk_bonus: 0,
            }
        }
    }
}

pub proof fn full_at_minimal_end(r: spec_fn(int, int) -> bool, lo: int, hi: int, m: int, end: int)
    requires lo <= hi, lo <= end < hi, frontier(r, lo, hi, m, end), !feasible(r, lo, hi - 1, m),
    ensures false,
{
    feasible_widen(r, lo, end, m, lo, hi - 1);
}

/// A complete contiguous match beginning at candidate `at` in scan order.
pub open spec fn occurrence(r: spec_fn(int, int) -> bool, n: int, m: int, at: int) -> bool {
    &&& 0 <= at && at + m <= n
    &&& forall |p: int| 0 <= p < m ==> #[trigger] r(at + p, p)
}

/// The contiguous occurrences before `up_to`, in scan order. The restart
/// advances the candidate start by one, so overlaps stay in the log.
pub open spec fn exact_log(r: spec_fn(int, int) -> bool, n: int, m: int, up_to: int) -> Seq<int>
    decreases up_to,
{
    if up_to <= 0 { Seq::empty() }
    else {
        let prior = exact_log(r, n, m, up_to - 1);
        if occurrence(r, n, m, up_to - 1) {
            prior.push(up_to - 1)
        } else { prior }
    }
}

/// A conservative candidate: it may itself miss (including for boundary checks).
pub open spec fn skip_head(r: spec_fn(int, int) -> bool, n: usize, from: usize, at: Option<usize>) -> bool {
    &&& (at.is_some() ==> from <= at.unwrap() < n)
    &&& forall |j: int| from <= j < at.unwrap_or(n) ==> !(#[trigger] r(j, 0))
}

pub proof fn log_without_head(r: spec_fn(int, int) -> bool, n: int, m: int, from: int, to: int)
    requires 0 < m, 0 <= from <= to <= n, forall |j: int| from <= j < to ==> !(#[trigger] r(j, 0)),
    ensures exact_log(r, n, m, from) == exact_log(r, n, m, to),
    decreases to - from,
{
    if from < to {
        let at = to - 1;
        assert(!r(at, 0));
        assert(!occurrence(r, n, m, at)) by {
            if occurrence(r, n, m, at) { assert(r(at + 0, 0)); }
        }
        log_without_head(r, n, m, from, to - 1);
    }
}

pub proof fn no_log_no_occurrence(r: spec_fn(int, int) -> bool, n: int, m: int, upto: int)
    requires 0 <= upto, exact_log(r, n, m, upto).len() == 0,
    ensures forall |at: int| 0 <= at < upto ==> !#[trigger] occurrence(r,n,m,at),
    decreases upto,
{
    if upto > 0 {
        assert(exact_log(r, n, m, upto - 1).len() == 0);
        assert(!occurrence(r, n, m, upto - 1));
        no_log_no_occurrence(r, n, m, upto - 1);
    }
}

pub open spec fn candidate_bonus(b: spec_fn(usize) -> i16, n: int, m: int, forward: bool) -> spec_fn(int) -> i16 {
    |at: int| b((if forward { at } else { n - at - m }) as usize)
}

pub open spec fn first_best(b: spec_fn(int) -> i16, log: Seq<int>, m: int, best: Option<usize>, bonus: i16) -> bool {
    match best {
        None => log.len() == 0 && bonus == -1,
        Some(end) => {
            let at = end as int + 1 - m;
            &&& log.contains(at)
            &&& bonus == b(at)
            &&& forall |j: int| 0 <= j < log.len() ==> b(#[trigger] log[j]) <= bonus
                && (b(log[j]) == bonus ==> at <= log[j])
        },
    }
}

pub proof fn exact_rank_update(
    b: spec_fn(int) -> i16, log: Seq<int>, m: int, best: Option<usize>, bonus: i16, at: int, end: usize,
)
    requires
        first_best(b, log, m, best, bonus),
        end as int + 1 == at + m,
        0 <= b(at),
        forall |j: int| 0 <= j < log.len() ==> #[trigger] log[j] < at,
    ensures first_best(b, log.push(at), m,
        if b(at) > bonus { Some(end) } else { best },
        if b(at) > bonus { b(at) } else { bonus }),
{
    let a = log.push(at);
    if b(at) <= bonus {
        let old = best.unwrap() as int + 1 - m;
        assert(log.contains(old));
        let j = choose |j: int| 0 <= j < log.len() && log[j] == old;
        assert(a[j] == old);
        assert(a.contains(old));
        assert(old < at);
    }
    assert forall |j: int| 0 <= j < a.len() implies {
        let x = #[trigger] a[j];
        let y = if b(at) > bonus { at } else { best.unwrap() as int + 1 - m };
        let new_bonus = if b(at) > bonus { b(at) } else { bonus };
        b(x) <= new_bonus && (b(x) == new_bonus ==> y <= x)
    } by { if j < log.len() { assert(a[j] == log[j]); } }
    assert(a[log.len() as int] == at);
    assert(a.contains(at));
}

pub proof fn reflect_occurrence(r: spec_fn(int, int) -> bool, n: int, m: int, at: int)
    requires occurrence(reflected(r, n, m), n, m, at),
    ensures occurrence(r, n, m, n - at - m),
{
    assert forall |p: int| 0 <= p < m implies #[trigger] r(n - at - m + p, p) by {
        let q = m - 1 - p;
        assert(reflected(r, n, m)(at + q, q));
    }
}

pub proof fn contiguous_witness(r: spec_fn(int, int) -> bool, n: int, m: int, at: int)
    requires 0 <= m, occurrence(r, n, m, at),
    ensures feasible(r, at, at + m, m),
{
    let a = Seq::new(m as nat, |p: int| at + p);
    assert forall |p: int| 0 <= p < m implies at <= #[trigger] a[p] < at + m && r(a[p], p) by {
        assert(r(at + p, p));
    }
    assert(alignment(r, at, at + m, a));
}

pub proof fn index_lower_bound(r: spec_fn(int, int) -> bool, lo: int, hi: int, a: Seq<int>, p: int)
    requires alignment(r, lo, hi, a), 0 <= p < a.len(),
    ensures lo + p <= a[p],
    decreases p,
{
    if p > 0 {
        index_lower_bound(r, lo, hi, a, p - 1);
        assert(a[p - 1] < a[p]);
    }
}

pub proof fn too_short(r: spec_fn(int, int) -> bool, lo: int, hi: int, m: int)
    requires 0 < m && hi - lo < m,
    ensures !feasible(r, lo, hi, m),
{
    if feasible(r, lo, hi, m) {
        let a = choose |a: Seq<int>| a.len() == m && #[trigger] alignment(r, lo, hi, a);
        index_lower_bound(r, lo, hi, a, m - 1);
    }
}

pub proof fn log_past_fit(r: spec_fn(int, int) -> bool, n: int, m: int, base: int, upto: int)
    requires 0 <= base <= upto, base + m > n,
    ensures exact_log(r, n, m, upto) == exact_log(r, n, m, base),
    decreases upto - base,
{
    if upto > base {
        assert(!occurrence(r, n, m, upto - 1));
        log_past_fit(r, n, m, base, upto - 1);
    }
}

pub open spec fn exact_selection(
    r: spec_fn(int, int) -> bool, b: spec_fn(int) -> i16, n: int, m: int, last: usize, bonus: i16,
) -> bool {
    if bonus < 8 {
        first_best(b, exact_log(r, n, m, n), m, Some(last), bonus)
    } else {
        let at = last as int + 1 - m;
        let prior = exact_log(r, n, m, at);
        &&& first_best(b, exact_log(r, n, m, at + 1), m, Some(last), bonus)
        &&& forall |j: int| 0 <= j < prior.len() ==> b(#[trigger] prior[j]) < 8
    }
}

pub open spec fn separators_ok(before_or_after: spec_fn(usize) -> bool, n: int, m: int, t: int, p: int) -> bool {
    (p != 0 || t == 0 || before_or_after((t - 1) as usize)) &&
    (p != m - 1 || t == n - 1 || before_or_after((t + 1) as usize))
}

pub open spec fn exact_relation(
    r: spec_fn(int, int) -> bool, sep: spec_fn(usize) -> bool, n: int, m: int, boundary: bool,
) -> spec_fn(int, int) -> bool {
    |t: int, p: int| r(t, p) && (!boundary || separators_ok(sep, n, m, t, p))
}

pub open spec fn bounded_score(m: int, white: int, bonus: int, left: bool, right: bool) -> int {
    16 * m + white * (m + 1) + bonus
        - (if left { bonus - 6 } else { 0int })
        - (if right { if left { 1int } else { bonus - 7 } } else { 0int })
}

pub open spec fn ascii_upper(c: char, sensitive: bool) -> char {
    if sensitive { c } else { vstd::std_specs::char::to_ascii_uppercase(c) }
}

pub(crate) open spec fn class_bonus_rule(prev: crate::scans::CharClass, curr: crate::scans::CharClass, white: i16, delimiter: i16) -> i16 {
    use crate::scans::CharClass::{Delimiter, Lower, NonWord, Number, Upper, White};
    if prev == White || curr == White { white }
    else if prev == Delimiter { delimiter }
    else if prev == NonWord || curr == NonWord || curr == Delimiter { 8 }
    else if prev == Lower && curr == Upper || prev != Number && curr == Number { 7 }
    else { 0 }
}

}
