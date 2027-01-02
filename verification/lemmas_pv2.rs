use crate::lemmas_algo::{gap_delta, match_gain, resets_chunk, row_ceiling};
use vstd::math::max;
use vstd::prelude::*;

verus! {

pub open spec fn cell_bounds(prefix: int, col: int, h: i16, c: i16) -> bool {
    0 <= h <= row_ceiling(prefix) && 0 <= c <= prefix && c <= col + 1
}

/// One step of the mathematical V2 recurrence. A zero run encodes a gap
/// except at the left edge, whose virtual predecessor is not in a gap.
pub open spec fn dp_cell(
    head: bool, hit: bool, left: int, gap: bool, diagonal: int, run: int, raw: int, initial: int,
) -> (int, int) {
    let skip = left + gap_delta(gap);
    if !hit {
        (max(0, skip), 0)
    } else if head {
        (16 + 2 * raw, 1)
    } else {
        let take = diagonal + match_gain(raw, initial, run);
        (max(skip, take), if skip > take { 0 } else if resets_chunk(raw, initial, run) { 1 } else { run + 1 })
    }
}

/// Relational form of the recurrence. With a fixed diagonal row and fixed
/// boundaries the pair in each column is uniquely determined from the left.
pub open spec fn row_step(
    h: Seq<i16>, c: Seq<i16>, diagonal_h: Seq<i16>, diagonal_c: Seq<i16>,
    text: Seq<char>, bonuses: Seq<i16>, col: int, i: int, needle: char,
) -> bool {
    let run = diagonal_c[i] as int;
    let left = if i == 0 { 0 } else { h[i - 1] as int };
    let gap = i > 0 && c[i - 1] == 0;
    let b = bonuses[col + i] as int;
    let initial = if run > 0 { bonuses[col + i - run] as int } else { 0 };
    (h[i] as int, c[i] as int) == dp_cell(false, text[i] == needle, left, gap,
        diagonal_h[i] as int, run, b, initial)
}

pub open spec fn trace_prefix(
    positions: Seq<usize>, text: Seq<char>, pattern: Seq<char>, offset: int, lo: int, hi: int,
) -> bool {
    positions.len() <= pattern.len()
    && (forall |k: int| 0 <= k < positions.len() ==> {
        let p = #[trigger] positions[k] as int - offset;
        lo <= p <= hi && text[p] == pattern[pattern.len() - 1 - k]
    })
    && (forall |k: int, l: int| 0 <= k < l < positions.len() ==> positions[k] > positions[l])
}

pub open spec fn trace_cells(
    first: Seq<usize>, text: Seq<char>, pattern: Seq<char>, last: int,
    h: spec_fn(int, int) -> i16,
) -> bool {
    first.len() == pattern.len()
    && (forall |r: int| 0 <= r < first.len() ==> (#[trigger] first[r]) <= last && h(r, first[r] as int) > 0)
    && (forall |r: int, s: int| 0 <= r < s < first.len() ==> #[trigger] first[r] < #[trigger] first[s])
    && (forall |r: int, j: int| 0 <= r < first.len() && first[r] <= j <= last
        && #[trigger] h(r, j) > 0 && (j == first[r] || h(r, j) >= h(r, j - 1))
        ==> text[j] == pattern[r])
}

pub open spec fn wins(score: int, col: int, other: int, j: int, forward: bool) -> bool {
    score > other || (score == other && if forward { col <= j } else { j <= col })
}

/// A subsequence is an arbitrary increasing embedding of a pattern prefix.
pub open spec fn embedding(f: Seq<usize>, text: Seq<char>, p: Seq<char>, n: int, end: int) -> bool {
    0 <= n <= p.len() && n <= f.len()
    && (forall |k: int| 0 <= k < n ==> (#[trigger] f[k]) < end && text[f[k] as int] == p[k])
    && (forall |k: int, l: int| 0 <= k < l < n ==> #[trigger] f[k] < #[trigger] f[l])
}

#[verifier::opaque]
pub open spec fn after(f: Seq<usize>, k: int) -> int {
    if k == 0 { 0 } else { f[k-1] as int + 1 }
}

/// The chosen occurrence is the first one after the preceding choice.
#[verifier::opaque]
pub open spec fn greedy_prefix(f: Seq<usize>, text: Seq<char>, p: Seq<char>, n: int, end: int) -> bool {
    embedding(f, text, p, n, end)
    && (forall |k: int, j: int|
        0 <= k < n && after(f, k) <= j < f[k]
        ==> #[trigger] text[j] != #[trigger] p[k])
}

#[verifier::opaque]
pub open spec fn blocked(f: Seq<usize>, text: Seq<char>, p: Seq<char>, n: int, end: int) -> bool {
    n == p.len() || (forall |j: int| after(f, n) <= j < end
        ==> #[trigger] text[j] != p[n])
}

pub proof fn greedy_dominates(f: Seq<usize>, other: Seq<usize>, text: Seq<char>, p: Seq<char>, n: int, end: int, k: int)
    requires
        greedy_prefix(f, text, p, n, end), embedding(other, text, p, p.len() as int, end),
        0 <= k < n,
    ensures f[k] <= other[k],
    decreases k,
{
    reveal(greedy_prefix);
    if k > 0 {
        greedy_dominates(f, other, text, p, n, end, k - 1);
        assert(other[k-1] < other[k]);
    }
    if other[k] < f[k] {
        reveal(after);
        assert(after(f, k) <= other[k]);
        assert(text[other[k] as int] != p[k]);
    }
}

#[verifier::opaque]
pub open spec fn subsequence(text: Seq<char>, p: Seq<char>, end: int) -> bool {
    exists |other: Seq<usize>| #[trigger] embedding(other, text, p, p.len() as int, end)
}

pub proof fn greedy_complete(f: Seq<usize>, text: Seq<char>, p: Seq<char>, n: int, end: int)
    requires greedy_prefix(f, text, p, n, end), blocked(f, text, p, n, end),
    ensures (n == p.len()) == subsequence(text, p, end),
{
    reveal(greedy_prefix);
    reveal(blocked);
    reveal(subsequence);
    if n == p.len() {
        assert(embedding(f, text, p, p.len() as int, end));
    } else if exists |other: Seq<usize>| #[trigger] embedding(other, text, p, p.len() as int, end) {
        let other = choose |other: Seq<usize>| #[trigger] embedding(other, text, p, p.len() as int, end);
        if n > 0 {
            greedy_dominates(f, other, text, p, n, end, n - 1);
            assert(other[n-1] < other[n]);
        }
        reveal(after);
        assert(after(f, n) <= other[n]);
        assert(text[other[n] as int] != p[n]);
    }
}

#[verifier::opaque]
pub open spec fn last_choice(f: Seq<usize>, text: Seq<char>, p: Seq<char>, n: int, end: int, last: int) -> bool {
    if n == 0 { last == 0 }
    else if n < p.len() { last == f[n-1] }
    else {
        f[n-1] <= last < end && text[last] == p[n-1]
        && (forall |j: int| last < j < end ==> #[trigger] text[j] != p[n-1])
    }
}

pub open spec fn first_step(h: Seq<i16>, c: Seq<i16>, text: Seq<char>, b: Seq<i16>, i: int, needle: char) -> bool {
    let left = if i == 0 { 0 } else { h[i-1] as int };
    let gap = i > 0 && c[i-1] == 0;
    (h[i] as int, c[i] as int) == dp_cell(true, text[i] == needle, left, gap, 0, 0, b[i] as int, 0)
}

/// Up to (and including) the first threshold hit in a forward search.
pub open spec fn single_stop(text: Seq<char>, b: Seq<i16>, needle: char, forward: bool, end: int) -> bool {
    0 <= end <= text.len()
    && (forall |j: int| 0 <= j < end - 1 && #[trigger] text[j] == needle ==> !forward || b[j] < 8)
    && (end < text.len() ==> forward && end > 0 && text[end-1] == needle && b[end-1] >= 8)
}

pub open spec fn fold_text(text: Seq<char>, fold: spec_fn(char) -> char) -> Seq<char> {
    Seq::new(text.len(), |i: int| fold(text[i]))
}

pub proof fn scan_post(first: Seq<usize>, folded: Seq<char>, text: Seq<char>, pattern: Seq<char>, count: int, end: int, last: int)
    requires
        0 <= end <= text.len() == folded.len(),
        forall |j: int| 0 <= j < end ==> #[trigger] text[j] == folded[j],
        greedy_prefix(first, folded, pattern, count, end),
        last_choice(first, folded, pattern, count, end, last),
        end < text.len() ==> count == pattern.len(),
        blocked(first, folded, pattern, count, end),
    ensures
        greedy_prefix(first, text, pattern, count, end),
        last_choice(first, text, pattern, count, end, last),
        (count == pattern.len()) == subsequence(folded, pattern, text.len() as int),
{
    reveal(greedy_prefix);
    reveal(last_choice);
    assert forall |k: int, j: int| 0 <= k < count && after(first, k) <= j < first[k]
        implies #[trigger] text[j] != #[trigger] pattern[k] by {
        assert(after(first, k) >= 0) by { reveal(after); }
        assert(folded[j] != pattern[k] && text[j] == folded[j]);
    }
    if end == text.len() {
        greedy_complete(first, folded, pattern, count, end);
    } else {
        reveal(subsequence);
        assert(embedding(first, folded, pattern, pattern.len() as int, text.len() as int));
    }
}

pub proof fn greedy_init(f: Seq<usize>, text: Seq<char>, p: Seq<char>)
    requires p.len() > 0,
    ensures greedy_prefix(f, text, p, 0, 0), blocked(f, text, p, 0, 0), last_choice(f, text, p, 0, 0, 0),
{
    reveal(greedy_prefix);
    reveal(blocked);
    reveal(last_choice);
    reveal(after);
}

pub proof fn greedy_advance(
    f: Seq<usize>, next: Seq<usize>, text: Seq<char>, p: Seq<char>,
    n: int, nn: int, i: int, last: int, next_last: int,
)
    requires
        f.len() == next.len() == p.len(), 0 < p.len(), 0 <= n <= p.len(), 0 <= i < text.len(), i <= usize::MAX,
        greedy_prefix(f, text, p, n, i), blocked(f, text, p, n, i), last_choice(f, text, p, n, i, last),
        if text[i] == p[vstd::math::min(n, p.len() - 1)] {
            next_last == i && if n < p.len() { nn == n + 1 && next == f.update(n, i as usize) }
                else { nn == n && next == f }
        } else { nn == n && next == f && next_last == last },
    ensures
        greedy_prefix(next, text, p, nn, i + 1), blocked(next, text, p, nn, i + 1),
        last_choice(next, text, p, nn, i + 1, next_last),
{
    reveal(greedy_prefix);
    reveal(blocked);
    reveal(last_choice);
    assert(n <= nn <= n + 1);
    if n < nn {
        assert(n < p.len());
        assert(text[i] == p[n]);
        assert(next[n] == i);
    }
    assert forall |k: int| 0 <= k < n implies #[trigger] next[k] == f[k] by {
        if next != f { assert(next == f.update(n, i as usize)); }
    }
    assert forall |k: int| 0 <= k < nn implies #[trigger] next[k] < i + 1
        && text[next[k] as int] == p[k] by {
        if k < n {
            assert(f[k] < i && text[f[k] as int] == p[k]);
        } else {
            assert(k == n);
            assert(next[k] == i && text[i] == p[k]);
        }
    }
    assert forall |k: int, l: int| 0 <= k < l < nn implies #[trigger] next[k] < #[trigger] next[l] by {
        if l < n { assert(f[k] < f[l]); }
        else { assert(f[k] < i); }
    }
    assert forall |k: int, j: int| 0 <= k < nn
        && after(next, k) <= j < next[k]
        implies #[trigger] text[j] != #[trigger] p[k] by {
        assert(0 <= after(f, k) == after(next, k)) by { reveal(after); }
        if k < n { assert(text[j] != p[k]); }
    }
    if n < nn {
        assert(after(next, nn) == i + 1) by { reveal(after); }
    } else {
        assert(after(next, nn) == after(f, n)) by { reveal(after); }
    }
}

}

verus! {

pub open spec fn row_start(first: Seq<usize>, width: int, r: int) -> int {
    r * width + (first[r] as int - first[0])
}

pub open spec fn row_end(width: int, r: int) -> int {
    (r + 1) * width
}

/// The written suffix of row r and its corresponding diagonal suffix.
pub open spec fn written(s: Seq<i16>, first: Seq<usize>, width: int, r: int) -> Seq<i16> {
    s.subrange(row_start(first, width, r), row_end(width, r))
}

pub open spec fn diagonals(s: Seq<i16>, first: Seq<usize>, width: int, r: int) -> Seq<i16> {
    s.subrange(row_start(first, width, r) - width - 1, row_end(width, r) - width - 1)
}

#[verifier::opaque]
pub open spec fn matrix_row(
    h: Seq<i16>, c: Seq<i16>, first: Seq<usize>, text: Seq<char>, pattern: Seq<char>,
    b: Seq<i16>, width: int, r: int,
) -> bool {
    let start = first[r] as int;
    let end = first[0] as int + width;
    let rh = written(h, first, width, r);
    let rc = written(c, first, width, r);
    rh[0] > 0
    && (forall |j: int| 0 <= j < end - start ==> #[trigger] cell_bounds(r + 1, start + j, rh[j], rc[j]))
    && (forall |j: int| 0 <= j < end - start && #[trigger] text[start + j] != pattern[r] ==>
        rh[j] <= if j == 0 { 0 } else { rh[j-1] }
        && (rh[j] > 0 ==> j > 0 && rh[j] < rh[j-1]))
    && (r == 0 || (forall |j: int| 0 <= j < end - start ==> #[trigger] row_step(
        rh, rc, diagonals(h, first, width, r), diagonals(c, first, width, r),
        text.subrange(start, end), b, start, j, pattern[r])))
}

#[verifier::nonlinear]
pub proof fn row_math(width: int, r: int, m: int)
    requires 0 < width, 0 <= r < m,
    ensures 0 <= r * width < (r + 1) * width <= m * width,
        (r + 1) * width == r * width + width,
        (r - 1) * width == r * width - width,
        r > 0 ==> (r - 1) * width >= 0,
{}

pub proof fn earlier_row(width: int, r: int, next: int, m: int)
    requires 0 < width, 0 <= r < next < m,
    ensures row_end(width, r) <= next * width,
{
    row_math(width, r, next);
}

pub proof fn keep_row(
    h0: Seq<i16>, c0: Seq<i16>, h: Seq<i16>, c: Seq<i16>, first: Seq<usize>, text: Seq<char>,
    pattern: Seq<char>, b: Seq<i16>, width: int, r: int, upto: int,
)
    requires
        0 <= r < first.len(), 0 < width, first[0] <= first[r] < first[0] + width,
        r == 0 || first[r] > first[0],
        row_end(width, r) <= upto <= h.len() == c.len() == h0.len() == c0.len(),
        h.take(upto) == h0.take(upto), c.take(upto) == c0.take(upto),
        matrix_row(h0, c0, first, text, pattern, b, width, r),
    ensures matrix_row(h, c, first, text, pattern, b, width, r),
{
    reveal(matrix_row);
    row_math(width, r, first.len() as int);
    keep_subrange(h0, h, upto, row_start(first, width, r), row_end(width, r));
    keep_subrange(c0, c, upto, row_start(first, width, r), row_end(width, r));
    if r > 0 {
        keep_subrange(h0, h, upto, row_start(first, width, r)-width-1, row_end(width, r)-width-1);
        keep_subrange(c0, c, upto, row_start(first, width, r)-width-1, row_end(width, r)-width-1);
        assert(diagonals(h, first, width, r) == diagonals(h0, first, width, r));
        assert(diagonals(c, first, width, r) == diagonals(c0, first, width, r));
    }
    assert(written(h, first, width, r) == written(h0, first, width, r));
    assert(written(c, first, width, r) == written(c0, first, width, r));
    assert(matrix_row(h0, c0, first, text, pattern, b, width, r));
}

pub proof fn keep_subrange(a: Seq<i16>, b: Seq<i16>, upto: int, lo: int, hi: int)
    requires 0 <= lo <= hi <= upto <= a.len() == b.len(), a.take(upto) == b.take(upto),
    ensures a.subrange(lo, hi) == b.subrange(lo, hi),
{
    assert(a.subrange(lo, hi) =~= b.subrange(lo, hi)) by {
        assert forall |i: int| 0 <= i < hi - lo implies a.subrange(lo, hi)[i] == b.subrange(lo, hi)[i] by {
            assert(a.subrange(lo, hi)[i] == a[lo + i]);
            assert(b.subrange(lo, hi)[i] == b[lo + i]);
            assert(a.take(upto)[lo + i] == a[lo + i]);
            assert(b.take(upto)[lo + i] == b[lo + i]);
        }
    }
}

pub proof fn seed_row(
    h: Seq<i16>, c: Seq<i16>, h0: Seq<i16>, c0: Seq<i16>, first: Seq<usize>,
    text: Seq<char>, pattern: Seq<char>, b: Seq<i16>, width: int,
)
    requires
        first.len() > 0, pattern.len() > 0,
        width > 0, first[0] as int + width <= text.len() == h0.len() == c0.len() == b.len(),
        b[first[0] as int] >= 0,
        text[first[0] as int] == pattern[0],
        written(h, first, width, 0) == h0.subrange(first[0] as int, first[0] as int + width),
        written(c, first, width, 0) == c0.subrange(first[0] as int, first[0] as int + width),
        forall |j: int| 0 <= j < text.len() ==> #[trigger] first_step(h0, c0, text, b, j, pattern[0]),
        forall |j: int| 0 <= j < text.len() ==> #[trigger] cell_bounds(1, j, h0[j], c0[j]),
    ensures matrix_row(h, c, first, text, pattern, b, width, 0),
{
    reveal(matrix_row);
    let f0 = first[0] as int;
    assert(first_step(h0, c0, text, b, f0, pattern[0]));
    assert forall |j: int| 0 <= j < width && #[trigger] text[f0 + j] != pattern[0]
        implies written(h, first, width, 0)[j] <= (if j == 0 { 0 } else { written(h, first, width, 0)[j-1] })
            && (written(h, first, width, 0)[j] > 0 ==> j > 0 && written(h, first, width, 0)[j] < written(h, first, width, 0)[j-1]) by {
        assert(j > 0);
        assert(first_step(h0, c0, text, b, f0 + j, pattern[0]));
        assert(cell_bounds(1, f0 + j - 1, h0[f0+j-1], c0[f0+j-1]));
    }
    assert forall |j: int| 0 <= j < width implies #[trigger] cell_bounds(1, f0 + j,
        written(h, first, width, 0)[j], written(c, first, width, 0)[j]) by {
        assert(cell_bounds(1, f0 + j, h0[f0 + j], c0[f0 + j]));
    }
}

pub proof fn diagonal_bounds(
    h: Seq<i16>, c: Seq<i16>, first: Seq<usize>, text: Seq<char>, pattern: Seq<char>,
    b: Seq<i16>, width: int, r: int,
)
    requires
        0 < r < first.len(), 0 < width, first[0] <= first[r-1] < first[r] < first[0] + width,
        r * width <= h.len() == c.len(),
        matrix_row(h, c, first, text, pattern, b, width, r-1),
    ensures
        forall |j: int| 0 <= j < first[0] as int + width - first[r] ==>
            #[trigger] cell_bounds(r, first[r] as int + j - 1,
                diagonals(h, first, width, r)[j], diagonals(c, first, width, r)[j]),
{
    reveal(matrix_row);
    row_math(width, r, first.len() as int);
    assert forall |j: int| 0 <= j < first[0] as int + width - first[r] implies
        #[trigger] cell_bounds(r, first[r] as int + j - 1, diagonals(h, first, width, r)[j],
            diagonals(c, first, width, r)[j]) by {
        let k = first[r] as int + j - 1 - first[r-1];
        assert(cell_bounds(r, first[r-1] as int + k, written(h, first, width, r-1)[k],
            written(c, first, width, r-1)[k]));
    }
}

}

verus! {

pub open spec fn grid_input(first: Seq<usize>, text: Seq<char>, pattern: Seq<char>, b: Seq<i16>, width: int) -> bool {
    0 < width && 1 < first.len() == pattern.len() && first.len() <= 1000
    && first[0] as int + width <= text.len() == b.len()
    && embedding(first, text, pattern, first.len() as int, first[0] as int + width)
    && (forall |j: int| 0 <= j < b.len() ==> 0 <= #[trigger] b[j] <= 10)
}

pub open spec fn grid_prefix(
    h: Seq<i16>, c: Seq<i16>, first: Seq<usize>, text: Seq<char>, pattern: Seq<char>,
    b: Seq<i16>, width: int, rows: int,
) -> bool {
    forall |r: int| 0 <= r < rows ==> #[trigger] matrix_row(h, c, first, text, pattern, b, width, r)
}

pub proof fn grid_advance(
    h0: Seq<i16>, c0: Seq<i16>, h: Seq<i16>, c: Seq<i16>, first: Seq<usize>, text: Seq<char>,
    pattern: Seq<char>, b: Seq<i16>, width: int, row: int,
)
    requires
        grid_input(first, text, pattern, b, width), 0 < row < first.len(),
        row * width <= h.len() == h0.len() == c.len() == c0.len(),
        h.take(row * width) == h0.take(row * width), c.take(row * width) == c0.take(row * width),
        grid_prefix(h0, c0, first, text, pattern, b, width, row),
        matrix_row(h, c, first, text, pattern, b, width, row),
    ensures grid_prefix(h, c, first, text, pattern, b, width, row + 1),
{
    assert forall |r: int| 0 <= r <= row implies #[trigger] matrix_row(h, c, first, text, pattern, b, width, r) by {
        if r < row {
            earlier_row(width, r, row, first.len() as int);
            assert(matrix_row(h0, c0, first, text, pattern, b, width, r));
            keep_row(h0, c0, h, c, first, text, pattern, b, width, r, row * width);
        }
    }
}

}

verus! {

pub proof fn matrix_trace(
    h: Seq<i16>, c: Seq<i16>, first: Seq<usize>, text: Seq<char>, pattern: Seq<char>,
    b: Seq<i16>, width: int,
)
    requires
        grid_input(first, text, pattern, b, width),
        h.len() == c.len() == first.len() * width,
        grid_prefix(h, c, first, text, pattern, b, width, first.len() as int),
    ensures trace_cells(first, text, pattern, first[0] as int + width - 1,
        |r: int, j: int| h[crate::lemmas_algo::matrix_slot(r, width, j, first[0] as int)]),
{
    reveal(matrix_row);
    let last = first[0] as int + width - 1;
    let score = |r: int, j: int| h[crate::lemmas_algo::matrix_slot(r, width, j, first[0] as int)];
    assert forall |r: int| 0 <= r < first.len() implies (#[trigger] first[r]) <= last && score(r, first[r] as int) > 0 by {
        row_math(width, r, first.len() as int);
        assert(matrix_row(h, c, first, text, pattern, b, width, r));
        assert(written(h, first, width, r)[0] == score(r, first[r] as int));
    }
    assert forall |r: int, j: int| 0 <= r < first.len() && first[r] <= j <= last
        && #[trigger] score(r, j) > 0 && (j == first[r] || score(r, j) >= score(r, j - 1))
        implies text[j] == pattern[r] by {
        row_math(width, r, first.len() as int);
        assert(matrix_row(h, c, first, text, pattern, b, width, r));
        let k = j - first[r] as int;
        assert(written(h, first, width, r)[k] == score(r, j));
        if k == 0 {
            assert(text[first[r] as int] == pattern[r]);
        } else {
            assert(written(h, first, width, r)[k-1] == score(r, j-1));
            if text[first[r] as int + k] != pattern[r] {
                assert(written(h, first, width, r)[k] < written(h, first, width, r)[k-1]);
            }
        }
    }
}

}

verus! {

pub open spec fn byte_hit(byte: u8, needle: u8, case_sensitive: bool) -> bool {
    byte == needle || (!case_sensitive && b'a' <= needle <= b'z' && byte as int + 32 == needle)
}

pub open spec fn byte_find(bytes: Seq<u8>, needle: u8, case_sensitive: bool, from: int, found: Option<usize>) -> bool {
    (found.is_some() ==> from <= found.unwrap() < bytes.len() && byte_hit(bytes[found.unwrap() as int], needle, case_sensitive))
    && (forall |j: int| from <= j < (if found.is_some() { found.unwrap() as int } else { bytes.len() as int })
        ==> !byte_hit(#[trigger] bytes[j], needle, case_sensitive))
}

pub open spec fn single_best(
    bytes: Seq<u8>, needle: u8, case_sensitive: bool, forward: bool, end: int,
    bonus: spec_fn(int) -> i16, score: int, best: Option<usize>,
) -> bool {
    (best.is_some() ==> best.unwrap() < end && byte_hit(bytes[best.unwrap() as int], needle, case_sensitive)
        && score == 16 + 2 * bonus(best.unwrap() as int))
    && (best.is_none() ==> score == 0)
    && (forall |j: int| 0 <= j < end && byte_hit(#[trigger] bytes[j], needle, case_sensitive) ==>
        best.is_some() && wins(score, best.unwrap() as int, 16 + 2 * bonus(j), j, forward))
}

}

verus! {

pub open spec fn fold_byte(b: u8, case_sensitive: bool) -> int {
    if !case_sensitive && b'A' <= b <= b'Z' { b as int + 32 } else { b as int }
}

pub open spec fn first_byte(bytes: Seq<u8>, needle: u8, cs: bool, lo: int, hi: int, found: Option<usize>) -> bool {
    (found.is_some() ==> lo <= found.unwrap() < hi && fold_byte(bytes[found.unwrap() as int], cs) == needle)
    && (forall |j: int| lo <= j < (if found.is_some() { found.unwrap() as int } else { hi })
        ==> fold_byte(#[trigger] bytes[j], cs) != needle)
}

#[verifier::opaque]
pub open spec fn two_head(bytes: Seq<u8>, needle: u8, cs: bool, b: spec_fn(int) -> i16, end: int) -> (int, int)
    decreases end,
{
    if end <= 0 { (0, 0) } else {
        let left = two_head(bytes, needle, cs, b, end - 1);
        dp_cell(true, fold_byte(bytes[end - 1], cs) == needle, left.0, end > 1 && left.1 == 0,
            0, 0, b(end - 1) as int, 0)
    }
}

#[verifier::opaque]
pub open spec fn two_tail(bytes: Seq<u8>, p0: u8, p1: u8, cs: bool, b: spec_fn(int) -> i16, start: int, end: int) -> (int, int)
    decreases end,
{
    if end <= start || end <= 0 { (0, 0) } else {
        let left = two_tail(bytes, p0, p1, cs, b, start, end - 1);
        let diag = two_head(bytes, p0, cs, b, end - 1);
        dp_cell(false, fold_byte(bytes[end - 1], cs) == p1, left.0, end - 1 > start && left.1 == 0,
            diag.0, diag.1, b(end - 1) as int, if diag.1 > 0 { b(end - 2) as int } else { 0 })
    }
}

pub proof fn two_head_step(bytes: Seq<u8>, p: u8, cs: bool, b: spec_fn(int) -> i16, i: int)
    requires i >= 0,
    ensures two_head(bytes, p, cs, b, i + 1) == dp_cell(true, fold_byte(bytes[i], cs) == p,
        two_head(bytes, p, cs, b, i).0, i > 0 && two_head(bytes, p, cs, b, i).1 == 0, 0, 0, b(i) as int, 0),
{
    reveal(two_head);
}

pub proof fn two_tail_step(bytes: Seq<u8>, p0: u8, p1: u8, cs: bool, b: spec_fn(int) -> i16, start: int, i: int)
    requires 0 <= start <= i,
    ensures two_tail(bytes, p0, p1, cs, b, start, i + 1) == dp_cell(false, fold_byte(bytes[i], cs) == p1,
        two_tail(bytes, p0, p1, cs, b, start, i).0, i > start && two_tail(bytes, p0, p1, cs, b, start, i).1 == 0,
        two_head(bytes, p0, cs, b, i).0, two_head(bytes, p0, cs, b, i).1, b(i) as int,
        if two_head(bytes, p0, cs, b, i).1 > 0 { b(i-1) as int } else { 0 }),
{
    reveal(two_tail);
}

pub open spec fn stored_two(
    hs: Seq<i16>, cs: Seq<i16>, l: int, r: int, cell: spec_fn(int) -> (int, int),
) -> bool {
    forall |j: int| l <= j < r ==> (#[trigger] hs[j] as int, #[trigger] cs[j] as int) == cell(j)
}

}

verus! {

pub open spec fn two_bonuses(bytes: Seq<u8>, initial: int, class_of: spec_fn(u8) -> int, table: spec_fn(int, int) -> i16)
    -> spec_fn(int) -> i16
{
    |i: int| table(if i == 0 { initial } else { class_of(bytes[i-1]) }, class_of(bytes[i]))
}

pub open spec fn two_text(bytes: Seq<u8>, cs: bool) -> Seq<char> {
    Seq::new(bytes.len(), |i: int| (fold_byte(bytes[i], cs) as u8) as char)
}

pub proof fn two_trace(bytes: Seq<u8>, p0: u8, p1: u8, case_sensitive: bool, b: spec_fn(int) -> i16,
    first: Seq<usize>, h0: Seq<i16>, h1: Seq<i16>, c0: Seq<i16>, c1: Seq<i16>)
    requires
        first.len() == 2,
        first[0] < first[1] < bytes.len() == h0.len() == h1.len() == c0.len() == c1.len(),
        fold_byte(bytes[first[0] as int], case_sensitive) == p0,
        fold_byte(bytes[first[1] as int], case_sensitive) == p1,
        h0[first[0] as int] > 0, h1[first[1] as int] > 0,
        stored_two(h0, c0, 0, bytes.len() as int, |j: int| two_head(bytes, p0, case_sensitive, b, j + 1)),
        stored_two(h1, c1, first[1] as int, bytes.len() as int,
            |j: int| two_tail(bytes, p0, p1, case_sensitive, b, first[1] as int, j + 1)),
    ensures
        trace_cells(first, two_text(bytes, case_sensitive), seq![p0 as char, p1 as char], bytes.len() as int - 1,
            |r: int, j: int| if r == 0 { h0[j] } else { h1[j] }),
{
    let score = |r: int, j: int| if r == 0 { h0[j] } else { h1[j] };
    let text = two_text(bytes, case_sensitive);
    let p = seq![p0 as char, p1 as char];
    assert forall |r: int, j: int| 0 <= r < 2 && first[r] <= j < bytes.len()
        && #[trigger] score(r, j) > 0 && (j == first[r] || score(r, j) >= score(r, j-1))
        implies text[j] == p[r] by {
        if r == 0 {
            if j > first[0] {
                two_head_step(bytes, p0, case_sensitive, b, j);
                assert((h0[j] as int, c0[j] as int) == two_head(bytes, p0, case_sensitive, b, j + 1));
                assert((h0[j-1] as int, c0[j-1] as int) == two_head(bytes, p0, case_sensitive, b, j));
                assert(fold_byte(bytes[j], case_sensitive) == p0);
            }
        } else {
            if j > first[1] {
                two_tail_step(bytes, p0, p1, case_sensitive, b, first[1] as int, j);
                assert((h1[j] as int, c1[j] as int) == two_tail(bytes, p0, p1, case_sensitive, b, first[1] as int, j + 1));
                assert((h1[j-1] as int, c1[j-1] as int) == two_tail(bytes, p0, p1, case_sensitive, b, first[1] as int, j));
                assert(fold_byte(bytes[j], case_sensitive) == p1);
            }
        }
    }
}

}

verus! {

pub open spec fn first_hit(hit: spec_fn(char, int) -> bool, needle: char, lo: int, hi: int, at: Option<usize>) -> bool {
    if let Some(i) = at {
        lo <= i < hi && hit(needle, i as int)
        && (forall |j: int| lo <= j < i ==> !#[trigger] hit(needle, j))
    } else {
        forall |j: int| lo <= j < hi ==> !#[trigger] hit(needle, j)
    }
}

pub open spec fn last_hit(hit: spec_fn(char, int) -> bool, needle: char, lo: int, hi: int, at: Option<usize>) -> bool {
    if let Some(i) = at {
        lo <= i < hi && hit(needle, i as int)
        && (forall |j: int| i < j < hi ==> !#[trigger] hit(needle, j))
    } else {
        forall |j: int| lo <= j < hi ==> !#[trigger] hit(needle, j)
    }
}

pub open spec fn leftmost(hit: spec_fn(char, int) -> bool, needle: char, lo: int, hi: int) -> Option<usize> {
    choose |at: Option<usize>| #[trigger] first_hit(hit, needle, lo, hi, at)
}

pub proof fn first_hit_unique(hit: spec_fn(char, int) -> bool, needle: char, lo: int, hi: int, at: Option<usize>)
    requires first_hit(hit, needle, lo, hi, at),
    ensures at == leftmost(hit, needle, lo, hi),
{
    let other = leftmost(hit, needle, lo, hi);
    if let Some(o) = other { assert(hit(needle, o as int)); }
    if let Some(i) = at { assert(hit(needle, i as int)); }
}

/// The endpoint after one past the earliest embedding of a pattern prefix.
#[verifier::opaque]
pub open spec fn greedy_end(p: Seq<char>, hit: spec_fn(char, int) -> bool, n: int, prefix: int) -> Option<int>
    decreases prefix,
{
    if prefix <= 0 { Some(0) }
    else if let Some(lo) = greedy_end(p, hit, n, prefix - 1) {
        match leftmost(hit, p[prefix - 1], lo, n) {
            Some(i) => Some(i as int + 1),
            None => None,
        }
    } else { None }
}

pub proof fn greedy_endpoint(p: Seq<char>, hit: spec_fn(char, int) -> bool, n: int, k: int, lo: int, at: Option<usize>)
    requires 0 <= k < p.len(), greedy_end(p, hit, n, k) == Some(lo), first_hit(hit, p[k], lo, n, at),
    ensures greedy_end(p, hit, n, k + 1) == match at { Some(i) => Some(i as int + 1), None => None },
{
    reveal(greedy_end);
    first_hit_unique(hit, p[k], lo, n, at);
}

pub proof fn greedy_no_extension(p: Seq<char>, hit: spec_fn(char, int) -> bool, n: int, lo: int, hi: int)
    requires 0 <= lo <= hi, greedy_end(p, hit, n, lo).is_none(),
    ensures greedy_end(p, hit, n, hi).is_none(),
    decreases hi - lo,
{
    reveal(greedy_end);
    if lo < hi { greedy_no_extension(p, hit, n, lo, hi - 1); }
}

}

verus! {
pub proof fn completed_grid(first: Seq<usize>, text: Seq<char>, pattern: Seq<char>, b: Seq<i16>, last: int)
    requires
        1 < first.len() == pattern.len() <= 1000,
        text.len() == b.len(),
        greedy_prefix(first, text, pattern, pattern.len() as int, text.len() as int),
        last_choice(first, text, pattern, pattern.len() as int, text.len() as int, last),
        forall |i: int| 0 <= i < b.len() ==> 0 <= #[trigger] b[i] <= 10,
    ensures first[0] <= last < text.len(),
        grid_input(first, text, pattern, b, last - first[0] + 1),
{
    reveal(greedy_prefix);
    reveal(last_choice);
    assert(first[0] < first[first.len()-1]);
    assert forall |k: int| 0 <= k < first.len() implies #[trigger] first[k] <= last by {
        if k < first.len() - 1 { assert(first[k] < first[first.len()-1]); }
    }
    assert(embedding(first, text, pattern, pattern.len() as int, last + 1));
}
}
