verified_constants! {
    pub(crate) const SCORE_MATCH: i16 = 16;
    pub(crate) const SCORE_GAP_START: i16 = -3;
    pub(crate) const SCORE_GAP_EXTENSION: i16 = -1;
    pub(crate) const BONUS_BOUNDARY: i16 = SCORE_MATCH / 2;
    pub(crate) const BONUS_NON_WORD: i16 = SCORE_MATCH / 2;
    pub(crate) const BONUS_CAMEL_123: i16 = BONUS_BOUNDARY + SCORE_GAP_EXTENSION;
    pub(crate) const BONUS_CONSECUTIVE: i16 = -(SCORE_GAP_START + SCORE_GAP_EXTENSION);
    pub(crate) const BONUS_FIRST_CHAR_MULTIPLIER: i16 = 2;
    pub(crate) const MAX_BONUS: i16 = BONUS_BOUNDARY + 2;
    pub(crate) const V2_MAX_PATTERN: usize = 1000;
}

verified_kernel! {
    #[inline]
    fn gap(in_gap: bool, left: i16) -> [score: i16]
    requires [left >= 0]
    ensures [score as int == left + crate::lemmas_algo::gap_delta(in_gap), score < left] {
        left + if in_gap { SCORE_GAP_EXTENSION } else { SCORE_GAP_START }
    }
}

verified_kernel! {
    #[inline]
    fn first_match_score(bonus: i16) -> [score: i16]
    requires [0 <= bonus <= MAX_BONUS]
    ensures [score as int == 16 + 2 * bonus, 0 <= score <= crate::lemmas_algo::row_ceiling(1)] {
        SCORE_MATCH + bonus * BONUS_FIRST_CHAR_MULTIPLIER
    }
}

verified_kernel! {
    #[inline]
    fn first_row(hit: bool, left: i16, bonus: i16, in_gap: &mut bool) -> [cell: (i16, i16)]
    requires [0 <= left <= crate::lemmas_algo::row_ceiling(1), 0 <= bonus <= MAX_BONUS]
    ensures [
        0 <= cell.0 <= crate::lemmas_algo::row_ceiling(1),
        *final(in_gap) == !hit,
        hit ==> cell.1 == 1 && cell.0 as int == 16 + 2 * bonus,
        !hit ==> cell.1 == 0 && cell.0 as int ==
            vstd::math::max(0, left + crate::lemmas_algo::gap_delta(*old(in_gap))),
    ] {
        let cell = if hit {
            (first_match_score(bonus), 1)
        } else {
            (gap(*in_gap, left).max(0), 0)
        };
        *in_gap = !hit;
        cell
    }
}

verified_kernel! {
    #[inline]
    fn score_cell(
        hit: bool, diag: (i16, i16), bonus: i16, initial_bonus: impl FnOnce(i16) -> i16,
        left: i16, in_gap: &mut bool
    ) -> [cell: (i16, i16)]
    ghost [row: int, first_bonus: i16]
    requires [
        1 <= row < V2_MAX_PATTERN,
        0 <= diag.0 <= crate::lemmas_algo::row_ceiling(row),
        0 <= diag.1 <= row,
        0 <= left <= crate::lemmas_algo::row_ceiling(row + 1),
        0 <= bonus <= MAX_BONUS,
        hit && diag.1 > 0 ==> 0 <= first_bonus <= MAX_BONUS
            && initial_bonus.requires(((diag.1 + 1) as i16,)),
        hit && diag.1 > 0 ==> forall|b: i16|
            #[trigger] initial_bonus.ensures(((diag.1 + 1) as i16,), b) ==> b == first_bonus,
    ]
    ensures [
        0 <= cell.0 <= crate::lemmas_algo::row_ceiling(row + 1),
        0 <= cell.1 <= row + 1,
        !hit ==> *final(in_gap) && cell.1 == 0 && cell.0 as int ==
            vstd::math::max(0, left + crate::lemmas_algo::gap_delta(*old(in_gap))),
        hit ==> {
            let gap = left as int + crate::lemmas_algo::gap_delta(*old(in_gap));
            let matched = diag.0 as int +
                crate::lemmas_algo::match_gain(bonus as int, first_bonus as int, diag.1 as int);
            *final(in_gap) == (gap > matched)
                && cell.0 as int == vstd::math::max(gap, matched)
                && cell.1 as int == if gap > matched {
                    0
                } else if crate::lemmas_algo::resets_chunk(bonus as int, first_bonus as int, diag.1 as int) {
                    1
                } else {
                    diag.1 as int + 1
                }
        },
    ] {
        let s2 = gap(*in_gap, left);
        if !hit {
            // If the gap falls to zero, the next cell cannot distinguish a gap
            // extension from a new gap: either penalty would clamp to zero.
            *in_gap = true;
            return (s2.max(0), 0);
        }
        let mut consecutive = diag.1 + 1;
        let mut b = bonus;
        if consecutive > 1 {
            let first = initial_bonus(consecutive);
            // A higher boundary bonus starts a new consecutive chunk.
            if b >= BONUS_BOUNDARY && b > first {
                consecutive = 1;
            } else {
                b = b.max(first).max(BONUS_CONSECUTIVE);
            }
        }
        let s1 = diag.0 + SCORE_MATCH + b;
        *in_gap = s1 < s2;
        if *in_gap {
            // Even the boosted match lost. The raw bonus cannot beat the gap either.
            (s2, 0)
        } else {
            (s1, consecutive)
        }
    }
}

verified_kernel! {
    #[inline]
    fn matrix_index(row: usize, width: usize, col: usize, f0: usize) -> [index: usize]
    ghost [rows: int]
    by nonlinear_arith
    requires [
        row < rows,
        f0 <= col && (col as int) < f0 as int + width,
        rows * width <= usize::MAX,
        row as int * width + col <= usize::MAX,
    ]
    ensures [
        index < rows * width,
        row as int * width <= index < (row as int + 1) * width,
        index == crate::lemmas_algo::matrix_slot(row as int, width as int, col as int, f0 as int),
    ] {
        row * width + col - f0
    }
}

verified_kernel! {
    #[inline]
    fn index_at(index: usize, len: usize, forward: bool) -> [mapped: usize]
    requires [index < len]
    ensures [
        mapped < len,
        forward ==> mapped == index,
        !forward ==> mapped as int + index + 1 == len,
    ] {
        if forward { index } else { len - index - 1 }
    }
}

verified_kernel! {
    #[inline]
    fn score_split(capacity: usize, requested: usize) -> [split: Option<usize>]
    requires []
    ensures [
        requested < capacity ==> split == Some(requested),
        requested >= capacity ==> split == None,
        split.is_some() ==> split.unwrap() < capacity,
    ] {
        if requested < capacity { Some(requested) } else { None }
    }
}

verified_kernel! {
    #[inline]
    fn reversed_span(start: usize, end: usize, len: usize) -> [span: (usize, usize)]
    requires [start <= end, end <= len]
    ensures [
        span.0 <= span.1 <= len,
        span.1 as int - span.0 == end as int - start,
        span.0 as int + end == len,
        span.1 as int + start == len,
    ] {
        (len - end, len - start)
    }
}
