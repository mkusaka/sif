scan_imports!();

verified_constants! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub(crate) enum CharClass {
        White,
        NonWord,
        Delimiter,
        Lower,
        Upper,
        Letter,
        Number,
    }
}

verified_kernel! {
    // Keep an iterator cursor so the hot scan has no per-rune pattern indexing.
    #[inline]
    fn greedy_window generics [I: Iterator<Item = usize>](
        items: I, n: usize, m: usize, lo: usize, hi: usize, forward: bool, reverse: bool,
        needle: impl Fn(usize) -> char, hit: impl Fn(usize, char) -> bool
    ) -> [end: Option<usize>]
    ghost [keys: spec_fn(usize) -> char, matches: spec_fn(usize, char) -> bool, r: spec_fn(int, int) -> bool]
    requires [
        lo <= hi <= n,
        items.obeys_prophetic_iter_laws(), items.remaining().len() == hi - lo,
        forall |k: int| 0 <= k < items.remaining().len() ==> (#[trigger] items.remaining()[k]) as int ==
            if reverse { n - 1 - (lo as int + k) } else { lo as int + k },
        forall |p: usize| p < m ==> needle.requires((p,)),
        forall |p: usize, key: char| p < m && #[trigger] needle.ensures((p,), key) ==> key == keys(p),
        forall |i: usize, key: char| i < n ==> hit.requires((i, key)),
        forall |i: usize, key: char, b: bool| i < n && #[trigger] hit.ensures((i, key), b) ==> b == matches(i, key),
        forall |i: int, p: int| 0 <= i < n && 0 <= p < m ==> #[trigger] r(i,p) ==
            if forward != reverse { matches(i as usize, keys(p as usize)) }
            else { matches((n - 1 - i) as usize, keys((m - 1 - p) as usize)) },
    ]
    ensures [
        end.is_none() == !feasible(r, lo as int, hi as int, m as int),
        end.is_some() ==> frontier(r, lo as int, hi as int, m as int, end.unwrap() as int),
    ] {
        let _ = hi; // The iterator carries the actual bound.
        let mut items = items;
        let mut end = lo;
        kernel_proof! { empty_frontier(r, lo as int, hi as int); }
        verified_for!(p in 0..m, seen, invariant [
            lo <= end <= hi <= n,
            seen.seq().len() == m,
            forall |q: int| 0 <= q < m ==> #[trigger] seen.seq()[q] == q,
            items.obeys_prophetic_iter_laws(), items.remaining().len() == hi - end,
            forall |k: int| 0 <= k < items.remaining().len() ==> (#[trigger] items.remaining()[k]) as int ==
                if reverse { n - 1 - (end as int + k) } else { end as int + k },
            frontier(r, lo as int, hi as int, seen.index@, end as int),
            forall |q: usize| q < m ==> needle.requires((q,)),
            forall |q: usize, key: char| q < m && #[trigger] needle.ensures((q,), key) ==> key == keys(q),
            forall |t: usize, key: char| t < n ==> hit.requires((t, key)),
            forall |t: usize, key: char, b: bool| t < n && #[trigger] hit.ensures((t, key), b) ==> b == matches(t, key),
            forall |t: int, q: int| 0 <= t < n && 0 <= q < m ==> #[trigger] r(t,q) ==
                if forward != reverse { matches(t as usize, keys(q as usize)) }
                else { matches((n - 1 - t) as usize, keys((m - 1 - q) as usize)) },
        ] {
            let key = needle(index_at(p, m, forward != reverse));
            let test = scan_closure!(|i: &usize| -> [b: bool]
                requires [*i < n]
                ensures [b == matches(if forward { *i } else { (n - 1 - *i) as usize }, key)] {
                    hit(index_at(*i, n, forward), key)
                });
            scan_snapshot!([before = items.remaining()] {
                let found = items.find(&test);
                kernel_proof! {
                    assert(p as int == seen.index@);
                    let to = hi - items.remaining().len();
                    let stop = if found.is_some() { to - 1 } else { to };
                    assert forall |k: int| end <= k < stop implies !(#[trigger] r(k, p as int)) by {
                        let i = before[k - end];
                        assert((&test).ensures((&i,), false));
                    }
                    if let Some(i) = found {
                        assert(i == before[stop - end]);
                        assert((&test).ensures((&i,), true));
                        assert(r(stop, p as int));
                        next_frontier(r, lo as int, hi as int, p as int, end as int, stop);
                    } else {
                        not_complete(r, lo as int, hi as int, p as int, end as int, m as int);
                    }
                    assert forall |k: int| 0 <= k < items.remaining().len() implies
                        (#[trigger] items.remaining()[k]) as int == if reverse { n - 1 - (to + k) } else { to + k } by {
                        assert(items.remaining()[k] == before[to - end + k]);
                    }
                }
                let i = found?;
                end = if reverse { n - i } else { i + 1 };
            });
        });
        kernel_proof! { feasible_widen(r, lo as int, end as int, m as int, lo as int, hi as int); }
        Some(end)
    }
}

verified_kernel! {
    #[inline]
    fn v1_scan(
        n: usize, m: usize, forward: bool, needle: impl Fn(usize) -> char, hit: impl Fn(usize, char) -> bool
    ) -> [span: Option<(usize, usize)>]
    ghost [keys: spec_fn(usize) -> char, matches: spec_fn(usize, char) -> bool]
    requires [
        m > 0,
        forall |p: usize| p < m ==> needle.requires((p,)),
        forall |p: usize, key: char| p < m && #[trigger] needle.ensures((p,), key) ==> key == keys(p),
        forall |i: usize, key: char| i < n ==> hit.requires((i, key)),
        forall |i: usize, key: char, b: bool| i < n && #[trigger] hit.ensures((i, key), b) ==> b == matches(i, key),
    ]
    ensures [
        span.is_none() == !feasible(key_relation(keys, matches), 0, n as int, m as int),
        span.is_some() ==> {
            let (s, e) = span.unwrap();
            let r = key_relation(keys, matches);
            let end = if forward { e as int } else { n - s };
            let back = if forward { n - s } else { e as int };
            &&& s < e <= n
            &&& feasible(r, s as int, e as int, m as int)
            &&& !feasible(r, s as int, e as int - 1, m as int)
            &&& v1_extremal(r, n as int, m as int, forward, s as int, e as int)
            &&& frontier(oriented(r, n as int, m as int, forward), 0, n as int, m as int, end)
            &&& frontier(oriented(r, n as int, m as int, !forward), n - end, n as int, m as int, back)
        },
    ] {
        kernel_proof! {
            if !forward { feasible_reflect(key_relation(keys, matches), n as int, m as int, 0, n as int); }
        }
        let end = scan_call!(greedy_window(0..n, n, m, 0, n, forward, false, &needle, &hit)
            ghost [Ghost(keys), Ghost(matches), Ghost(oriented(key_relation(keys, matches), n as int, m as int, forward))])?;
        kernel_proof! {
            let r = key_relation(keys, matches);
            let dir = oriented(r, n as int, m as int, forward);
            opposite(r, n as int, m as int, forward);
            feasible_reflect(dir, n as int, m as int, 0, end as int);
        }
        let back = scan_call!(greedy_window((0..end).rev(), n, m, n - end, n, forward, true, needle, hit)
            ghost [Ghost(keys), Ghost(matches), Ghost(oriented(key_relation(keys, matches), n as int, m as int, !forward))])?;
        kernel_proof! {
            v1_span(key_relation(keys, matches), n as int, m as int, forward, end as int, back as int);
            v1_extrema(key_relation(keys, matches), n as int, m as int, forward, end as int, back as int);
        }
        Some(if forward { (n - back, end) } else { reversed_span(n - back, end, n) })
    }
}

verified_kernel! {
    #[inline]
    fn fuzzy_index(
        n: usize, pattern: &[char], find: impl Fn(char, usize) -> Option<usize>,
        last: impl Fn(char, usize) -> Option<usize>
    ) -> [scope: Option<std::ops::Range<usize>>]
    ghost [hit: spec_fn(usize, char) -> bool, r: spec_fn(int, int) -> bool]
    requires [
        r =~= key_relation(|p: usize| pattern@[p as int], hit),
        forall |c: char, from: usize| from <= n ==> find.requires((c, from)) && last.requires((c, from)),
        forall |c: char, from: usize, out: Option<usize>| from <= n && #[trigger] find.ensures((c, from), out)
            ==> find_answer(hit, c, from, n, out, true),
        forall |c: char, from: usize, out: Option<usize>| from <= n && #[trigger] last.ensures((c, from), out)
            ==> find_answer(hit, c, from, n, out, false),
    ]
    ensures [
        scope.is_none() == (pattern.len() == 0 || !feasible(r, 0, n as int, pattern.len() as int)),
        scope.is_some() ==> {
            let s = scope.unwrap();
            &&& s.start < s.end <= n
            &&& exists |first: int| 0 <= first < s.end && s.start == vstd::math::max(0, first - 1)
                && #[trigger] frontier(r, 0, n as int, 1, first + 1)
            &&& r(s.end as int - 1, pattern.len() as int - 1)
            &&& forall |j: int| s.end <= j < n ==> !(#[trigger] r(j, pattern.len() as int - 1))
            &&& forall |a: Seq<int>| a.len() == pattern.len() && #[trigger] alignment(r, 0, n as int, a) ==>
                s.start <= a[0] && endpoint(a, 0) <= s.end
        },
    ] {
        let _ = n; // The bound on the finder callbacks is ghost-only.
        if pattern.is_empty() {
            return None;
        }
        let first_match = find(pattern[0], 0);
        kernel_proof! {
            empty_frontier(r, 0, n as int);
            if let Some(i) = first_match {
                assert(r(i as int, 0));
                assert forall |j: int| 0 <= j < i implies !(#[trigger] r(j, 0)) by {
                    assert(!hit(j as usize, pattern@[0]));
                }
                next_frontier(r, 0, n as int, 0, 0, i as int);
            } else {
                assert forall |j: int| 0 <= j < n implies !(#[trigger] r(j, 0)) by {
                    assert(!hit(j as usize, pattern@[0]));
                }
                not_complete(r, 0, n as int, 0, 0, pattern.len() as int);
            }
        }
        let first = first_match?;
        let start = first.saturating_sub(1);
        let mut end = first + 1;
        let mut p = 1;
        kernel_while!([p < pattern.len()] invariant [
            1 <= p <= pattern.len(), first < n, end <= n,
            frontier(r, 0, n as int, 1, first as int + 1),
            frontier(r, 0, n as int, p as int, end as int),
            r =~= key_relation(|q: usize| pattern@[q as int], hit),
            forall |c: char, from: usize| from <= n ==> find.requires((c, from)),
            forall |c: char, from: usize, out: Option<usize>| from <= n && #[trigger] find.ensures((c, from), out)
                ==> find_answer(hit, c, from, n, out, true),
        ] decreases [pattern.len() - p] {
            let next = find(pattern[p], end);
            kernel_proof! {
                if let Some(i) = next {
                    assert(r(i as int, p as int));
                    assert forall |j: int| end <= j < i implies !(#[trigger] r(j, p as int)) by {
                        assert(!hit(j as usize, pattern@[p as int]));
                    }
                    next_frontier(r, 0, n as int, p as int, end as int, i as int);
                } else {
                    assert forall |j: int| end <= j < n implies !(#[trigger] r(j, p as int)) by {
                        assert(!hit(j as usize, pattern@[p as int]));
                    }
                    not_complete(r, 0, n as int, p as int, end as int, pattern.len() as int);
                }
            }
            end = next? + 1;
            p += 1;
        });
        kernel_proof! { feasible_widen(r, 0, end as int, p as int, 0, n as int); }
        let latest = last(pattern[p - 1], end);
        let limit = match latest { Some(i) => i + 1, None => end };
        kernel_proof! {
            assert(frontier(r, 0, n as int, 1, first as int + 1));
            if latest.is_none() {
                let a = choose |a: Seq<int>| a.len() == p && #[trigger] alignment(r, 0, end as int, a);
                widen(r, 0, end as int, a, 0, n as int);
                assert(end <= endpoint(a, 0));
                assert(a[p - 1] == end as int - 1 && r(a[p - 1], p as int - 1));
            } else {
                assert(hit(latest.unwrap(), pattern@[p - 1]));
            }
            assert forall |a: Seq<int>| a.len() == p && #[trigger] alignment(r, 0, n as int, a) implies
                start <= a[0] && endpoint(a, 0) <= limit by {
                prefix(r, 0, n as int, a, 1);
                assert(first as int + 1 <= endpoint(a.take(1), 0));
                let j = a[p - 1];
                assert(r(j, p as int - 1));
                if j >= limit { assert(hit(j as usize, pattern@[p - 1])); }
            }
        }
        Some(start..limit)
    }
}

verified_kernel! {
    #[inline]
    fn calculate_score generics [C: Copy](
        start: usize, end: usize, pattern: &[char], with_pos: bool, initial: C,
        read: impl Fn(usize) -> (char, C), class_at: impl Fn(usize) -> C,
        bonus: impl Fn(C, C) -> i16
    ) -> [result: (i32, Option<Vec<usize>>)]
    ghost [n: int, folded: spec_fn(usize) -> char, kind: spec_fn(usize) -> C,
        bonuses: spec_fn(C, C) -> i16, r: spec_fn(int, int) -> bool, raw: spec_fn(int) -> int]
    requires [
        start <= end <= n,
        26 * (end as int - start) + 10 <= i32::MAX,
        r =~= rune_relation(pattern@, folded),
        raw =~= local_bonus(kind, bonuses, initial),
        forall |i: usize| i < n ==> read.requires((i,)) && class_at.requires((i,)),
        forall |i: usize, value: (char, C)| i < n && #[trigger] read.ensures((i,), value)
            ==> value == (folded(i), kind(i)),
        forall |i: usize, c: C| i < n && #[trigger] class_at.ensures((i,), c) ==> c == kind(i),
        forall |p: C, c: C| bonus.requires((p, c)),
        forall |p: C, c: C, b: i16| #[trigger] bonus.ensures((p, c), b) ==> b == bonuses(p, c) && 0 <= b <= MAX_BONUS,
        feasible(r, start as int, end as int, pattern.len() as int),
        start < end ==> !feasible(r, start as int, end as int - 1, pattern.len() as int),
    ]
    ensures [
        result.0 as int == scoring(r, raw, start as int, end as int).points,
        result.1.is_some() == with_pos,
        result.1.is_some() ==> {
            let a = result.1.unwrap()@.map(|i: int, p: usize| p as int);
            &&& a == scoring(r, raw, start as int, end as int).positions
            &&& a.len() == pattern.len()
            &&& alignment(r, start as int, end as int, a)
        },
    ] {
        let mut pidx = 0;
        let mut score = 0;
        let mut in_gap = false;
        let mut consecutive = false;
        let mut first = 0;
        let mut pos = if with_pos { Some(Vec::with_capacity(pattern.len())) } else { None };
        let mut prev = if start == 0 { initial } else { class_at(start - 1) };
        let mut i = start;
        kernel_proof! { empty_frontier(r, start as int, end as int); }
        kernel_while!([i < end] invariant [
            start <= i <= end <= n, pidx <= pattern.len(),
            26 * (end as int - start) + 10 <= i32::MAX,
            -3 * (i as int - start) <= score <= 26 * (i as int - start) + 10,
            pidx == 0 ==> score <= 0,
            0 <= first <= MAX_BONUS,
            prev == if i == 0 { initial } else { kind((i - 1) as usize) },
            r =~= rune_relation(pattern@, folded),
            raw =~= local_bonus(kind, bonuses, initial),
            forall |t: usize| t < n ==> read.requires((t,)),
            forall |t: usize, value: (char, C)| t < n && #[trigger] read.ensures((t,), value)
                ==> value == (folded(t), kind(t)),
            forall |x: C, y: C| bonus.requires((x, y)),
            forall |x: C, y: C, b: i16| #[trigger] bonus.ensures((x, y), b) ==>
                b == bonuses(x, y) && 0 <= b <= MAX_BONUS,
            feasible(r, start as int, end as int, pattern.len() as int),
            start < end ==> !feasible(r, start as int, end as int - 1, pattern.len() as int),
            ({
                let s = scoring(r, raw, start as int, i as int);
                let from = endpoint(s.positions, start as int);
                &&& s.positions.len() == pidx
                &&& alignment(r, start as int, i as int, s.positions)
                &&& frontier(r, start as int, end as int, pidx as int, from)
                &&& from <= i
                &&& (forall |j: int| from <= j < i ==> !(#[trigger] r(j, pidx as int)))
                &&& score == s.points
                &&& first == s.chunk_bonus
                &&& consecutive == (pidx > 0 && from == i)
                &&& in_gap == (i > start && !consecutive)
                &&& pos.is_some() == with_pos
                &&& (pos.is_some() ==> pos.unwrap()@.map(|j: int, p: usize| p as int) == s.positions)
            }),
        ] decreases [end - i] {
            kernel_proof! {
                let s = scoring(r, raw, start as int, i as int);
                if pidx == pattern.len() {
                    full_at_minimal_end(r, start as int, end as int, pidx as int, endpoint(s.positions, start as int));
                }
            }
            let (c, class) = read(i);
            if c == pattern[pidx] {
                kernel_proof! {
                    let s = scoring(r, raw, start as int, i as int);
                    let from = endpoint(s.positions, start as int);
                    assert(r(i as int, pidx as int));
                    next_frontier(r, start as int, end as int, pidx as int, from, i as int);
                    push_alignment(r, start as int, i as int, s.positions, i as int);
                    reveal_with_fuel(scoring, 2);
                }
                if let Some(pos) = &mut pos {
                    pos.push(i);
                    kernel_proof! {
                        let s = scoring(r, raw, start as int, i as int);
                        assert(pos@.map(|j: int, p: usize| p as int) =~= s.positions.push(i as int));
                    }
                }
                score += i32::from(SCORE_MATCH);
                let mut b = bonus(prev, class);
                kernel_proof! { assert(b as int == raw(i as int)); }
                if !consecutive || (b >= BONUS_BOUNDARY && b > first) {
                    first = b;
                }
                if consecutive {
                    b = b.max(first).max(BONUS_CONSECUTIVE);
                }
                score += i32::from(if pidx == 0 { b * BONUS_FIRST_CHAR_MULTIPLIER } else { b });
                in_gap = false;
                consecutive = true;
                pidx += 1;
            } else {
                kernel_proof! {
                    let s = scoring(r, raw, start as int, i as int);
                    assert(!r(i as int, pidx as int));
                    widen(r, start as int, i as int, s.positions, start as int, i as int + 1);
                    reveal_with_fuel(scoring, 2);
                }
                score += i32::from(gap(in_gap, 0));
                in_gap = true;
                consecutive = false;
                first = 0;
            }
            prev = class;
            i += 1;
        });
        kernel_proof! {
            if pidx < pattern.len() {
                let s = scoring(r, raw, start as int, i as int);
                not_complete(r, start as int, end as int, pidx as int, endpoint(s.positions, start as int), pattern.len() as int);
            }
        }
        (score, pos)
    }
}

verified_kernel! {
    #[inline]
    fn exact_scan(
        n: usize, m: usize, forward: bool, hit: impl Fn(usize, usize) -> bool,
        next: impl Fn(usize) -> Option<usize>, bonus_at: impl Fn(usize) -> i16
    ) -> [found: Option<(usize, usize, i16)>]
    ghost [r: spec_fn(int, int) -> bool, raw: spec_fn(usize) -> i16, dir: spec_fn(int, int) -> bool,
        heads: spec_fn(int, int) -> bool, gain: spec_fn(int) -> i16]
    requires [
        0 < m <= n,
        dir =~= oriented(r, n as int, m as int, forward),
        forall |j: int| 0 <= j < n && #[trigger] dir(j, 0) ==> heads(j, 0),
        gain =~= candidate_bonus(raw, n as int, m as int, forward),
        forall |t: usize, p: usize| t < n && p < m ==> hit.requires((t,p)),
        forall |t: usize, p: usize, b: bool| t < n && p < m && #[trigger] hit.ensures((t,p), b)
            ==> b == r(t as int, p as int),
        forall |i: usize| i < n ==> next.requires((i,)) && bonus_at.requires((i,)),
        forall |i: usize, at: Option<usize>| i < n && #[trigger] next.ensures((i,), at)
            ==> skip_head(heads, n, i, at),
        forall |i: usize, b: i16| i < n && #[trigger] bonus_at.ensures((i,), b) ==> b == raw(i) && 0 <= b <= MAX_BONUS,
    ]
    ensures [
        found.is_none() ==> forall |at: int| !#[trigger] occurrence(r, n as int, m as int, at),
        found.is_some() ==> {
            let (s, e, b) = found.unwrap();
            let last = if forward { e as int - 1 } else { n - s - 1 };
            &&& s < e <= n && e as int - s == m
            &&& 0 <= b <= MAX_BONUS
            &&& occurrence(r, n as int, m as int, s as int)
            &&& exact_selection(dir, gain, n as int, m as int, last as usize, b)
        },
    ] {
        let (mut p, mut i, mut bonus) = (0, 0, 0);
        let (mut best, mut best_bonus) = (None, -1);
        scan_while!([i < n] invariant [
            0 < m <= n, p < m, p <= i <= n,
            dir =~= oriented(r, n as int, m as int, forward),
            forall |j: int| 0 <= j < n && #[trigger] dir(j, 0) ==> heads(j, 0),
            gain =~= candidate_bonus(raw, n as int, m as int, forward),
            forall |t: usize, q: usize| t < n && q < m ==> hit.requires((t,q)),
            forall |t: usize, q: usize, b: bool| t < n && q < m && #[trigger] hit.ensures((t,q), b)
                ==> b == r(t as int, q as int),
            forall |t: usize| t < n ==> next.requires((t,)) && bonus_at.requires((t,)),
            forall |t: usize, at: Option<usize>| t < n && #[trigger] next.ensures((t,), at)
                ==> skip_head(heads, n, t, at),
            forall |t: usize, b: i16| t < n && #[trigger] bonus_at.ensures((t,), b) ==> b == raw(t) && 0 <= b <= MAX_BONUS,
            forall |q: int| 0 <= q < p ==> #[trigger] dir(i - p + q, q),
            forward && p != 0 ==> bonus == gain(i - p) && 0 <= bonus <= MAX_BONUS,
            -1 <= best_bonus < BONUS_BOUNDARY,
            best.is_some() ==> 0 <= best_bonus,
            i == n ==> exact_log(dir, n as int, m as int, i - p) == exact_log(dir, n as int, m as int, n as int),
            best.is_some() ==> m <= best.unwrap() as int + 1 <= n &&
                occurrence(dir, n as int, m as int, best.unwrap() as int + 1 - m),
            ({
                let log = exact_log(dir, n as int, m as int, i - p);
                &&& first_best(gain, log, m as int, best, best_bonus)
                &&& forall |j: int| 0 <= j < log.len() ==> #[trigger] log[j] < i - p
            }),
        ] ensures [
            0 < m <= n,
            0 <= best_bonus <= MAX_BONUS || best.is_none(),
            best.is_some() ==> m <= best.unwrap() as int + 1 <= n &&
                occurrence(dir, n as int, m as int, best.unwrap() as int + 1 - m) &&
                exact_selection(dir, gain, n as int, m as int, best.unwrap(), best_bonus),
            best.is_none() ==> exact_log(dir, n as int, m as int, n as int).len() == 0,
        ] decreases [n - (i - p), n - i] {
            // Only skip between candidates; never interrupt a pending prefix.
            if p == 0 {
                let candidate = next(i);
                kernel_proof! {
                    assert(skip_head(heads, n, i, candidate));
                    let end = candidate.unwrap_or(n);
                    assert forall |j: int| i <= j < end implies !(#[trigger] dir(j, 0)) by {
                        assert(!heads(j, 0));
                    }
                    log_without_head(dir, n as int, m as int, i as int, end as int);
                }
                let Some(at) = candidate else { break };
                i = at;
            }
            let t = index_at(i, n, forward);
            let pi = index_at(p, m, forward);
            if hit(t, pi) {
                if pi == 0 {
                    bonus = bonus_at(t);
                }
                kernel_proof! {
                    assert(dir(i as int, p as int));
                    assert forall |q: int| 0 <= q < p as int + 1 implies #[trigger] dir(i - p + q, q) by {
                        if q == p { assert(i - p + q == i); }
                    }
                }
                p += 1;
                if p == m {
                    kernel_proof! {
                        let at = i as int + 1 - m;
                        let log = exact_log(dir, n as int, m as int, at);
                        assert(occurrence(dir, n as int, m as int, at));
                        assert(bonus == gain(at));
                        assert(exact_log(dir, n as int, m as int, at + 1) == log.push(at));
                        exact_rank_update(gain, log, m as int, best, best_bonus, at, i);
                        assert forall |j: int| 0 <= j < log.len() implies gain(#[trigger] log[j]) < BONUS_BOUNDARY by {
                            assert(gain(log[j]) <= best_bonus);
                        }
                        assert forall |j: int| 0 <= j < log.push(at).len() implies #[trigger] log.push(at)[j] < at + 1 by {
                            if j < log.len() { assert(log.push(at)[j] == log[j]); }
                        }
                    }
                    if bonus > best_bonus {
                        (best, best_bonus) = (Some(i), bonus);
                    }
                    if bonus >= BONUS_BOUNDARY {
                        break;
                    }
                    // Restart at the next candidate, including overlapping occurrences.
                    i -= p - 1;
                    (p, bonus) = (0, 0);
                }
            } else {
                kernel_proof! {
                    let at = i - p;
                    assert(!dir(i as int, p as int));
                    assert(!occurrence(dir, n as int, m as int, at)) by {
                        if occurrence(dir, n as int, m as int, at) { assert(dir(at + p, p as int)); }
                    }
                    assert(exact_log(dir, n as int, m as int, at + 1) == exact_log(dir, n as int, m as int, at));
                }
                i -= p;
                (p, bonus) = (0, 0);
            }
            i += 1;
            kernel_proof! {
                if i == n {
                    log_past_fit(dir, n as int, m as int, i - p, n as int);
                }
            }
        });
        kernel_proof! {
            if best.is_none() {
                no_log_no_occurrence(dir, n as int, m as int, n as int);
                assert forall |at: int| !#[trigger] occurrence(r, n as int, m as int, at) by {
                    if occurrence(r, n as int, m as int, at) {
                        if !forward {
                            assert(reflected(dir, n as int, m as int) =~= r);
                            reflect_occurrence(dir, n as int, m as int, at);
                            assert(0 <= n - at - m < n);
                        } else { assert(0 <= at < n); }
                    }
                }
            }
        }
        let end = best? + 1;
        kernel_proof! {
            if !forward { reflect_occurrence(r, n as int, m as int, end - m); }
        }
        let (start, end) = if forward { (end - m, end) } else { (n - end, n - end + m) };
        Some((start, end, best_bonus))
    }
}

verified_kernel! {
    #[inline]
    fn prefix_span(n: usize, m: usize, leading: usize) -> [span: Option<(usize, usize)>]
    requires [leading <= n]
    ensures [
        span.is_some() == (leading as int + m <= n),
        span.is_some() ==> span.unwrap().0 == leading && span.unwrap().1 as int == leading as int + m,
    ] {
        if m > n - leading { None } else { Some((leading, leading + m)) }
    }
}

verified_kernel! {
    #[inline]
    fn suffix_span(n: usize, m: usize, trailing: usize) -> [span: Option<(usize, usize)>]
    requires [trailing <= n]
    ensures [
        span.is_some() == (m as int + trailing <= n),
        span.is_some() ==> span.unwrap().1 as int == n - trailing &&
            span.unwrap().0 as int + m == span.unwrap().1,
    ] {
        let end = n - trailing;
        Some((end.checked_sub(m)?, end))
    }
}

verified_kernel! {
    #[inline]
    fn equal_span(n: usize, m: usize, leading: usize, trailing: usize) -> [span: Option<(usize, usize)>]
    requires [leading <= n, trailing <= n]
    ensures [
        span.is_some() == (leading as int + m + trailing == n),
        span.is_some() ==> span.unwrap().0 == leading && span.unwrap().1 as int == n - trailing,
    ] {
        let end = n - trailing;
        if end.checked_sub(leading) == Some(m) { Some((leading, end)) } else { None }
    }
}

verified_kernel! {
    #[inline]
    fn aligned_scan(
        n: usize, start: usize, end: usize, pattern: &[char],
        fold: impl Fn(usize) -> char, needle: impl Fn(char) -> char
    ) -> [equal: bool]
    ghost [folded: spec_fn(usize) -> char, norm: spec_fn(char) -> char, r: spec_fn(int, int) -> bool]
    requires [
        start <= end <= n, end as int - start == pattern.len(),
        r =~= (|t: int, p: int| folded(t as usize) == norm(pattern@[(p as usize) as int])),
        forall |i: usize| i < n ==> fold.requires((i,)),
        forall |i: usize, c: char| i < n && #[trigger] fold.ensures((i,), c) ==> c == folded(i),
        forall |c: char| needle.requires((c,)),
        forall |c: char, p: char| #[trigger] needle.ensures((c,), p) ==> p == norm(c),
    ]
    ensures [equal == occurrence(r, n as int, pattern.len() as int, start as int)] {
        let _ = (n, end); // Only the contract uses the window bounds.
        verified_for!((p, &key) in pattern.iter().enumerate(), seen, invariant [
            seen.seq().len() == pattern.len(),
            start <= end <= n, end as int - start == pattern.len(),
            r =~= (|t: int, p: int| folded(t as usize) == norm(pattern@[(p as usize) as int])),
            forall |i: usize| i < n ==> fold.requires((i,)),
            forall |i: usize, c: char| i < n && #[trigger] fold.ensures((i,), c) ==> c == folded(i),
            forall |c: char| needle.requires((c,)),
            forall |c: char, q: char| #[trigger] needle.ensures((c,), q) ==> q == norm(c),
            forall |q: int| 0 <= q < seen.index@ ==> #[trigger] r(start as int + q, q),
        ] {
            kernel_proof! { assert(p == seen.index@ && key == pattern@[p as int]); }
            if fold(start + p) != needle(key) {
                kernel_proof! { assert(!r(start as int + p, p as int)); }
                return false;
            }
            kernel_proof! { assert(r(start as int + p, p as int)); }
        });
        true
    }
}

verified_kernel! {
    #[inline]
    fn v1_scored generics [C: Copy](
        n: usize, pattern: &[char], forward: bool, with_pos: bool, initial: C,
        fold: impl Fn(usize) -> char, read: impl Fn(usize) -> (char, C),
        class_at: impl Fn(usize) -> C, bonus: impl Fn(C, C) -> i16
    ) -> [result: Option<((usize, usize), (i32, Option<Vec<usize>>))>]
    ghost [folded: spec_fn(usize) -> char, kind: spec_fn(usize) -> C,
        bonuses: spec_fn(C, C) -> i16, r: spec_fn(int, int) -> bool]
    requires [
        pattern.len() > 0,
        26 * n as int + 10 <= i32::MAX,
        r =~= rune_relation(pattern@, folded),
        forall |i: usize| i < n ==> fold.requires((i,)) && read.requires((i,)) && class_at.requires((i,)),
        forall |i: usize, c: char| i < n && #[trigger] fold.ensures((i,), c) ==> c == folded(i),
        forall |i: usize, value: (char, C)| i < n && #[trigger] read.ensures((i,), value)
            ==> value == (folded(i), kind(i)),
        forall |i: usize, c: C| i < n && #[trigger] class_at.ensures((i,), c) ==> c == kind(i),
        forall |p: C, c: C| bonus.requires((p, c)),
        forall |p: C, c: C, b: i16| #[trigger] bonus.ensures((p, c), b) ==> b == bonuses(p, c) && 0 <= b <= MAX_BONUS,
    ]
    ensures [
        result.is_none() == !feasible(r, 0, n as int, pattern.len() as int),
        result.is_some() ==> {
            let ((s, e), (score, pos)) = result.unwrap();
            let spec = scoring(r, local_bonus(kind, bonuses, initial), s as int, e as int);
            &&& s < e <= n
            &&& v1_extremal(r, n as int, pattern.len() as int, forward, s as int, e as int)
            &&& score == spec.points
            &&& pos.is_some() == with_pos
            &&& pos.is_some() ==> pos.unwrap()@.map(|j: int, p: usize| p as int) == spec.positions
                && spec.positions.len() == pattern.len() && alignment(r, s as int, e as int, spec.positions)
        },
    ] {
        let needle = scan_closure!(|p: usize| -> [c: char]
            requires [p < pattern.len()] ensures [c == pattern@[p as int]] { pattern[p] });
        let hit = scan_closure!(|i: usize, c: char| -> [b: bool]
            requires [i < n] ensures [b == (folded(i) == c)] { fold(i) == c });
        kernel_proof! {
            assert(r =~= key_relation(|p: usize| pattern@[p as int], |i: usize, c: char| folded(i) == c));
        }
        let (s, e) = scan_call!(v1_scan(n, pattern.len(), forward, needle, hit)
            ghost [Ghost(|p: usize| pattern@[p as int]), Ghost(|i: usize, c: char| folded(i) == c)])?;
        let score = scan_call!(calculate_score(s, e, pattern, with_pos, initial, read, class_at, bonus)
            ghost [Ghost(n as int), Ghost(folded), Ghost(kind), Ghost(bonuses), Ghost(r), Ghost(local_bonus(kind, bonuses, initial))]);
        Some(((s, e), score))
    }
}

verified_kernel! {
    #[inline]
    fn boundary_ok(
        n: usize, m: usize, t: usize, p: usize, separator: impl Fn(usize) -> bool
    ) -> [ok: bool]
    ghost [sep: spec_fn(usize) -> bool]
    requires [
        t < n, p < m,
        forall |i: usize| i < n ==> separator.requires((i,)),
        forall |i: usize, b: bool| i < n && #[trigger] separator.ensures((i,), b) ==> b == sep(i),
    ]
    ensures [ok == separators_ok(sep, n as int, m as int, t as int, p as int)] {
        (p != 0 || t == 0 || separator(t - 1)) && (p != m - 1 || t == n - 1 || separator(t + 1))
    }
}

verified_kernel! {
    #[inline]
    fn boundary_score(m: usize, white: i16, bonus: i16, left: bool, right: bool) -> [score: i32]
    by nonlinear_arith
    requires [0 <= white <= MAX_BONUS, 0 <= bonus <= MAX_BONUS, 26 * m as int + 20 <= i32::MAX]
    ensures [score == bounded_score(m as int, white as int, bonus as int, left, right)] {
        let mut score = i32::from(bonus);
        let mut deduct = i32::from(bonus - BONUS_BOUNDARY) + 1;
        // Underscore boundaries rank lower than the other boundary types.
        if left {
            score -= deduct + 1;
            deduct = 1;
        }
        if right {
            score -= deduct;
        }
        score + i32::from(SCORE_MATCH) * m as i32 + i32::from(white) * (m as i32 + 1)
    }
}

verified_kernel! {
    #[inline]
    fn equal_score(m: usize, white: i16) -> [score: i32]
    by nonlinear_arith
    requires [0 <= white <= MAX_BONUS, 26 * m as int + 10 <= i32::MAX]
    ensures [score as int == (16 + white as int) * m + white] {
        i32::from(SCORE_MATCH + white) * m as i32 + i32::from((BONUS_FIRST_CHAR_MULTIPLIER - 1) * white)
    }
}

verified_kernel! {
    #[inline]
    fn aligned_score generics [C: Copy](
        n: usize, trim: usize, prefix: bool, pattern: &[char], initial: C,
        fold: impl Fn(usize) -> char, read: impl Fn(usize) -> (char, C),
        class_at: impl Fn(usize) -> C, bonus: impl Fn(C, C) -> i16
    ) -> [result: Option<(usize, usize, i32)>]
    ghost [folded: spec_fn(usize) -> char, kind: spec_fn(usize) -> C,
        bonuses: spec_fn(C, C) -> i16, r: spec_fn(int, int) -> bool]
    requires [
        trim <= n,
        26 * pattern.len() as int + 10 <= i32::MAX,
        r =~= rune_relation(pattern@, folded),
        forall |i: usize| i < n ==> fold.requires((i,)) && read.requires((i,)) && class_at.requires((i,)),
        forall |i: usize, c: char| i < n && #[trigger] fold.ensures((i,), c) ==> c == folded(i),
        forall |i: usize, value: (char, C)| i < n && #[trigger] read.ensures((i,), value)
            ==> value == (folded(i), kind(i)),
        forall |i: usize, c: C| i < n && #[trigger] class_at.ensures((i,), c) ==> c == kind(i),
        forall |p: C, c: C| bonus.requires((p, c)),
        forall |p: C, c: C, b: i16| #[trigger] bonus.ensures((p, c), b) ==> b == bonuses(p, c) && 0 <= b <= MAX_BONUS,
    ]
    ensures [
        result.is_some() == (trim as int + pattern.len() <= n && occurrence(r, n as int, pattern.len() as int,
            if prefix { trim as int } else { n - trim - pattern.len() })),
        result.is_some() ==> {
            let (s, e, score) = result.unwrap();
            &&& e <= n && e as int - s == pattern.len()
            &&& s as int == if prefix { trim as int } else { n - trim - pattern.len() }
            &&& score == scoring(r, local_bonus(kind, bonuses, initial), s as int, e as int).points
        },
    ] {
        let (s, e) = if prefix { prefix_span(n, pattern.len(), trim)? }
            else { suffix_span(n, pattern.len(), trim)? };
        let id = scan_closure!(|p: char| -> [c: char] requires [true] ensures [c == p] { p });
        kernel_proof! { assert(r =~= (|t: int, p: int| folded(t as usize) == pattern@[(p as usize) as int])); }
        if !scan_call!(aligned_scan(n, s, e, pattern, fold, id) ghost [Ghost(folded), Ghost(|c: char| c), Ghost(r)]) {
            return None;
        }
        kernel_proof! {
            contiguous_witness(r, n as int, pattern.len() as int, s as int);
            if s < e { too_short(r, s as int, e as int - 1, pattern.len() as int); }
        }
        let (score, _) = scan_call!(calculate_score(s, e, pattern, false, initial, read, class_at, bonus)
            ghost [Ghost(n as int), Ghost(folded), Ghost(kind), Ghost(bonuses), Ghost(r), Ghost(local_bonus(kind, bonuses, initial))]);
        Some((s, e, score))
    }
}

verified_kernel! {
    #[inline]
    fn exact_scored generics [C: Copy](
        n: usize, pattern: &[char], forward: bool, boundary: bool, initial: C, white: i16,
        fold: impl Fn(usize) -> char, next: impl Fn(usize) -> Option<usize>,
        read: impl Fn(usize) -> (char, C), class_at: impl Fn(usize) -> C, bonus: impl Fn(C, C) -> i16,
        bonus_at: impl Fn(usize) -> i16, separator: impl Fn(usize) -> bool, underscore: impl Fn(usize) -> bool
    ) -> [result: Option<(usize, usize, i32)>]
    ghost [folded: spec_fn(usize) -> char, kind: spec_fn(usize) -> C, bonuses: spec_fn(C, C) -> i16,
        exact_bonus: spec_fn(usize) -> i16, sep: spec_fn(usize) -> bool, under: spec_fn(usize) -> bool,
        r: spec_fn(int, int) -> bool, accept: spec_fn(int, int) -> bool]
    requires [
        0 < pattern.len() <= n, 0 <= white <= MAX_BONUS,
        26 * pattern.len() as int + 20 <= i32::MAX,
        r =~= rune_relation(pattern@, folded),
        accept =~= exact_relation(r, sep, n as int, pattern.len() as int, boundary),
        forall |i: usize| i < n ==> next.requires((i,)),
        forall |i: usize, at: Option<usize>| i < n && #[trigger] next.ensures((i,), at)
            ==> skip_head(oriented(r, n as int, pattern.len() as int, forward), n, i, at),
        forall |i: usize| i < n ==> fold.requires((i,)) && read.requires((i,)) && class_at.requires((i,)),
        forall |i: usize, c: char| i < n && #[trigger] fold.ensures((i,), c) ==> c == folded(i),
        forall |i: usize, value: (char, C)| i < n && #[trigger] read.ensures((i,), value)
            ==> value == (folded(i), kind(i)),
        forall |i: usize, c: C| i < n && #[trigger] class_at.ensures((i,), c) ==> c == kind(i),
        forall |p: C, c: C| bonus.requires((p, c)),
        forall |p: C, c: C, b: i16| #[trigger] bonus.ensures((p, c), b) ==> b == bonuses(p, c) && 0 <= b <= MAX_BONUS,
        forall |i: usize| i < n ==> bonus_at.requires((i,)) && separator.requires((i,)) && underscore.requires((i,)),
        forall |i: usize, b: i16| i < n && #[trigger] bonus_at.ensures((i,), b) ==> b == exact_bonus(i) && 0 <= b <= MAX_BONUS,
        forall |i: usize, b: bool| i < n && #[trigger] separator.ensures((i,), b) ==> b == sep(i),
        forall |i: usize, b: bool| i < n && #[trigger] underscore.ensures((i,), b) ==> b == under(i),
    ]
    ensures [
        result.is_none() ==> forall |at: int| !#[trigger] occurrence(accept, n as int, pattern.len() as int, at),
        result.is_some() ==> {
            let (s, e, score) = result.unwrap();
            let m = pattern.len() as int;
            let b = exact_bonus(s);
            let last = if forward { e as int - 1 } else { n - s - 1 };
            &&& s < e <= n && e as int - s == m
            &&& occurrence(r, n as int, m, s as int)
            &&& exact_selection(oriented(accept, n as int, m, forward), candidate_bonus(exact_bonus, n as int, m, forward),
                n as int, m, last as usize, b)
            &&& if boundary {
                separators_ok(sep, n as int, m, s as int, 0) && separators_ok(sep, n as int, m, e as int - 1, m - 1)
                && score == bounded_score(m, white as int, b as int, s > 0 && under((s - 1) as usize), e < n && under(e))
            } else {
                score == scoring(r, local_bonus(kind, bonuses, initial), s as int, e as int).points
            }
        },
    ] {
        let m = pattern.len();
        let hit = scan_closure!(|t: usize, p: usize| -> [ok: bool]
            requires [t < n, p < m] ensures [ok == accept(t as int, p as int)] {
                fold(t) == pattern[p] && (!boundary || scan_call!(boundary_ok(n, m, t, p, &separator) ghost [Ghost(|i: usize| sep(i))]))
            });
        kernel_proof! {
            let dir = oriented(accept, n as int, m as int, forward);
            let heads = oriented(r, n as int, m as int, forward);
            assert forall |j: int| 0 <= j < n && #[trigger] dir(j, 0) implies heads(j, 0) by {
                assert(accept(if forward { j } else { n - 1 - j }, if forward { 0 } else { m - 1 }));
            }
        }
        let (s, e, raw) = scan_call!(exact_scan(n, m, forward, hit, next, bonus_at)
            ghost [Ghost(accept), Ghost(exact_bonus), Ghost(oriented(accept, n as int, m as int, forward)),
            Ghost(oriented(r, n as int, m as int, forward)), Ghost(candidate_bonus(exact_bonus, n as int, m as int, forward))])?;
        kernel_proof! {
            assert forall |p: int| 0 <= p < m implies #[trigger] r(s as int + p, p) by {
                assert(accept(s as int + p, p));
            }
            assert(occurrence(r, n as int, m as int, s as int));
            assert(raw == exact_bonus(s));
        }
        let score = if boundary {
            kernel_proof! {
                assert(accept(s as int + 0, 0));
                assert(accept(s as int + (m as int - 1), m as int - 1));
                assert(e as int - 1 == s as int + (m as int - 1));
            }
            boundary_score(m, white, raw, s > 0 && underscore(s - 1), e < n && underscore(e))
        } else {
            kernel_proof! {
                contiguous_witness(r, n as int, m as int, s as int);
                too_short(r, s as int, e as int - 1, m as int);
            }
            scan_call!(calculate_score(s, e, pattern, false, initial, read, class_at, bonus)
                ghost [Ghost(n as int), Ghost(folded), Ghost(kind), Ghost(bonuses), Ghost(r), Ghost(local_bonus(kind, bonuses, initial))]).0
        };
        Some((s, e, score))
    }
}

verified_kernel! {
    #[inline]
    fn first_folded(
        runes: &[char], from: usize, p: char, upper: char,
        accept: &impl Fn(char, char, char) -> bool
    ) -> [result: Option<usize>]
    ghost [hit: spec_fn(char, char, char) -> bool]
    requires [
        from <= runes.len(),
        forall |c: char| accept.requires((c,p,upper)),
        forall |c: char, b: bool| #[trigger] accept.ensures((c,p,upper), b) ==> b == hit(c,p,upper),
        forall |c: char| #[trigger] hit(c,p,upper) ==> crate::lemmas_ptext::rune_candidate(c,p,upper,true),
    ]
    ensures [
        result.is_some() ==> from <= result.unwrap() < runes.len() && hit(runes@[result.unwrap() as int],p,upper),
        forall |j: int| from <= j < runes.len() && #[trigger] hit(runes@[j],p,upper)
            ==> result.is_some() && result.unwrap() <= j,
    ] {
        let mut at = from;
        scan_while!([at < runes.len()] invariant [
            from <= at <= runes.len(),
            forall |j: int| from <= j < at ==> !#[trigger] hit(runes@[j],p,upper),
            forall |c: char| accept.requires((c,p,upper)),
            forall |c: char, b: bool| #[trigger] accept.ensures((c,p,upper), b) ==> b == hit(c,p,upper),
            forall |c: char| #[trigger] hit(c,p,upper) ==> crate::lemmas_ptext::rune_candidate(c,p,upper,true),
        ] ensures [at == runes.len(), forall |j: int| from <= j < at ==> !#[trigger] hit(runes@[j],p,upper)]
        decreases [runes.len() - at] {
            let candidate = super::text_search::first_rune_pair::<true>(runes, p, upper, at);
            kernel_proof! {
                assert forall |j: int| at <= j < runes.len() && #[trigger] hit(runes@[j],p,upper)
                    implies candidate.is_some() && candidate.unwrap() <= j by {
                    assert(crate::lemmas_ptext::rune_candidate(runes@[j],p,upper,true));
                }
            }
            let i = candidate?;
            if accept(runes[i], p, upper) {
                return Some(i);
            }
            at = i + 1;
        });
        None
    }
}

verified_kernel! {
    #[inline]
    fn folded_subsequence(
        runes: &[char], pattern: &[char], case_sensitive: bool,
        accept: impl Fn(char, char, char) -> bool
    ) -> [start: Option<usize>]
    ghost [hit: spec_fn(char, char, char) -> bool, r: spec_fn(int, int) -> bool]
    requires [
        r =~= (|t: int, p: int| hit(runes@[t], pattern@[p], ascii_upper(pattern@[p], case_sensitive))),
        forall |c: char, p: char, u: char| accept.requires((c,p,u)),
        forall |c: char, p: char, u: char, b: bool| #[trigger] accept.ensures((c,p,u), b) ==> b == hit(c,p,u),
        forall |c: char, p: char, u: char| #[trigger] hit(c,p,u) ==> crate::lemmas_ptext::rune_candidate(c,p,u,true),
    ]
    ensures [
        start.is_some() == feasible(r, 0, runes.len() as int, pattern.len() as int),
        start.is_some() && pattern.len() == 0 ==> start.unwrap() == 0,
        start.is_some() && pattern.len() > 0 ==> start.unwrap() < runes.len()
            && r(start.unwrap() as int, 0)
            && (forall |j: int| 0 <= j < start.unwrap() ==> !#[trigger] r(j, 0)),
    ] {
        let mut at = 0;
        let mut first = 0;
        kernel_proof! { empty_frontier(r, 0, runes.len() as int); }
        verified_for!(&p in pattern.iter(), seen, invariant [
            r =~= (|t: int, p: int| hit(runes@[t], pattern@[p], ascii_upper(pattern@[p], case_sensitive))),
            forall |c: char, p: char, u: char| accept.requires((c,p,u)),
            forall |c: char, p: char, u: char, b: bool| #[trigger] accept.ensures((c,p,u), b) ==> b == hit(c,p,u),
            forall |c: char, p: char, u: char| #[trigger] hit(c,p,u) ==> crate::lemmas_ptext::rune_candidate(c,p,u,true),
            seen.seq().len() == pattern.len(),
            at <= runes.len(),
            if seen.index@ == 0 { at == 0 && first == 0 }
            else { first < at && r(first as int, 0) && (forall |j: int| 0 <= j < first ==> !#[trigger] r(j, 0)) },
            frontier(r, 0, runes.len() as int, seen.index@, at as int),
        ] {
            let u = if case_sensitive { p } else { p.to_ascii_uppercase() };
            let found = scan_call!(first_folded(runes, at, p, u, &accept) ghost [Ghost(hit)]);
            kernel_proof! {
                let j = seen.index@;
                assert(p == pattern@[j]);
                assert forall |k: int| at <= k < runes.len() && #[trigger] r(k, j)
                    implies found.is_some() && found.unwrap() <= k by {};
                if let Some(i) = found {
                    assert(r(i as int, j));
                    next_frontier(r, 0, runes.len() as int, j, at as int, i as int);
                } else {
                    not_complete(r, 0, runes.len() as int, j, at as int, pattern.len() as int);
                }
            }
            let i = found?;
            if at == 0 { first = i; }
            at = i + 1;
        });
        kernel_proof! { feasible_widen(r, 0, at as int, pattern.len() as int, 0, runes.len() as int); }
        Some(first)
    }
}

verified_kernel! {
    #[inline]
    fn folded_subsequence_scalar(
        runes: &[char], pattern: &[char], case_sensitive: bool,
        accept: impl Fn(char, char, char) -> bool
    ) -> [found: bool]
    ghost [hit: spec_fn(char, char, char) -> bool, r: spec_fn(int, int) -> bool]
    requires [
        r =~= (|t: int, p: int| hit(runes@[t], pattern@[p], ascii_upper(pattern@[p], case_sensitive))),
        forall |c: char, p: char, u: char| accept.requires((c,p,u)),
        forall |c: char, p: char, u: char, b: bool| #[trigger] accept.ensures((c,p,u), b) ==> b == hit(c,p,u),
    ]
    ensures [found == feasible(r, 0, runes.len() as int, pattern.len() as int)] {
        let mut items = runes.iter();
        kernel_proof! { empty_frontier(r, 0, runes.len() as int); }
        verified_for!(&p in pattern.iter(), seen, invariant [
            r =~= (|t: int, p: int| hit(runes@[t], pattern@[p], ascii_upper(pattern@[p], case_sensitive))),
                    forall |c: char, p: char, u: char| accept.requires((c,p,u)),
            forall |c: char, p: char, u: char, b: bool| #[trigger] accept.ensures((c,p,u), b) ==> b == hit(c,p,u),
            items.obeys_prophetic_iter_laws(),
            seen.seq().len() == pattern.len(),
            0 <= items.remaining().len() <= runes.len(),
            forall |j: int| 0 <= j < items.remaining().len() ==>
                *(#[trigger] items.remaining()[j]) == runes@[runes.len() - items.remaining().len() + j],
            frontier(r, 0, runes.len() as int, seen.index@, runes.len() - items.remaining().len()),
        ] {
            let u = if case_sensitive { p } else { p.to_ascii_uppercase() };
            let test = scan_closure!(|c: &char| -> [b: bool]
                requires [true] ensures [b == hit(*c, p, u)] { accept(*c, p, u) });
            scan_snapshot!([before = items.remaining()] {
                let found = items.any(test);
                kernel_proof! {
                    let j = seen.index@;
                    assert(p == pattern@[j]);
                    let from = runes.len() - before.len();
                    let to = runes.len() - items.remaining().len();
                    let stop = if found { to - 1 } else { to };
                    assert forall |k: int| from <= k < stop implies !(#[trigger] r(k, j)) by {
                        let c = before[k - from];
                        assert(test.ensures((c,), false));
                    }
                    if found {
                        let c = before[stop - from];
                        assert(test.ensures((c,), true));
                        assert(r(stop, j));
                        next_frontier(r, 0, runes.len() as int, j, from, stop);
                    } else {
                        not_complete(r, 0, runes.len() as int, j, from, pattern.len() as int);
                    }
                    assert forall |k: int| 0 <= k < items.remaining().len() implies
                        *(#[trigger] items.remaining()[k]) == runes@[to + k] by {
                        assert(items.remaining()[k] == before[to - from + k]);
                    }
                }
                if !found { return false; }
            });
        });
        kernel_proof! { feasible_widen(r, 0, runes.len() - items.remaining().len(), pattern.len() as int, 0, runes.len() as int); }
        true
    }
}

verified_kernel! {
    #[inline]
    fn equal_scored(
        n: usize, leading: usize, trailing: usize, pattern: &[char], white: i16,
        fold: impl Fn(usize) -> char, needle: impl Fn(char) -> char
    ) -> [result: Option<(usize, usize, i32)>]
    ghost [folded: spec_fn(usize) -> char, norm: spec_fn(char) -> char, r: spec_fn(int, int) -> bool]
    requires [
        leading <= n, trailing <= n,
        0 <= white <= MAX_BONUS, 26 * pattern.len() as int + 10 <= i32::MAX,
        r =~= (|t: int, p: int| folded(t as usize) == norm(pattern@[(p as usize) as int])),
        forall |i: usize| i < n ==> fold.requires((i,)),
        forall |i: usize, c: char| i < n && #[trigger] fold.ensures((i,), c) ==> c == folded(i),
        forall |c: char| needle.requires((c,)),
        forall |c: char, p: char| #[trigger] needle.ensures((c,), p) ==> p == norm(c),
    ]
    ensures [
        result.is_some() == (leading as int + pattern.len() + trailing == n &&
            occurrence(r, n as int, pattern.len() as int, leading as int)),
        result.is_some() ==> {
            let (s, e, score) = result.unwrap();
            &&& s == leading && e as int == n - trailing
            &&& score as int == (16 + white as int) * pattern.len() + white
        },
    ] {
        let (s, e) = equal_span(n, pattern.len(), leading, trailing)?;
        if !scan_call!(aligned_scan(n, s, e, pattern, fold, needle) ghost [Ghost(folded), Ghost(norm), Ghost(r)]) {
            return None;
        }
        Some((s, e, equal_score(pattern.len(), white)))
    }
}

verified_kernel! {
    #[inline]
    fn class_bonus(prev: CharClass, curr: CharClass, white: i16, delimiter: i16) -> [points: i16]
    requires [BONUS_BOUNDARY <= white <= MAX_BONUS, BONUS_BOUNDARY <= delimiter <= MAX_BONUS]
    ensures [
        points == class_bonus_rule(prev, curr, white, delimiter),
        0 <= points <= MAX_BONUS,
        (prev == CharClass::White || prev == CharClass::Delimiter || prev == CharClass::NonWord)
            ==> points >= BONUS_BOUNDARY,
    ] {
        use CharClass::{Delimiter, Lower, NonWord, Number, Upper, White};
        if !matches!(curr, White) {
            match prev {
                White => return white,
                Delimiter => return delimiter,
                NonWord => return BONUS_BOUNDARY,
                _ => {}
            }
        }
        if (matches!(prev, Lower) && matches!(curr, Upper))
            || (!matches!(prev, Number) && matches!(curr, Number))
        {
            return BONUS_CAMEL_123;
        }
        match curr {
            NonWord | Delimiter => BONUS_NON_WORD,
            White => white,
            _ => 0,
        }
    }
}

verified_kernel! {
    #[inline]
    fn fold_char(
        c: char, case_sensitive: bool, normalize: bool,
        lower: impl Fn(char) -> char, normal: impl Fn(char) -> char
    ) -> [folded: char]
    ghost [lc: spec_fn(char) -> char, norm: spec_fn(char) -> char]
    requires [
        forall |x: char| lower.requires((x,)) && normal.requires((x,)),
        forall |x: char, y: char| #[trigger] lower.ensures((x,), y) ==> y == lc(x),
        forall |x: char, y: char| #[trigger] normal.ensures((x,), y) ==> y == norm(x),
    ]
    ensures [folded == if normalize { norm(if case_sensitive { c } else { lc(c) }) }
        else if case_sensitive { c } else { lc(c) }]
    {
        let c = if case_sensitive { c } else { lower(c) };
        if normalize { normal(c) } else { c }
    }
}

verified_kernel! {
    #[inline]
    fn prefilterable(
        pattern: &[char], has_foldable: bool, case_sensitive: bool, stable: impl Fn(char) -> bool
    ) -> [ok: bool]
    ghost [unchanged: spec_fn(char) -> bool]
    requires [
        forall |r: char| stable.requires((r,)),
        forall |r: char, b: bool| #[trigger] stable.ensures((r,), b) ==> b == unchanged(r),
    ]
    ensures [
        ok == (forall |p: int| 0 <= p < pattern.len() ==> {
            let c = #[trigger] pattern@[p];
            if vstd::std_specs::char::is_ascii(c) { !has_foldable } else { case_sensitive || unchanged(c) }
        }),
    ] {
        let is_ascii = scan_closure!(|c: &char| -> [b: bool]
            requires [true] ensures [b == vstd::std_specs::char::is_ascii(*c)] { c.is_ascii() });
        if has_foldable && pattern.iter().any(is_ascii) {
            return false;
        }
        let safe = scan_closure!(|c: &char| -> [b: bool] requires [true]
            ensures [b == (vstd::std_specs::char::is_ascii(*c) || unchanged(*c))] { c.is_ascii() || stable(*c) });
        case_sensitive || pattern.iter().all(safe)
    }
}
