use super::matching::{
    BONUS_BOUNDARY, V2_MAX_PATTERN, first_match_score, first_row, matrix_index, score_cell,
};

verified_kernel! {
    #[inline]
    fn fill_v2_row<const LAST: bool>(
        h: &mut [i16], c: &mut [i16], diag_h: &[i16], diag_c: &[i16],
        text: &[char], bonuses: &[i16], col: usize, needle: char, forward: bool
    ) -> [best: (i16, usize)]
    ghost [row: int]
    requires [
        1 <= row < V2_MAX_PATTERN,
        0 < col, 0 < text.len(), text[0] == needle,
        col as int + text.len() <= bonuses.len(),
        old(h).len() == text.len(), old(c).len() == text.len(),
        diag_h.len() == text.len(), diag_c.len() == text.len(),
        forall |i: int| 0 <= i < bonuses.len() ==> 0 <= #[trigger] bonuses[i] <= MAX_BONUS,
        forall |i: int| 0 <= i < text.len() ==> crate::lemmas_pv2::cell_bounds(
            row, col + i - 1, #[trigger] diag_h[i], #[trigger] diag_c[i]),
    ]
    ensures [
        final(h).len() == text.len(), final(c).len() == text.len(),
        forall |i: int| 0 <= i < text.len() ==> #[trigger] crate::lemmas_pv2::row_step(
            final(h)@, final(c)@, diag_h@, diag_c@, text@, bonuses@, col as int, i, needle),
        forall |i: int| 0 <= i < text.len() ==> crate::lemmas_pv2::cell_bounds(
            row + 1, col + i, #[trigger] final(h)[i], #[trigger] final(c)[i]),
        final(h)[0] > 0,
        forall |i: int| 0 <= i < text.len() && #[trigger] text[i] != needle ==>
            final(h)[i] <= if i == 0 { 0 } else { final(h)[i-1] }
            && (final(h)[i] > 0 ==> i > 0 && final(h)[i] < final(h)[i-1]),
        LAST ==> col <= best.1 < col as int + text.len() && best.0 == final(h)[best.1 - col],
        LAST ==> forall |i: int| 0 <= i < text.len() ==> crate::lemmas_pv2::wins(
            best.0 as int, best.1 as int, #[trigger] final(h)[i] as int, col + i, forward),
        !LAST ==> best == (0i16, 0usize),
    ] {
        let mut in_gap = false;
        let mut left = 0;
        let (mut best, mut best_at) = (0, 0);
        // Like the zipped iterators, bound the loop by every stream once
        // rather than testing each slice index on every cell.
        let n = text.len().min(h.len()).min(c.len()).min(diag_h.len()).min(diag_c.len());
        let row_bonuses = &bonuses[col..];
        let n = n.min(row_bonuses.len());
        verified_for!(i in 0..n, seen, invariant [
            n == text.len(), row_bonuses@ == bonuses@.subrange(col as int, bonuses.len() as int),
            1 <= row < V2_MAX_PATTERN,
            0 < col, 0 < text.len(), text[0] == needle,
            col as int + text.len() <= bonuses.len(),
            h.len() == text.len(), c.len() == text.len(),
            diag_h.len() == text.len(), diag_c.len() == text.len(),
            forall |k: int| 0 <= k < bonuses.len() ==> 0 <= #[trigger] bonuses[k] <= MAX_BONUS,
            forall |k: int| 0 <= k < text.len() ==> crate::lemmas_pv2::cell_bounds(
                row, col + k - 1, #[trigger] diag_h[k], #[trigger] diag_c[k]),
            0 <= seen.index@ <= text.len(),
            0 <= left <= crate::lemmas_algo::row_ceiling(row + 1),
            left == if seen.index@ == 0 { 0 } else { h[seen.index@-1] },
            in_gap == (seen.index@ > 0 && c[seen.index@-1] == 0),
            forall |k: int| 0 <= k < seen.index@ ==> #[trigger] crate::lemmas_pv2::row_step(
                h@, c@, diag_h@, diag_c@, text@, bonuses@, col as int, k, needle),
            forall |k: int| 0 <= k < seen.index@ ==> crate::lemmas_pv2::cell_bounds(
                row + 1, col + k, #[trigger] h[k], #[trigger] c[k]),
            seen.index@ > 0 ==> h[0] > 0,
            forall |k: int| 0 <= k < seen.index@ && #[trigger] text[k] != needle ==>
                h[k] <= if k == 0 { 0 } else { h[k-1] }
                && (h[k] > 0 ==> k > 0 && h[k] < h[k-1]),
            !LAST || seen.index@ == 0 ==> best == 0 && best_at == 0,
            LAST && seen.index@ > 0 ==> col <= best_at < col as int + seen.index@ && best == h[best_at - col],
            LAST ==> forall |k: int| 0 <= k < seen.index@ ==> crate::lemmas_pv2::wins(
                best as int, best_at as int, #[trigger] h[k] as int, col + k, forward),
        ] {
            let diag = (diag_h[i], diag_c[i]);
            let bonus = row_bonuses[i];
            let hit = text[i] == needle;
            v2_ghost!(hh: Seq<i16> = (h@));
            v2_ghost!(cc: Seq<i16> = (c@));
            v2_ghost!(first_bonus: i16 = (if diag.1 > 0 { bonuses[col + i - diag.1] } else { 0 }));
            kernel_proof! {
                assert(crate::lemmas_pv2::cell_bounds(row, col + i - 1, diag.0, diag.1));
            }
            let initial = v2_closure!([n: i16] -> [b: i16]
                requires [1 <= n <= col as int + i + 1]
                ensures [b == bonuses[col + i + 1 - n]] {
                    bonuses[col + i + 1 - n as usize]
                });
            let cell = v2_call!(score_cell(hit, diag, bonus, initial, left, &mut in_gap), [Ghost(row), first_bonus]);
            h[i] = cell.0;
            c[i] = cell.1;
            kernel_proof! {
                use crate::lemmas_pv2::{cell_bounds, row_step};
                assert(row_step(h@, c@, diag_h@, diag_c@, text@, bonuses@, col as int, i as int, needle));
                assert forall |k: int| 0 <= k < i implies #[trigger] row_step(
                    h@, c@, diag_h@, diag_c@, text@, bonuses@, col as int, k, needle) by {
                    assert(row_step(hh@, cc@, diag_h@, diag_c@, text@, bonuses@, col as int, k, needle));
                }
                assert(cell_bounds(row + 1, col as int + i, h@[i as int], c@[i as int]));
            }
            left = cell.0;
            if LAST && (left > best || (!forward && left == best)) {
                (best, best_at) = (left, col + i);
            }
        });
        (best, best_at)
    }
}

verified_kernel! {
    fn backtrace(
        first: &[usize], best_at: usize, offset: usize, at: impl Fn(usize, usize) -> (i16, i16)
    ) -> [result: (usize, Option<Vec<usize>>)]
    ghost [text: Seq<char>, pattern: Seq<char>, last: int, h: spec_fn(int, int) -> i16]
    requires [
        0 < first.len() <= V2_MAX_PATTERN,
        first[first.len()-1] <= best_at <= last < text.len(),
        offset as int + best_at <= usize::MAX,
        crate::lemmas_pv2::trace_cells(first@, text, pattern, last, h),
        forall |r: usize, j: usize| r < first.len() && first[r as int] <= j <= last
            ==> #[trigger] at.requires((r, j)),
        forall |r: usize, j: usize, cell: (i16, i16)|
            r < first.len() && first[r as int] <= j <= last && #[trigger] at.ensures((r, j), cell)
            ==> cell.0 == h(r as int, j as int),
    ]
    ensures [
        result.1.is_some(), result.1.unwrap().len() == pattern.len(),
        result.0 == result.1.unwrap()@[pattern.len()-1],
        crate::lemmas_pv2::trace_prefix(result.1.unwrap()@, text, pattern, offset as int,
            first[0] as int, best_at as int),
    ] {
        let mut positions = Vec::with_capacity(first.len());
        let (mut row, mut j, mut prefer) = (first.len() - 1, best_at, true);
        v2_loop!(invariant [
            0 < first.len() <= V2_MAX_PATTERN,
            row < first.len(), first[row as int] <= j <= best_at <= last < text.len(),
            offset as int + best_at <= usize::MAX,
            positions.len() + row as int + 1 == pattern.len(),
            crate::lemmas_pv2::trace_cells(first@, text, pattern, last, h),
            crate::lemmas_pv2::trace_prefix(positions@, text, pattern, offset as int,
                first[0] as int, best_at as int),
            forall |k: int| 0 <= k < positions.len() ==> j as int + offset < #[trigger] positions@[k],
            positions.len() > 0 || row + 1 < first.len() ==> j < best_at,
            forall |r: int| 0 <= r < first.len() ==> first[0] <= #[trigger] first[r],
            forall |r: usize, col: usize| r < first.len() && first[r as int] <= col <= last
                ==> #[trigger] at.requires((r, col)),
            forall |r: usize, col: usize, cell: (i16, i16)|
                r < first.len() && first[r as int] <= col <= last && #[trigger] at.ensures((r, col), cell)
                ==> cell.0 == h(r as int, col as int),
        ] decreases [j] {
            let (s, consecutive) = at(row, j);
            let left = if j > first[row] { at(row, j - 1).0 } else { 0 };
            let old_row = row;
            // A positive cell at least as high as its left neighbor is a hit:
            // a gap always lowers a positive score.
            if s > 0 && (s > left || s == left && prefer) {
                kernel_proof! {
                    assert(h(row as int, j as int) == s);
                    assert(text[j as int] == pattern[row as int]);
                }
                positions.push(j + offset);
                if row == 0 {
                    return (j + offset, Some(positions));
                }
                row -= 1;
            }
            kernel_proof! {
                assert(row < old_row || j > first[old_row as int]);
                assert(j > first[row as int]);
            }
            // A row below is only written from its first match onwards. Its
            // existence also means we have already moved left from best_at.
            prefer = consecutive > 1
                || (old_row + 1 < first.len() && j + 1 >= first[old_row + 1]
                    && at(old_row + 1, j + 1).1 > 0);
            j -= 1;
        })
    }
}

verified_kernel! {
    #[inline]
    fn scan_v2(
        text: &mut [char], pattern: &[char], bonuses: &mut [i16], h: &mut [i16], c: &mut [i16],
        first: &mut [usize], initial: usize, forward: bool,
        prepare: impl Fn(char, usize) -> (Option<char>, usize, i16)
    ) -> [scan: (usize, usize, i16, usize, usize, Option<(usize, usize)>)]
    ghost [fold: spec_fn(char) -> char, class: spec_fn(char) -> int, bonus_for: spec_fn(int, int) -> i16]
    requires [
        0 < pattern.len() <= V2_MAX_PATTERN, old(first).len() == pattern.len(),
        old(bonuses).len() == old(text).len(), old(h).len() == old(text).len(), old(c).len() == old(text).len(),
        initial < 7,
        forall |r: char, prev: usize| prev < 7 ==> #[trigger] prepare.requires((r, prev)),
        forall |r: char, prev: usize, prepared: (Option<char>, usize, i16)| prev < 7
            && #[trigger] prepare.ensures((r, prev), prepared) ==>
            prepared.0.unwrap_or(r) == fold(r) && prepared.1 == class(r) && prepared.1 < 7
            && 0 <= prepared.2 <= MAX_BONUS && prepared.2 == bonus_for(prev as int, class(r)),
    ]
    ensures [
        final(text).len() == old(text).len(), final(first).len() == pattern.len(),
        final(bonuses).len() == old(text).len(), final(h).len() == old(text).len(), final(c).len() == old(text).len(),
        scan.0 <= pattern.len(), scan.4 <= final(text).len(),
        scan.4 < final(text).len() ==> pattern.len() == 1 && scan.0 == 1,
        crate::lemmas_pv2::greedy_prefix(final(first)@, final(text)@, pattern@, scan.0 as int, scan.4 as int),
        crate::lemmas_pv2::last_choice(final(first)@, final(text)@, pattern@, scan.0 as int, scan.4 as int, scan.1 as int),
        (scan.0 == pattern.len()) == crate::lemmas_pv2::subsequence(
            crate::lemmas_pv2::fold_text(old(text)@, fold), pattern@, old(text).len() as int),
        forall |j: int| 0 <= j < scan.4 ==> #[trigger] final(text)[j] == fold(old(text)[j]),
        forall |j: int| scan.4 <= j < final(text).len() ==> #[trigger] final(text)[j] == old(text)[j],
        forall |j: int| 0 <= j < scan.4 ==> 0 <= #[trigger] final(bonuses)[j] <= MAX_BONUS
            && final(bonuses)[j] == bonus_for(if j == 0 { initial as int } else { class(old(text)[j-1]) }, class(old(text)[j])),
        forall |j: int| 0 <= j < scan.4 ==> #[trigger] crate::lemmas_pv2::first_step(
            final(h)@, final(c)@, final(text)@, final(bonuses)@, j, pattern[0]),
        forall |j: int| 0 <= j < scan.4 ==> crate::lemmas_pv2::cell_bounds(1, j, #[trigger] final(h)[j], #[trigger] final(c)[j]),
        scan.0 == pattern.len() && pattern.len() > 1 ==> {
            let width = scan.1 as int - final(first)[0] + 1;
            grid_input(final(first)@, final(text)@, pattern@, final(bonuses)@, width)
                && (scan.5.is_some() == (width * pattern.len() <= isize::MAX / 2))
                && (scan.5.is_some() ==> scan.5.unwrap().0 == width
                    && scan.5.unwrap().1 == width * pattern.len())
        },
        scan.0 != pattern.len() || pattern.len() == 1 ==> scan.5.is_none(),
        pattern.len() == 1 ==> crate::lemmas_pv2::single_stop(final(text)@, final(bonuses)@, pattern[0], forward, scan.4 as int),
        pattern.len() == 1 && scan.0 == 1 ==> scan.3 < scan.4 && final(text)[scan.3 as int] == pattern[0]
            && scan.2 == final(h)[scan.3 as int],
        pattern.len() == 1 && scan.0 == 1 ==> forall |j: int| 0 <= j < scan.4 && #[trigger] final(text)[j] == pattern[0]
            ==> crate::lemmas_pv2::wins(scan.2 as int, scan.3 as int, final(h)[j] as int, j, forward),
    ] {
        let m = pattern.len();
        let (mut count, mut last) = (0, 0);
        let (mut best, mut best_at) = (0, 0);
        let (mut previous, mut left, mut in_gap) = (initial, 0, false);
        let head = pattern[0];
        let mut i = 0;
        v2_ghost!(source: Seq<char> = (text@));
        v2_ghost!(folded: Seq<char> = (crate::lemmas_pv2::fold_text(text@, fold)));
        kernel_proof! { crate::lemmas_pv2::greedy_init(first@, folded@, pattern@); }
        kernel_while!([i < text.len()] invariant [
            m == pattern.len(), 0 < m <= V2_MAX_PATTERN, first.len() == m,
            head == pattern[0], 0 <= count <= m, 0 <= i <= text.len(),
            i > 0 ==> previous == class(source@[i-1]), i == 0 ==> previous == initial, previous < 7,
            bonuses.len() == text.len(), h.len() == text.len(), c.len() == text.len(), text.len() == source@.len(),
            source@ == old(text)@,
            folded@ == crate::lemmas_pv2::fold_text(source@, fold),
            forall |r: char, prev: usize| prev < 7 ==> #[trigger] prepare.requires((r, prev)),
            forall |r: char, prev: usize, prepared: (Option<char>, usize, i16)| prev < 7
                && #[trigger] prepare.ensures((r, prev), prepared) ==>
                prepared.0.unwrap_or(r) == fold(r) && prepared.1 == class(r) && prepared.1 < 7
                && 0 <= prepared.2 <= MAX_BONUS && prepared.2 == bonus_for(prev as int, class(r)),
            forall |j: int| 0 <= j < i ==> #[trigger] text[j] == fold(source@[j]),
            forall |j: int| i <= j < text.len() ==> #[trigger] text[j] == source@[j],
            forall |j: int| 0 <= j < i ==> 0 <= #[trigger] bonuses[j] <= MAX_BONUS
                && bonuses[j] == bonus_for(if j == 0 { initial as int } else { class(source@[j-1]) }, class(source@[j])),
            forall |j: int| 0 <= j < i ==> #[trigger] crate::lemmas_pv2::first_step(h@, c@, text@, bonuses@, j, head),
            forall |j: int| 0 <= j < i ==> crate::lemmas_pv2::cell_bounds(1, j, #[trigger] h[j], #[trigger] c[j]),
            crate::lemmas_pv2::greedy_prefix(first@, folded@, pattern@, count as int, i as int),
            crate::lemmas_pv2::blocked(first@, folded@, pattern@, count as int, i as int),
            crate::lemmas_pv2::last_choice(first@, folded@, pattern@, count as int, i as int, last as int),
            left == if i == 0 { 0 } else { h[i-1] }, 0 <= left <= crate::lemmas_algo::row_ceiling(1),
            in_gap == (i > 0 && c[i-1] == 0),
            m == 1 && forward ==> best < 32,
            m == 1 && count == 0 ==> best == 0 && (forall |j: int| 0 <= j < i ==> #[trigger] text[j] != head),
            m == 1 && count == 1 ==> best_at < i && text[best_at as int] == head && best == h[best_at as int],
            m == 1 && count == 1 ==> forall |j: int| 0 <= j < i && #[trigger] text[j] == head
                ==> crate::lemmas_pv2::wins(best as int, best_at as int, h[j] as int, j, forward),
            m == 1 ==> forall |j: int| 0 <= j < i && #[trigger] text[j] == head ==> !forward || bonuses[j] < 8,
        ] decreases [text.len() - i] {
            let original = text[i];
            let (replacement, class, bonus) = prepare(original, previous);
            v2_ghost!(tt: Seq<char> = (text@));
            v2_ghost!(bb: Seq<i16> = (bonuses@));
            v2_ghost!(hh: Seq<i16> = (h@));
            v2_ghost!(cc: Seq<i16> = (c@));
            v2_ghost!(ff: Seq<usize> = (first@));
            v2_ghost!(old_count: int = (count as int));
            v2_ghost!(old_last: int = (last as int));
            let rune = if let Some(rune) = replacement {
                text[i] = rune;
                rune
            } else {
                original
            };
            bonuses[i] = bonus;
            previous = class;
            if rune == pattern[count.min(m - 1)] {
                if count < m {
                    first[count] = i;
                    count += 1;
                }
                last = i;
            }
            let hit = rune == head;
            let cell = first_row(hit, left, bonus, &mut in_gap);
            h[i] = cell.0;
            c[i] = cell.1;
            left = cell.0;
            kernel_proof! {
                use crate::lemmas_pv2::*;
                assert(folded@[i as int] == rune);
                greedy_advance(ff@, first@, folded@, pattern@, old_count@, count as int,
                    i as int, old_last@, last as int);
                assert(first_step(h@, c@, text@, bonuses@, i as int, head));
                assert forall |j: int| 0 <= j < i implies #[trigger] first_step(h@, c@, text@, bonuses@, j, head) by {
                    assert(first_step(hh@, cc@, tt@, bb@, j, head));
                }
            }
            v2_ghost!(old_best: int = (best as int));
            v2_ghost!(old_at: int = (best_at as int));
            let replace = hit && m == 1 && (left > best || (!forward && left == best));
            if replace {
                (best, best_at) = (left, i);
            }
            kernel_proof! {
                use crate::lemmas_pv2::wins;
                assert forall |j: int| m == 1 && 0 <= j <= i && #[trigger] text[j] == head
                    implies wins(best as int, best_at as int, h[j] as int, j, forward) by {
                    if j < i {
                        assert(tt@[j] == head);
                        assert(old_count@ == 1);
                        assert(wins(old_best@, old_at@, hh@[j] as int, j, forward));
                    }
                }
            }
            i += 1;
            if replace && forward && bonus >= BONUS_BOUNDARY {
                kernel_proof! {
                    use crate::lemmas_pv2::*;
                    assert(count == 1);
                    scan_post(first@, folded@, text@, pattern@, count as int, i as int, last as int);
                    assert(folded@ == crate::lemmas_pv2::fold_text(old(text)@, fold));
                }
                return (count, last, best, best_at, i, None);
            }
        });
        kernel_proof! {
            use crate::lemmas_pv2::*;
            scan_post(first@, folded@, text@, pattern@, count as int, i as int, last as int);
        }
        let shape = if count == m && m > 1 {
            kernel_proof! { completed_grid(first@, text@, pattern@, bonuses@, last as int); }
            v2_matrix_size(first[0], last, m)
        } else {
            None
        };
        (count, last, best, best_at, i, shape)
    }
}

verified_kernel! {
    #[inline]
    fn v2_allowed(m: usize, n: usize, cap: Option<usize>) -> [allowed: bool]
    requires []
    ensures [allowed == (m <= V2_MAX_PATTERN && (cap.is_none()
        || vstd::math::min(usize::MAX as int, m as int * n) <= cap.unwrap()))] {
        m <= V2_MAX_PATTERN && match cap {
            Some(cap) => n.saturating_mul(m) <= cap,
            None => true,
        }
    }
}

verified_kernel! {
    #[inline]
    fn v2_matrix_size(f0: usize, last: usize, m: usize) -> [shape: Option<(usize, usize)>]
    by nonlinear_arith
    requires [f0 <= last < usize::MAX, 1 <= m <= V2_MAX_PATTERN]
    ensures [
        shape.is_some() == ((last as int - f0 + 1) * m <= isize::MAX / 2),
        shape.is_some() ==> shape.unwrap().0 == last as int - f0 + 1
            && shape.unwrap().1 == shape.unwrap().0 as int * m && shape.unwrap().1 <= isize::MAX / 2,
    ] {
        let width = last - f0 + 1;
        match width.checked_mul(m) {
            Some(len) if len <= isize::MAX as usize / 2 => Some((width, len)),
            _ => None,
        }
    }
}

v2_specs! {
    use crate::lemmas_pv2::*;
    use super::matching::MAX_BONUS;
    type TraceScore = spec_fn(int, int) -> i16;
    type TraceScore1 = spec_fn(int) -> i16;
}

verified_kernel! {
    #[inline]
    fn fill_matrix_row<const LAST: bool>(
        h: &mut [i16], c: &mut [i16], text: &[char], pattern: &[char], b: &[i16],
        first: &[usize], width: usize, row: usize, slot: usize, forward: bool
    ) -> [best: (i16, usize)]
    requires [
        grid_input(first@, text@, pattern@, b@, width as int),
        0 < row < first.len(), slot == row as int * width,
        old(h).len() == old(c).len() == first.len() as int * width,
        grid_prefix(old(h)@, old(c)@, first@, text@, pattern@, b@, width as int, row as int),
    ]
    ensures [
        final(h).len() == old(h).len(), final(c).len() == old(c).len(),
        grid_prefix(final(h)@, final(c)@, first@, text@, pattern@, b@, width as int, row as int + 1),
        final(h)@.take(slot as int) == old(h)@.take(slot as int),
        final(c)@.take(slot as int) == old(c)@.take(slot as int),
        LAST ==> first[row as int] <= best.1 < first[0] as int + width
            && best.0 == written(final(h)@, first@, width as int, row as int)[best.1 - first[row as int]],
        LAST ==> forall |j: int| first[row as int] <= j < first[0] as int + width ==> wins(
            best.0 as int, best.1 as int,
            #[trigger] written(final(h)@, first@, width as int, row as int)[j - first[row as int]] as int, j, forward),
    ] {
        let col = first[row];
        let f0 = first[0];
        kernel_proof! {
            row_math(width as int, row as int, first.len() as int);
            assert(matrix_row(h@, c@, first@, text@, pattern@, b@, width as int, row as int - 1));
            diagonal_bounds(h@, c@, first@, text@, pattern@, b@, width as int, row as int);
        }
        let start = slot + (col - f0);
        let end = slot + width;
        let (before_h, after_h) = h.split_at_mut(start);
        let (before_c, after_c) = c.split_at_mut(start);
        let (target_h, _rest_h) = after_h.split_at_mut(end - start);
        let (target_c, _rest_c) = after_c.split_at_mut(end - start);
        let dh = &before_h[start-width-1..slot-1];
        let dc = &before_c[start-width-1..slot-1];
        kernel_proof! { assert(f0 as int + width <= text.len()); }
        let runes = &text[col..f0 + width];
        kernel_proof! {
            assert(dh@ =~= diagonals(old(h)@, first@, width as int, row as int));
            assert(dc@ =~= diagonals(old(c)@, first@, width as int, row as int));
            assert forall |j: int| 0 <= j < runes.len() implies cell_bounds(row as int,
                col as int + j - 1, #[trigger] dh[j], #[trigger] dc[j]) by {
                assert(cell_bounds(row as int, col as int + j - 1, dh@[j], dc@[j]));
            }
        }
        let best = v2_call!(fill_v2_row::<LAST>(target_h, target_c, dh, dc, runes, b, col, pattern[row], forward), [Ghost(row as int)]);
        kernel_proof! {
            assert(final(before_h)@ == before_h@);
            assert(final(before_c)@ == before_c@);
            assert(final(_rest_h)@ == _rest_h@);
            assert(final(_rest_c)@ == _rest_c@);
            assert(final(target_h)@ == target_h@);
            assert(final(target_c)@ == target_c@);
            assert(written(final(h)@, first@, width as int, row as int) =~= target_h@);
            assert(written(final(c)@, first@, width as int, row as int) =~= target_c@);
            assert(diagonals(final(h)@, first@, width as int, row as int) =~= dh@);
            assert(diagonals(final(c)@, first@, width as int, row as int) =~= dc@);
            assert(final(h)@.take(slot as int) =~= old(h)@.take(slot as int));
            assert(final(c)@.take(slot as int) =~= old(c)@.take(slot as int));
            reveal(matrix_row);
            let rh = written(final(h)@, first@, width as int, row as int);
            let rc = written(final(c)@, first@, width as int, row as int);
            assert(rh[0] > 0);
            assert forall |j: int| 0 <= j < runes.len() implies #[trigger] cell_bounds(row as int + 1,
                col as int + j, rh[j], rc[j]) by { assert(target_h@[j] == rh[j] && target_c@[j] == rc[j]); }
            assert forall |j: int| 0 <= j < runes.len() && #[trigger] text[col + j] != pattern[row as int] implies
                rh[j] <= (if j == 0 { 0 } else { rh[j-1] })
                && (rh[j] > 0 ==> j > 0 && rh[j] < rh[j-1]) by {
                assert(runes@[j] == text[col + j]);
            }
            assert forall |j: int| 0 <= j < runes.len() implies #[trigger] row_step(
                rh, rc, diagonals(final(h)@, first@, width as int, row as int),
                diagonals(final(c)@, first@, width as int, row as int), text@.subrange(col as int, f0 as int + width),
                b@, col as int, j, pattern[row as int]) by {
                assert(row_step(target_h@, target_c@, dh@, dc@, runes@, b@, col as int, j, pattern[row as int]));
            }
            assert(matrix_row(final(h)@, final(c)@, first@, text@, pattern@, b@, width as int, row as int));
            grid_advance(old(h)@, old(c)@, final(h)@, final(c)@, first@, text@, pattern@, b@, width as int, row as int);
        }
        best
    }
}

verified_kernel! {
    #[inline]
    fn fill_v2_matrix(
        h: &mut [i16], c: &mut [i16], h0: &[i16], c0: &[i16], text: &[char], pattern: &[char],
        b: &[i16], first: &[usize], width: usize, offset: usize, forward: bool, with_pos: bool
    ) -> [result: (i16, usize, usize, Option<Vec<usize>>)]
    requires [
        grid_input(first@, text@, pattern@, b@, width as int),
        offset as int + text.len() <= usize::MAX,
        old(h).len() == old(c).len() == first.len() as int * width,
        h0.len() == c0.len() == text.len(),
        forall |j: int| 0 <= j < text.len() ==> #[trigger] first_step(h0@, c0@, text@, b@, j, pattern[0]),
        forall |j: int| 0 <= j < text.len() ==> cell_bounds(1, j, #[trigger] h0[j], #[trigger] c0[j]),
    ]
    ensures [
        final(h).len() == old(h).len(), final(c).len() == old(c).len(),
        grid_prefix(final(h)@, final(c)@, first@, text@, pattern@, b@, width as int, first.len() as int),
        written(final(h)@, first@, width as int, 0) == h0@.subrange(first[0] as int, first[0] as int + width),
        written(final(c)@, first@, width as int, 0) == c0@.subrange(first[0] as int, first[0] as int + width),
        first[first.len()-1] <= result.1 < first[0] as int + width,
        result.0 == written(final(h)@, first@, width as int, first.len() as int - 1)[result.1 - first[first.len()-1]],
        forall |j: int| first[first.len()-1] <= j < first[0] as int + width ==> wins(
            result.0 as int, result.1 as int, #[trigger] written(final(h)@, first@, width as int,
                first.len() as int - 1)[j - first[first.len()-1]] as int, j, forward),
        !with_pos ==> result.2 == offset as int + first[0] && result.3.is_none(),
        with_pos ==> result.3.is_some() && result.3.unwrap().len() == pattern.len()
            && result.2 == result.3.unwrap()@[pattern.len()-1]
            && trace_prefix(result.3.unwrap()@, text@, pattern@, offset as int, first[0] as int, result.1 as int),
    ] {
        let m = first.len();
        let f0 = first[0];
        let last = f0 + width - 1;
        kernel_proof! { row_math(width as int, 0, m as int); }
        h[0..width].copy_from_slice(&h0[f0..last + 1]);
        c[0..width].copy_from_slice(&c0[f0..last + 1]);
        kernel_proof! {
            seed_row(h@, c@, h0@, c0@, first@, text@, pattern@, b@, width as int);
        }
        let mut row = 1;
        let mut slot = width;
        kernel_while!([row < m - 1] invariant [
            grid_input(first@, text@, pattern@, b@, width as int),
            m == first.len(), f0 == first[0], 1 <= row < m, slot == row as int * width,
            h0.len() == c0.len() == text.len(),
            h.len() == c.len() == first.len() as int * width,
            grid_prefix(h@, c@, first@, text@, pattern@, b@, width as int, row as int),
            h@.take(width as int) == h0@.subrange(f0 as int, f0 as int + width),
            c@.take(width as int) == c0@.subrange(f0 as int, f0 as int + width),
            0 < width <= slot,
        ] decreases [m - row] {
            v2_ghost!(hh: Seq<i16> = (h@));
            v2_ghost!(cc: Seq<i16> = (c@));
            fill_matrix_row::<false>(h, c, text, pattern, b, first, width, row, slot, forward);
            kernel_proof! {
                row_math(width as int, row as int, m as int);
                keep_subrange(hh@, h@, slot as int, 0, width as int);
                keep_subrange(cc@, c@, slot as int, 0, width as int);
            }
            slot += width;
            row += 1;
        });
        v2_ghost!(hh: Seq<i16> = (h@));
        v2_ghost!(cc: Seq<i16> = (c@));
        let (best, best_at) = fill_matrix_row::<true>(h, c, text, pattern, b, first, width, row, slot, forward);
        kernel_proof! {
            row_math(width as int, row as int, m as int);
            keep_subrange(hh@, h@, slot as int, 0, width as int);
            keep_subrange(cc@, c@, slot as int, 0, width as int);
        }
        let (start, positions) = if with_pos {
            v2_ghost!(hv: Seq<i16> = (h@));
            v2_ghost!(score: TraceScore = (|r: int, j: int| hv@[crate::lemmas_algo::matrix_slot(r, width as int, j, f0 as int)]));
            kernel_proof! { matrix_trace(h@, c@, first@, text@, pattern@, b@, width as int); }
            let at = v2_closure!([r: usize, j: usize] -> [cell: (i16, i16)]
                requires [r < m, first[r as int] <= j <= last]
                ensures [cell.0 == score@(r as int, j as int)] {
                    let i = v2_call!(matrix_index(r, width, j, f0), [Ghost(m as int)]);
                    (h[i], c[i])
                });
            v2_call!(backtrace(first, best_at, offset, at), [Ghost(text@), Ghost(pattern@), Ghost(last as int), score])
        } else {
            (offset + f0, None)
        };
        (best, best_at, start, positions)
    }
}

verified_kernel! {
    #[inline]
    fn best_v2_single(
        bytes: &[u8], needle: u8, case_sensitive: bool, forward: bool,
        next: impl Fn(usize) -> Option<usize>, bonus_at: impl Fn(usize) -> i16
    ) -> [result: (i16, Option<usize>, usize)]
    ghost [bonus: spec_fn(int) -> i16]
    requires [
        forall |from: usize| from <= bytes.len() ==> #[trigger] next.requires((from,)),
        forall |from: usize, found: Option<usize>| from <= bytes.len() && #[trigger] next.ensures((from,), found)
            ==> byte_find(bytes@, needle, case_sensitive, from as int, found),
        forall |i: usize| i < bytes.len() ==> #[trigger] bonus_at.requires((i,)),
        forall |i: usize, b: i16| i < bytes.len() && #[trigger] bonus_at.ensures((i,), b)
            ==> b == bonus(i as int) && 0 <= b <= MAX_BONUS,
    ]
    ensures [
        result.2 <= bytes.len(),
        single_best(bytes@, needle, case_sensitive, forward, result.2 as int, bonus, result.0 as int, result.1),
        forall |j: int| 0 <= j < result.2 - 1 && byte_hit(#[trigger] bytes[j], needle, case_sensitive)
            ==> !forward || bonus(j) < BONUS_BOUNDARY,
        result.2 < bytes.len() ==> forward && result.2 > 0
            && byte_hit(bytes[result.2-1], needle, case_sensitive) && bonus(result.2-1) >= BONUS_BOUNDARY,
    ] {
        let (mut score, mut best) = (0, None);
        let mut from = 0;
        // The callbacks retain the ASCII scanner and the scheme's table
        // lookup; no per-byte scalar search is added to the fast path.
        let _ = (bytes, needle, case_sensitive);
        v2_loop!(invariant [
            from <= bytes.len(),
            forall |f: usize| f <= bytes.len() ==> #[trigger] next.requires((f,)),
            forall |f: usize, found: Option<usize>| f <= bytes.len() && #[trigger] next.ensures((f,), found)
                ==> byte_find(bytes@, needle, case_sensitive, f as int, found),
            forall |i: usize| i < bytes.len() ==> #[trigger] bonus_at.requires((i,)),
            forall |i: usize, b: i16| i < bytes.len() && #[trigger] bonus_at.ensures((i,), b)
                ==> b == bonus(i as int) && 0 <= b <= MAX_BONUS,
            single_best(bytes@, needle, case_sensitive, forward, from as int, bonus, score as int, best),
            forward ==> score < 32,
            forall |j: int| 0 <= j < from && byte_hit(#[trigger] bytes[j], needle, case_sensitive)
                ==> !forward || bonus(j) < BONUS_BOUNDARY,
        ] decreases [bytes.len() - from] {
            let Some(i) = next(from) else { return (score, best, bytes.len()); };
            let b = bonus_at(i);
            let candidate = first_match_score(b);
            v2_ghost!(old_best: Option<usize> = (best));
            v2_ghost!(old_score: int = (score as int));
            let replace = candidate > score || (!forward && candidate == score);
            if replace {
                score = candidate;
                best = Some(i);
            }
            kernel_proof! {
                assert forall |j: int| 0 <= j <= i && byte_hit(#[trigger] bytes[j], needle, case_sensitive)
                    implies best.is_some() && wins(score as int, best.unwrap() as int, 16 + 2 * bonus(j), j, forward) by {
                    if j != i {
                        assert(j < from);
                        assert(wins(old_score@, old_best@.unwrap() as int, 16 + 2 * bonus(j), j, forward));
                    }
                }
            }
            from = i + 1;
            if replace && forward && b >= BONUS_BOUNDARY {
                return (score, best, from);
            }
        })
    }
}

verified_kernel! {
    #[inline]
    fn scan_v2_two(
        bytes: &[u8], p0: u8, p1: u8, case_sensitive: bool, forward: bool, offset: usize,
        h0: &mut [i16], c0: &mut [i16], h1: &mut [i16], c1: &mut [i16], with_pos: bool,
        initial: usize, prepare: impl Fn(u8, usize) -> (u8, usize, i16)
    ) -> [result: Option<(i16, usize, usize, Option<Vec<usize>>)>]
    ghost [class_of: spec_fn(u8) -> int, table: spec_fn(int, int) -> i16]
    requires [
        initial < 7, offset as int + bytes.len() <= usize::MAX,
        old(h0).len() == old(c0).len() == old(h1).len() == old(c1).len() == if with_pos { bytes.len() } else { 0 },
        forall |b: u8, prev: usize| prev < 7 ==> #[trigger] prepare.requires((b, prev)),
        forall |b: u8, prev: usize, out: (u8, usize, i16)| prev < 7 && #[trigger] prepare.ensures((b, prev), out)
            ==> out.0 == fold_byte(b, case_sensitive) && out.1 == class_of(b) && out.1 < 7
            && 0 <= out.2 <= MAX_BONUS && out.2 == table(prev as int, class_of(b)),
    ]
    ensures [
        final(h0).len() == old(h0).len(), final(c0).len() == old(c0).len(),
        final(h1).len() == old(h1).len(), final(c1).len() == old(c1).len(),
        result.is_some() == (exists |j: int, k: int| 0 <= j < k < bytes.len()
            && fold_byte(#[trigger] bytes[j], case_sensitive) == p0
            && fold_byte(#[trigger] bytes[k], case_sensitive) == p1),
        result.is_some() ==> {
            let r = result.unwrap();
            let b = two_bonuses(bytes@, initial as int, class_of, table);
            let f0 = choose |f: usize| #[trigger] first_byte(bytes@, p0, case_sensitive, 0, bytes.len() as int, Some(f));
            let f1 = choose |f: usize| #[trigger] first_byte(bytes@, p1, case_sensitive, f0 as int + 1, bytes.len() as int, Some(f));
            f1 <= r.1 < bytes.len()
            && r.0 == two_tail(bytes@, p0, p1, case_sensitive, b, f1 as int, r.1 as int + 1).0
            && (forall |k: int| f1 <= k < bytes.len() ==> wins(r.0 as int, r.1 as int,
                (#[trigger] two_tail(bytes@, p0, p1, case_sensitive, b, f1 as int, k + 1)).0, k, forward))
            && (!with_pos ==> r.2 == offset as int + f0 && r.3.is_none())
            && (with_pos ==> r.3.is_some() && r.3.unwrap().len() == 2 && r.2 == r.3.unwrap()@[1]
                && trace_prefix(r.3.unwrap()@, two_text(bytes@, case_sensitive), seq![p0 as char, p1 as char], offset as int, f0 as int, r.1 as int))
        },
    ] {
        let (mut f0, mut f1) = (None, None);
        let (mut best, mut best_at) = (0, 0);
        let mut previous = initial;
        let (mut prev0, mut prev_bonus, mut prev1) = ((0, 0), 0, 0);
        let (mut gap0, mut gap1) = (false, false);
        let mut i = 0;
        let _ = case_sensitive;
        v2_ghost!(b: TraceScore1 = (two_bonuses(bytes@, initial as int, class_of, table)));
        kernel_proof! { reveal(two_head); }
        kernel_while!([i < bytes.len()] invariant [
            b@ == two_bonuses(bytes@, initial as int, class_of, table),
            0 <= i <= bytes.len(), 0 <= previous < 7, 0 <= prev_bonus <= MAX_BONUS,
            previous == if i == 0 { initial as int } else { class_of(bytes[i-1]) },
            prev_bonus == if i == 0 { 0 } else { b@(i-1) },
            h0.len() == c0.len() == h1.len() == c1.len() == if with_pos { bytes.len() } else { 0 },
            forall |v: u8, prev: usize| prev < 7 ==> #[trigger] prepare.requires((v, prev)),
            forall |v: u8, prev: usize, out: (u8, usize, i16)| prev < 7 && #[trigger] prepare.ensures((v, prev), out)
                ==> out.0 == fold_byte(v, case_sensitive) && out.1 == class_of(v) && out.1 < 7
                && 0 <= out.2 <= MAX_BONUS && out.2 == table(prev as int, class_of(v)),
            first_byte(bytes@, p0, case_sensitive, 0, i as int, f0),
            first_byte(bytes@, p1, case_sensitive, if f0.is_some() { f0.unwrap() as int + 1 } else { i as int }, i as int, f1),
            f1.is_some() ==> f0.is_some(),
            cell_bounds(1, i as int - 1, prev0.0, prev0.1),
            (prev0.0 as int, prev0.1 as int) == two_head(bytes@, p0, case_sensitive, b@, i as int),
            gap0 == (i > 0 && prev0.1 == 0),
            0 <= prev1 <= crate::lemmas_algo::row_ceiling(2),
            f1.is_none() ==> prev1 == 0 && best == 0 && best_at == 0 && !gap1,
            f1.is_some() ==> {
                let f = f1.unwrap() as int;
                let cell = two_tail(bytes@, p0, p1, case_sensitive, b@, f, i as int);
                prev1 == cell.0 && gap1 == (cell.1 == 0)
                    && f <= best_at < i && best == two_tail(bytes@, p0, p1, case_sensitive, b@, f, best_at as int + 1).0
                    && (forall |k: int| f <= k < i ==> wins(best as int, best_at as int,
                        (#[trigger] two_tail(bytes@, p0, p1, case_sensitive, b@, f, k + 1)).0, k, forward))
            },
            with_pos ==> stored_two(h0@, c0@, 0, i as int, |j: int| two_head(bytes@, p0, case_sensitive, b@, j + 1)),
            with_pos && f0.is_some() ==> h0[f0.unwrap() as int] > 0,
            with_pos && f1.is_some() ==> h1[f1.unwrap() as int] > 0,
            with_pos && f1.is_some() ==> stored_two(h1@, c1@, f1.unwrap() as int, i as int,
                |j: int| two_tail(bytes@, p0, p1, case_sensitive, b@, f1.unwrap() as int, j + 1)),
        ] decreases [bytes.len() - i] {
            let (rune, class, bonus) = prepare(bytes[i], previous);
            previous = class;
            v2_ghost!(prior_f1: Option<usize> = (f1));
            if f0.is_none() {
                if rune == p0 {
                    f0 = Some(i);
                }
            } else if f1.is_none() && rune == p1 {
                f1 = Some(i);
            }
            let row0 = first_row(rune == p0, prev0.0, bonus, &mut gap0);
            kernel_proof! {
                assert(b@(i as int) == bonus);
                two_head_step(bytes@, p0, case_sensitive, b@, i as int);
                assert((row0.0 as int, row0.1 as int) == two_head(bytes@, p0, case_sensitive, b@, i as int + 1));
            }
            if with_pos {
                h0[i] = row0.0;
                c0[i] = row0.1;
            }
            if let Some(_f) = f1 {
                let hit = rune == p1;
                let initial_bonus = v2_closure!([_n: i16] -> [value: i16]
                    requires [true] ensures [value == prev_bonus] { prev_bonus });
                let row1 = v2_call!(score_cell(hit, prev0, bonus, initial_bonus, prev1, &mut gap1), [Ghost(1int), Ghost(prev_bonus)]);
                (prev1, _) = row1;
                kernel_proof! {
                    if prior_f1@.is_none() {
                        reveal(two_tail);
                        assert(_f == i);
                        assert(two_tail(bytes@, p0, p1, case_sensitive, b@, _f as int, i as int) == (0int, 0int));
                        assert(row1.0 > 0);
                    }
                    two_tail_step(bytes@, p0, p1, case_sensitive, b@, _f as int, i as int);
                    assert((row1.0 as int, row1.1 as int) == two_tail(bytes@, p0, p1, case_sensitive, b@, _f as int, i as int + 1));
                }
                if prev1 > best || (!forward && prev1 == best) {
                    (best, best_at) = (prev1, i);
                }
                if with_pos {
                    h1[i] = row1.0;
                    c1[i] = row1.1;
                }
            }
            (prev0, prev_bonus) = (row0, bonus);
            i += 1;
        });
        let (Some(f0), Some(f1)) = (f0, f1) else { return None; };
        let (start, positions) = if with_pos {
            let first = [f0, f1];
            let hs = [h0, h1];
            let cs = [c0, c1];
            v2_ghost!(hh0: Seq<i16> = (hs@[0]@));
            v2_ghost!(hh1: Seq<i16> = (hs@[1]@));
            v2_ghost!(tt: Seq<char> = (two_text(bytes@, case_sensitive)));
            v2_ghost!(pp: Seq<char> = (seq![p0 as char, p1 as char]));
            v2_ghost!(score: TraceScore = (|r: int, j: int| if r == 0 { hh0@[j] } else { hh1@[j] }));
            kernel_proof! {
                two_trace(bytes@, p0, p1, case_sensitive, b@, first@, hh0@, hh1@, cs@[0]@, cs@[1]@);
            }
            let at = v2_closure!([r: usize, j: usize] -> [cell: (i16, i16)]
                requires [r < 2, j < bytes.len()]
                ensures [cell.0 == score@(r as int, j as int)] {
                    (hs[r][j], cs[r][j])
                });
            v2_call!(backtrace(&first, best_at, offset, at), [tt, pp, Ghost(bytes.len() as int - 1), score])
        } else {
            (offset + f0, None)
        };
        Some((best, best_at, start, positions))
    }
}

verified_kernel! {
    #[inline]
    #[allow(clippy::question_mark, reason = "The failure branches prove that no longer prefix can be embedded")]
    fn fuzzy_scope(
        pattern: &[char], n: usize, find: impl Fn(char, usize) -> Option<usize>,
        last: impl Fn(char, usize) -> Option<usize>
    ) -> [result: Option<(usize, usize)>]
    ghost [hit: spec_fn(char, int) -> bool]
    requires [
        forall |c: char, from: usize| from <= n ==> #[trigger] find.requires((c, from)),
        forall |c: char, from: usize| from <= n ==> #[trigger] last.requires((c, from)),
        forall |c: char, from: usize, at: Option<usize>| from <= n && #[trigger] find.ensures((c, from), at)
            ==> first_hit(hit, c, from as int, n as int, at),
        forall |c: char, from: usize, at: Option<usize>| from <= n && #[trigger] last.ensures((c, from), at)
            ==> last_hit(hit, c, from as int, n as int, at),
    ]
    ensures [
        result.is_some() == (pattern.len() > 0 && greedy_end(pattern@, hit, n as int, pattern.len() as int).is_some()),
        result.is_some() ==> {
            let (start, end) = result.unwrap();
            let first = leftmost(hit, pattern[0], 0, n as int).unwrap();
            let lo = greedy_end(pattern@, hit, n as int, pattern.len() as int).unwrap();
            let tail = pattern[pattern.len()-1];
            start == vstd::math::max(0, first as int - 1) && start < lo <= end <= n
            && hit(tail, end as int - 1)
            && (forall |j: int| end <= j < n ==> !#[trigger] hit(tail, j))
        },
    ] {
        if pattern.is_empty() {
            return None;
        }
        let _ = n;
        let found = find(pattern[0], 0);
        kernel_proof! {
            reveal(greedy_end);
            greedy_endpoint(pattern@, hit, n as int, 0, 0, found);
            first_hit_unique(hit, pattern[0], 0, n as int, found);
        }
        let Some(first) = found else {
            kernel_proof! { greedy_no_extension(pattern@, hit, n as int, 1, pattern.len() as int); }
            return None;
        };
        let mut end = first + 1;
        let mut k = 1;
        kernel_while!([k < pattern.len()] invariant [
            1 <= k <= pattern.len(), first < end <= n,
            hit(pattern[k-1], end as int - 1),
            greedy_end(pattern@, hit, n as int, k as int) == Some(end as int),
            forall |c: char, from: usize| from <= n ==> #[trigger] find.requires((c, from)),
            forall |c: char, from: usize, at: Option<usize>| from <= n && #[trigger] find.ensures((c, from), at)
                ==> first_hit(hit, c, from as int, n as int, at),
        ] decreases [pattern.len() - k] {
            let found = find(pattern[k], end);
            kernel_proof! { greedy_endpoint(pattern@, hit, n as int, k as int, end as int, found); }
            let Some(i) = found else {
                kernel_proof! { greedy_no_extension(pattern@, hit, n as int, k as int + 1, pattern.len() as int); }
                return None;
            };
            end = i + 1;
            k += 1;
        });
        if let Some(i) = last(pattern[pattern.len()-1], end) {
            end = i + 1;
        }
        // Step back one character to account for the preceding character's bonus.
        Some((first.saturating_sub(1), end))
    }
}
