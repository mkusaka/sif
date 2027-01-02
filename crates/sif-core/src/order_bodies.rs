use std::cmp::Ordering;
use std::vec::IntoIter;

order_uses!(
    pack_rank,
    radix_pass,
    reverse_index,
    bitmap_test,
    bitmap_write
);

pub(crate) type Priority = (u64, i32, usize);

verified_kernel! {
    #[inline]
    fn merge_priority(rank: RankedItem, index: i32, list: usize, sorted: bool, tac: bool) -> [priority: Priority]
    requires []
    ensures [
        priority.0 == if sorted { rank_key(rank) } else { 0u64 },
        priority.1 as int == if sorted && tac { -1 - index as int } else { index as int },
        priority.2 == list,
    ] {
        let tie = if sorted && tac { !index } else { index };
        kernel_proof! {
            if sorted && tac {
                assert(tie == (-1i32).wrapping_sub(index)) by (bit_vector) requires tie == !index;
            }
        }
        (if sorted { order_key(rank) } else { 0 }, tie, list)
    }
}
pub(crate) type ChunkBitmap = [u64; CHUNK_SIZE / 64];

order_imports! {
    use crate::lemmas_psort::*;
    use vstd::{multiset::Multiset, std_specs::iter::IteratorSpec};
}

order_trait! {
    trait PriorityQueue {
        spec [spec fn members(&self) -> Multiset<Priority>;]

        fn pop_min(&mut self) -> [ret: Option<Priority>]
        ensures [
            ret.is_none() <==> old(self).members().len() == 0,
            ret.is_none() ==> final(self).members() == old(self).members(),
            ret.is_some() ==> {
                let p = ret.unwrap();
                let before = old(self).members();
                before.contains(p) && final(self).members() == before.remove(p) &&
                    forall |q: Priority| #[trigger] before.contains(q) ==> priority_le(p, q)
            },
        ];

        fn push_head(&mut self, priority: Priority) -> [unit: ()]
        ensures [final(self).members() == old(self).members().insert(priority)];
    }
}

order_structs! {
    pub const CHUNK_SIZE: usize = 1024;

    pub(crate) struct AsciiBatchRun<'a> {
        pub(crate) bytes: &'a [u8],
        pub(crate) ends: &'a [u32],
        pub(crate) base: usize,
        pub(crate) first: usize,
    }

    pub(crate) struct AsciiNeedle<'a> {
        pub(crate) head: char,
        pub(crate) tail: &'a [char],
        pub(crate) repeated: bool,
        pub(crate) sensitive: bool,
    }

    pub(crate) enum MatchDecision {
        Miss,
        Denied,
        Matched([u16; 4]),
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub enum Criterion {
        #[default]
        Score,
        Chunk,
        Length,
        Begin,
        End,
        Pathname,
    }

    #[derive(Default)]
    pub(crate) struct Bounds {
        pub(crate) valid: bool,
        pub(crate) min_begin: usize,
        pub(crate) min_end: usize,
        pub(crate) max_end: usize,
    }
}

verified_kernel! {
    #[inline]
    fn bounds_add(bounds: &mut Bounds, offset: [i32; 2]) -> [unit: ()]
    requires []
    ensures [
        offset@[0] >= offset@[1] ==> *final(bounds) == *old(bounds),
        offset@[0] < offset@[1] ==> {
            let cap = u16::MAX as int;
            let before = old(bounds);
            let begin = (offset@[0] as usize) as int;
            let end = (offset@[1] as usize) as int;
            final(bounds).valid &&
            final(bounds).min_begin == vstd::math::min(begin, if before.valid { before.min_begin as int } else { cap }) &&
            final(bounds).min_end == vstd::math::min(end, if before.valid { before.min_end as int } else { cap }) &&
            final(bounds).max_end == vstd::math::max(end, before.max_end as int)
        },
    ] {
        let [begin, end] = offset;
        if begin < end {
            if !bounds.valid {
                bounds.min_begin = usize::from(u16::MAX);
                bounds.min_end = usize::from(u16::MAX);
            }
            bounds.valid = true;
            bounds.min_begin = bounds.min_begin.min(begin as usize);
            bounds.min_end = bounds.min_end.min(end as usize);
            bounds.max_end = bounds.max_end.max(end as usize);
        }
    }
}

verified_kernel! {
    #[inline]
    fn bounds_direct(begin: usize, end: usize) -> [bounds: Bounds]
    requires []
    ensures [bounds.valid, bounds.min_begin == begin, bounds.min_end == end, bounds.max_end == end] {
        Bounds { valid: true, min_begin: begin, min_end: end, max_end: end }
    }
}

verified_kernel! {
    #[inline]
    fn saturated_point(value: i64) -> [point: u16]
    requires []
    ensures [point as int == sat_point(value as int)] {
        value.clamp(0, i64::from(u16::MAX)) as u16
    }
}

verified_kernel! {
    #[inline]
    fn end_point(end: i64, white: i64, trimmed: u16) -> [point: u16]
    by nonlinear_arith
    requires [
        // Sufficient for both the multiply and the subtraction from MAX.
        i64::MIN + u16::MAX <= (end as int - white) * u16::MAX <= i64::MAX,
    ]
    ensures [
        end <= white ==> point == u16::MAX,
        end > white ==> point as int == sat_point(u16::MAX as int -
            ((end as int - white) * u16::MAX) / (trimmed as int + 1)),
    ] {
        let max = i64::from(u16::MAX);
        saturated_point(max - max * (end - white) / (i64::from(trimmed) + 1))
    }
}
use crate::result::RankedItem;

verified_kernel! {
    #[inline]
    fn word_left(_n: usize, begin: usize, get: impl Fn(usize) -> char) -> [left: usize]
    ghost [text: Seq<char>]
    requires [_n == text.len(), text_access(get, text), begin <= _n]
    ensures [
        left <= begin, left > 0 ==> white(text[left as int - 1]),
        forall |i: int| left <= i < begin ==> !white(#[trigger] text[i]),
    ] {
        let mut b = begin;
        kernel_while!([b > 0] invariant [
            _n == text.len(), text_access(get, text), b <= begin <= _n,
            forall |i: int| b <= i < begin ==> !white(#[trigger] text[i]),
        ] decreases [b] {
            if get(b - 1).is_whitespace() {
                return b;
            }
            b -= 1;
        });
        b
    }
}

verified_kernel! {
    #[inline]
    fn word_right(n: usize, end: usize, get: impl Fn(usize) -> char) -> [right: usize]
    ghost [text: Seq<char>]
    requires [n == text.len(), text_access(get, text)]
    ensures [
        end <= right <= vstd::math::max(end as int, n as int),
        right < n ==> white(text[right as int]),
        forall |i: int| end <= i < right ==> !white(#[trigger] text[i]),
    ] {
        let mut e = end;
        kernel_while!([e < n] invariant [
            n == text.len(), text_access(get, text), end <= e <= vstd::math::max(end as int, n as int),
            forall |i: int| end <= i < e ==> !white(#[trigger] text[i]),
        ] decreases [n as int - e] {
            if get(e).is_whitespace() {
                return e;
            }
            e += 1;
        });
        e
    }
}

verified_kernel! {
    #[inline]
    fn path_separator(n: usize, get: impl Fn(usize) -> char) -> [last: i64]
    ghost [text: Seq<char>]
    requires [n == text.len(), n <= i64::MAX, text_access(get, text)]
    ensures [last_separator(text, last as int)] {
        let mut i = n;
        kernel_while!([i > 0] invariant [
            n == text.len(), n <= i64::MAX, text_access(get, text), i <= n,
            forall |j: int| i <= j < n ==> !separator(#[trigger] text[j]),
        ] decreases [i] {
            i -= 1;
            if matches!(get(i), '/' | '\\') {
                return i as i64;
            }
        });
        -1
    }
}

verified_kernel! {
    #[inline]
    fn white_stop(n: usize, begin: usize, get: impl Fn(usize) -> char) -> [stop: i64]
    ghost [text: Seq<char>]
    requires [n == text.len(), n <= i64::MAX, text_access(get, text)]
    ensures [white_prefix(text, begin, stop as int)] {
        let mut i = 0;
        kernel_while!([i < n] invariant [
            n == text.len(), n <= i64::MAX, text_access(get, text), i <= n, i <= begin,
            forall |j: int| 0 <= j < i ==> white(#[trigger] text[j]),
        ] decreases [n - i] {
            if i == begin {
                return i as i64;
            }
            let c = get(i);
            if !c.is_whitespace() {
                return i as i64;
            }
            kernel_proof! { assert(white(text[i as int])); }
            i += 1;
        });
        let stop = n.saturating_sub(1) as i64;
        kernel_proof! {
            assert(i == n);
            assert(white_prefix(text, begin, stop as int));
        }
        stop
    }
}

verified_kernel! {
    #[inline]
    fn bounds_points(bounds: &Bounds, n: usize, score: i32, criteria: &[Criterion],
                     get: impl Fn(usize) -> char + Copy, trim: impl Fn() -> u16) -> [points: [u16; 4]]
    ghost [text: Seq<char>, trimmed: u16]
    requires [
        n == text.len(), n <= 0x3fff_ffff_ffffint, text_access(get, text),
        trim.requires(()), forall |m: u16| #[trigger] trim.ensures((), m) ==> m == trimmed,
        bounds.valid ==> bounds.min_begin <= 0x3fff_ffff_ffffint && bounds.min_end <= 0x3fff_ffff_ffffint
            && -0x3fff_ffff_ffffint <= bounds.max_end as i64 <= 0x3fff_ffff_ffffint,
        bounds.valid && criteria@.take(vstd::math::min(4, criteria.len() as int)).contains(Criterion::Chunk)
            ==> bounds.min_begin <= n,
    ]
    ensures [
        forall |i: int| 0 <= i < 4 ==> if i < criteria.len() {
            point_for(*bounds, criteria@[i], text, trimmed, score, #[trigger] points@[3 - i])
        } else { points@[3 - i] == 0 },
    ] {
        let mut points = [0; 4];
        let mut i = 0;
        let end = criteria.len().min(4);
        kernel_while!([i < end] invariant [
            end == vstd::math::min(4, criteria.len() as int), i <= end,
            n == text.len(), n <= 0x3fff_ffff_ffffint, text_access(get, text),
            trim.requires(()), forall |m: u16| #[trigger] trim.ensures((), m) ==> m == trimmed,
            bounds.valid ==> bounds.min_begin <= 0x3fff_ffff_ffffint && bounds.min_end <= 0x3fff_ffff_ffffint
                && -0x3fff_ffff_ffffint <= bounds.max_end as i64 <= 0x3fff_ffff_ffffint,
            bounds.valid && criteria@.take(end as int).contains(Criterion::Chunk) ==> bounds.min_begin <= n,
            forall |j: int| 0 <= j < i ==>
                point_for(*bounds, criteria@[j], text, trimmed, score, #[trigger] points@[3 - j]),
            forall |j: int| i <= j < 4 ==> #[trigger] points@[3 - j] == 0,
        ] decreases [end - i] {
            let c = criteria[i];
            let point = match c {
                Criterion::Score => u16::MAX - saturated_point(i64::from(score)),
                Criterion::Length => trim(),
                Criterion::Chunk if bounds.valid => {
                    kernel_proof! { assert(criteria@.take(end as int)[i as int] == c); }
                    let b = order_call!(word_left(n, bounds.min_begin, get), text);
                    let e = order_call!(word_right(n, bounds.max_end, get), text);
                    kernel_proof! {
                        assert(b <= n);
                        if bounds.max_end <= n { assert(e <= n); }
                        else { assert(e == bounds.max_end); }
                    }
                    let value = saturated_point(e as i64 - b as i64);
                    kernel_proof! {
                        assert(chunk_edges(text, bounds.min_begin, bounds.max_end, b as int, e as int));
                        assert(point_for(*bounds, c, text, trimmed, score, value));
                    }
                    value
                }
                Criterion::Pathname if bounds.valid => {
                    let last = order_call!(path_separator(n, get), text);
                    let value = if last <= bounds.min_begin as i64 {
                        saturated_point(bounds.min_begin as i64 - last)
                    } else {
                        u16::MAX
                    };
                    kernel_proof! { assert(point_for(*bounds, c, text, trimmed, score, value)); }
                    value
                }
                Criterion::Begin if bounds.valid => {
                    let white = order_call!(white_stop(n, bounds.min_begin, get), text);
                    let value = saturated_point(bounds.min_end as i64 - white);
                    kernel_proof! { assert(point_for(*bounds, c, text, trimmed, score, value)); }
                    value
                }
                Criterion::End if bounds.valid => {
                    let white = order_call!(white_stop(n, bounds.min_begin, get), text);
                    let value = end_point(bounds.max_end as i64, white, trim());
                    kernel_proof! { assert(point_for(*bounds, c, text, trimmed, score, value)); }
                    value
                }
                _ => u16::MAX,
            };
            kernel_proof! { assert(point_for(*bounds, c, text, trimmed, score, point)); }
            points[3 - i] = point;
            i += 1;
        });
        points
    }
}

verified_kernel! {
    #[inline]
    fn order_key(rank: RankedItem) -> [key: u64]
    requires []
    ensures [key == rank_key(rank)] {
        let [a, b, c, d] = rank.points;
        pack_rank(a, b, c, d)
    }
}

verified_kernel! {
    #[inline]
    fn rank_compare(a: RankedItem, b: RankedItem, tac: bool) -> [order: Ordering]
    requires []
    ensures [
        (order == Ordering::Less) <==> rank_lt(a, b, tac),
        (order == Ordering::Greater) <==> rank_lt(b, a, tac),
        (order == Ordering::Equal) <==> a == b,
    ] {
        kernel_proof! { rank_total(a, b, a, tac); }
        match order_key(a).cmp(&order_key(b)) {
            Ordering::Equal => {
                let (x, y) = if tac { (b, a) } else { (a, b) };
                match x.chunk.cmp(&y.chunk) {
                    Ordering::Equal => x.item.cmp(&y.item),
                    different => different,
                }
            }
            different => different,
        }
    }
}

verified_kernel! {
    #[inline]
    fn rank_precedes(a: RankedItem, b: RankedItem, tac: bool) -> [before: bool]
    requires []
    ensures [before <==> rank_lt(a, b, tac) || !tac && a == b] {
        match rank_compare(a, b, tac) {
            Ordering::Less => true,
            Ordering::Equal => !tac,
            Ordering::Greater => false,
        }
    }
}

verified_kernel! {
    #[inline]
    fn or_key(acc: u64, next: &RankedItem) -> [combined: u64]
    requires []
    ensures [combined == acc | rank_key(*next)] {
        acc | order_key(*next)
    }
}

verified_kernel! {
    #[inline]
    fn keys_or(items: &[RankedItem]) -> [keys: u64]
    requires []
    ensures [
        forall |i: int, s: u32| 0 <= i < items.len() && s < 64 && (keys >> s) as u8 == 0 ==>
            #[trigger] crate::lemmas_core::radix_digit(items@[i], s) == 0,
        forall |s: u32| s < 64 ==> #[trigger] crate::lemmas_core::word_bit(keys, s) ==
            (exists |i: int| 0 <= i < items.len() && #[trigger] crate::lemmas_core::word_bit(rank_key(items@[i]), s)),
    ] {
        let iter = items.iter();
        order_ghost!(let stream = iter.remaining());
        order_ghost!(let produced = iter.produces());
        let keys = iter.fold(0, or_key);
        kernel_proof! {
            use vstd::std_specs::iter::fold_prefix;
            let trace = choose |t: Seq<u64>| #[trigger] fold_prefix(stream, produced, 0u64, or_key, t)
                && t.len() == stream.len() + 1 && t.last() == keys;
            assert forall |j: int| 0 <= j < items.len() implies
                trace[j + 1] == #[trigger] trace[j] | rank_key(items@[j]) by {
                assert(*stream[j] == items@[j]);
                assert(or_key.ensures((trace[j], stream[j]), trace[j + 1]));
            }
            or_trace(items@, trace, items.len() as int);
        }
        keys
    }
}

verified_kernel! {
    #[inline]
    fn radix_lsd(items: &mut [RankedItem], scratch: &mut [RankedItem]) -> [unit: ()]
    requires [old(items).len() > 0, old(items).len() == old(scratch).len()]
    ensures [
        exists |p: spec_fn(int) -> int| #[trigger] placement(old(items)@, final(items)@, p)
            && occurrence_order(old(items)@, p, 64, false),
    ] {
        order_ghost!(let original = items@);
        order_ghost!(let output = final(items)@);
        order_ghost!(let workspace = final(scratch)@);
        let (mut src, mut dst) = (&mut *items, &mut *scratch);
        let mut swapped = false;
        let key_or = keys_or(src);
        let mut shift = 0u32;
        order_ghost!(let mut pos: spec_fn(int) -> int = |i: int| i);
        kernel_while!([shift < 64] invariant [
            shift <= 64, shift % 8 == 0,
            src.len() == original.len(), dst.len() == original.len(), original.len() > 0,
            placement(original, src@, pos), occurrence_order(original, pos, shift, false),
            forall |i: int, s: u32| 0 <= i < original.len() && s < 64 && (key_or >> s) as u8 == 0 ==>
                #[trigger] crate::lemmas_core::radix_digit(original[i], s) == 0,
            // Of the two borrows, exactly one leads back to each output slice.
            !swapped ==> final(src)@ == output && final(dst)@ == workspace,
            swapped ==> final(dst)@ == output && final(src)@ == workspace,
        ] decreases [64 - shift] {
            order_ghost!(let before = src@);
            let written = if (key_or >> shift) as u8 != 0 {
                radix_pass(src, dst, shift)
            } else {
                kernel_proof! {
                    assert forall |i: int| 0 <= i < before.len() implies
                        #[trigger] crate::lemmas_core::radix_digit(before[i], shift) == 0 by {
                        let j = placed_input(original, before, pos, i);
                        assert(before[i] == original[j]);
                    }
                    }
                false
            };
            if written {
                std::mem::swap(&mut src, &mut dst);
                swapped = !swapped;
            }
            kernel_proof! {
                extend_order(original, before, src@, pos, written, shift);
                pos = composed(pos, pass_map(before, shift, written));
            }
            shift += 8;
        });
        if swapped {
            dst.copy_from_slice(src);
        }
        kernel_proof! {
            assert(placement(original, output, pos));
        }
    }
}

verified_kernel! {
    #[inline]
    fn equal_key_run(items: &[RankedItem]) -> [len: usize]
    requires [items.len() > 0]
    ensures [
        1 <= len <= items.len(),
        forall |i: int| 0 <= i < len ==> rank_key(#[trigger] items@[i]) == rank_key(items@[0]),
        len < items.len() ==> rank_key(items@[len as int]) != rank_key(items@[0]),
    ] {
        let key = order_key(items[0]);
        let mut len = 1;
        let tail = &items[1..];
        verified_for!(next in tail.iter(), seen, invariant [
            len as int == 1 + seen.index@,
            items.len() > 0,
            tail@ == items@.subrange(1, items.len() as int),
            seen.seq().len() == tail.len(),
            forall |i: int| 0 <= i < tail.len() ==> *(#[trigger] seen.seq()[i]) == tail@[i],
            forall |i: int| 0 <= i < len ==> rank_key(#[trigger] items@[i]) == key,
        ] {
            kernel_proof! { assert(*next == items@[len as int]); }
            if order_key(*next) != key {
                return len;
            }
            len += 1;
        });
        len
    }
}

verified_kernel! {
    #[inline]
    fn reverse_ties(items: &mut [RankedItem]) -> [unit: ()]
    requires [sorted_keys(old(items)@)]
    ensures [
        exists |p: spec_fn(int) -> int| #[trigger] placement(old(items)@, final(items)@, p)
            && occurrence_order(old(items)@, p, 64, true),
    ] {
        order_ghost!(let original = items@);
        order_ghost!(let output = final(items)@);
        order_ghost!(let mut first = 0int);
        order_ghost!(let mut done = Seq::<RankedItem>::empty());
        order_ghost!(let mut pos: spec_fn(int) -> int = |i: int| i);
        let mut rest = items;
        kernel_while!([!rest.is_empty()] invariant [
            sorted_keys(original),
            0 <= first <= original.len(), done.len() == first,
            first == 0 || first == original.len() || rank_key(original[first - 1]) < rank_key(original[first]),
            rest@ == original.subrange(first, original.len() as int),
            done + final(rest)@ == output,
            placement(original, done + rest@, pos), reversal_progress(original, pos, first),
        ] decreases [rest.len()] {
            let len = equal_key_run(rest);
            order_ghost!(let before = done + rest@);
            order_ghost!(let end = first + len);
            kernel_proof! {
                assert forall |i: int| first <= i < end implies rank_key(#[trigger] original[i]) == rank_key(original[first]) by {
                    assert(rest@[i - first] == original[i]);
                    assert(rest@[0] == original[first]);
                }
                if end < original.len() {
                    assert(rest@[len as int] == original[end]);
                    assert(rank_key(original[first]) < rank_key(original[end]));
                    assert(rank_key(original[end - 1]) < rank_key(original[end]));
                }
            }
            let (group, next) = rest.split_at_mut(len);
            order_ghost!(let group_before = group@);
            group.reverse();
            kernel_proof! {
                let after = (done + group@) + next@;
                let q = mirror(first, end);
                assert(before =~= (done + group_before) + next@);
                mirror_placement(done, group_before, next@);
                assert(placement(before, after, q));
                reverse_group(original, before, after, pos, first, end);
                assert((done + group@) + final(next)@ =~= done + (final(group)@ + final(next)@));
                assert(final(group)@ == group@);
                pos = composed(pos, q);
                done = done + group@;
                first = end;
            }
            rest = next;
        });
        kernel_proof! {
            assert(rest@ =~= Seq::empty());
            assert(final(rest)@ == rest@);
            assert(placement(original, output, pos));
            reversed_order(original, pos);
        }
    }
}

verified_kernel! {
    #[inline]
    fn radix_sort_large(items: &mut [RankedItem], tac: bool, scratch: &mut Vec<RankedItem>) -> [unit: ()]
    requires [old(items).len() > 0]
    ensures [
        old(items)@.to_multiset() == final(items)@.to_multiset(),
        sorted_keys(final(items)@),
        exists |p: spec_fn(int) -> int| #[trigger] placement(old(items)@, final(items)@, p)
            && occurrence_order(old(items)@, p, 64, tac),
    ] {
        order_ghost!(let original = items@);
        scratch.resize(items.len(), RankedItem { chunk: 0, item: 0, points: [0; 4] });
        radix_lsd(items, scratch.as_mut_slice());
        order_ghost!(let sorted = items@);
        order_ghost!(let p = choose |p: spec_fn(int) -> int| #[trigger] placement(original, sorted, p) && occurrence_order(original, p, 64, false));
        kernel_proof! {
            placed_sorted(original, sorted, p, false);
            placed_multiset(original, sorted, p);
        }
        if tac {
            reverse_ties(items);
            kernel_proof! {
                let q = choose |q: spec_fn(int) -> int| #[trigger] placement(sorted, items@, q) && occurrence_order(sorted, q, 64, true);
                compose_tac(original, sorted, items@, p, q);
                placed_sorted(original, items@, composed(p, q), true);
                placed_multiset(sorted, items@, q);
            }
        }
    }
}

verified_kernel! {
    #[inline]
    fn pass_orient(index: usize, count: usize, reverse: bool) -> [oriented: usize]
    requires [index < count]
    ensures [oriented < count, oriented == oriented_index(index as int, count as int, reverse)] {
        if reverse { reverse_index(index, count) } else { index }
    }
}

verified_kernel! {
    #[inline]
    fn pass_find(index: i32, min: i32, count: usize, tac: bool) -> [position: Option<usize>]
    requires []
    ensures [
        position.is_some() <==> 0 <= index as int - min < count,
        position.is_some() ==> position.unwrap() < count &&
            min as int + oriented_index(position.unwrap() as int, count as int, tac) == index,
        forall |i: int| 0 <= i < count && min as int + #[trigger] oriented_index(i, count as int, tac) == index
            ==> position == Some(i as usize),
    ] {
        let i = usize::try_from(i64::from(index) - i64::from(min)).ok()?;
        if i < count { Some(pass_orient(i, count, tac)) } else { None }
    }
}

verified_kernel! {
    #[inline]
    fn pass_order(min: i32, max: i32, count: usize, tac: bool) -> [order: Option<(i32, bool)>]
    requires []
    ensures [
        order.is_some() <==> count != 0 && count as int == distance32(min, max),
        order.is_some() ==> order.unwrap().1 == tac &&
            (if tac { distance32(min, order.unwrap().0) == count as int - 1 } else { order.unwrap().0 == min }),
    ] {
        let raw = i64::from(max) - i64::from(min);
        let distance = raw as u32;
        kernel_proof! { wrapping_distance(min, max, raw, distance); }
        if count == 0 || distance as usize != count {
            return None;
        }
        let start = if tac { max.wrapping_sub(1) } else { min };
        kernel_proof! { pass_order_distance(min, max, start, count, tac); }
        Some((start, tac))
    }
}

verified_kernel! {
    #[inline]
    fn scanner_workers(requested: usize, chunks: usize) -> [workers: usize]
    requires [requested > 0, chunks > 0]
    ensures [1 <= workers <= chunks, workers <= requested, workers == requested || workers == chunks] {
        requested.min(chunks)
    }
}

verified_kernel! {
    #[inline]
    fn tail_drop(count: usize, tail: usize) -> [drop: usize]
    requires []
    ensures [
        drop <= count,
        tail == 0 ==> drop == 0,
        tail != 0 ==> count as int - drop == vstd::math::min(tail as int, count as int),
    ] {
        if tail == 0 { 0 } else { count.saturating_sub(tail) }
    }
}

verified_kernel! {
    #[inline]
    fn after_trim(count: usize, drop: usize, header_lines: usize, pinned: usize) -> [sizes: (usize, usize)]
    requires [drop <= count]
    ensures [sizes.0 as int + drop == count, sizes.1 == vstd::math::min(drop as int,
        vstd::math::max(0, header_lines as int - pinned))] {
        (count - drop, drop.min(header_lines.saturating_sub(pinned)))
    }
}

verified_kernel! {
    #[inline]
    fn after_push(count: usize, filling: usize, capacity: usize) -> [shape: (usize, bool)]
    requires [count < usize::MAX, filling < capacity, filling <= count]
    ensures [
        shape.0 as int == count as int + 1,
        shape.1 <==> filling as int + 1 == capacity,
        !shape.1 ==> filling as int + 1 < capacity,
    ] {
        (count + 1, filling + 1 == capacity)
    }
}

order_generic! {
    #[inline]
    fn push_record<C, T>(chunks: &mut std::collections::VecDeque<C>, filling: &mut Vec<T>, count: &mut usize,
                         capacity: usize, item: T, publish: impl Fn(Vec<T>) -> C) -> [unit: ()]
    ghost [view: spec_fn(C) -> Seq<T>]
    requires [
        old(filling).len() < capacity,
        *old(count) < usize::MAX,
        *old(count) as int == records(old(chunks)@, view).len() as int + old(filling).len(),
        forall |items: Vec<T>| #[trigger] items.len() == capacity ==> publish.requires((items,)),
        forall |items: Vec<T>, chunk: C| items.len() == capacity && #[trigger] publish.ensures((items,), chunk)
            ==> view(chunk) == items@,
    ]
    ensures [
        final(filling).len() < capacity,
        *final(count) as int == *old(count) as int + 1,
        *final(count) as int == records(final(chunks)@, view).len() as int + final(filling).len(),
        records(final(chunks)@, view) + final(filling)@ == (records(old(chunks)@, view) + old(filling)@).push(item),
    ] {
        let (next, full) = after_push(*count, filling.len(), capacity);
        *count = next;
        filling.push(item);
        if full {
            let mut batch = Vec::new();
            std::mem::swap(&mut batch, filling);
            kernel_proof! { assert(batch.len() == capacity); }
            let chunk = publish(batch);
            chunks.push_back(chunk);
            kernel_proof! { records_append(old(chunks)@, chunk, view); }
        }
        kernel_proof! {
            assert(records(chunks@, view) + filling@ =~= (records(old(chunks)@, view) + old(filling)@).push(item));
        }
    }
}

verified_kernel! {
    #[inline]
    fn cache_search<const N: usize>(key: &[u8], get: impl Fn(&[u8]) -> Option<[u64; N]>)
        -> [found: Option<[u64; N]>]
    ghost [entries: Map<Seq<u8>, [u64; N]>]
    requires [
        forall |s: &[u8]| get.requires((s,)),
        forall |s: &[u8], v: Option<[u64; N]>| #[trigger] get.ensures((s,), v) ==> v == cache_value(entries, s@),
    ]
    ensures [
        found.is_none() <==> forall |i: int| 1 <= i < key.len() ==> #[trigger] cache_candidate(entries, key@, i).is_none(),
        found.is_some() ==> exists |i: int| 1 <= i < key.len() && #[trigger] cache_candidate(entries, key@, i) == found
            && forall |j: int| 1 <= j < i ==> #[trigger] cache_candidate(entries, key@, j).is_none(),
    ] {
        let mut i = 1;
        let n = key.len();
        kernel_while!([i < n] invariant [
            1 <= i, n == key.len(),
            forall |j: int| 1 <= j < i && j < n ==> #[trigger] cache_candidate(entries, key@, j).is_none(),
            forall |s: &[u8]| get.requires((s,)),
            forall |s: &[u8], v: Option<[u64; N]>| #[trigger] get.ensures((s,), v) ==> v == cache_value(entries, s@),
        ] decreases [n - i] {
            let prefix = get(&key[..n - i]);
            let value = if prefix.is_some() { prefix } else { get(&key[i..]) };
            kernel_proof! { assert(cache_candidate(entries, key@, i as int) == value); }
            if value.is_some() {
                return value;
            }
            i += 1;
        });
        None
    }
}

order_generic! {
    #[inline]
    fn skip_chunks<C; T>(chunks: &[C], n: usize, length: impl Fn(&C) -> usize) -> [cut: (&[C], usize)]
    ghost [view: spec_fn(C) -> Seq<T>]
    requires [chunk_lengths(length, view)]
    ensures [
        cut.0.len() <= chunks.len(), cut.0@ == chunks@.skip(chunks.len() as int - cut.0.len()),
        cut.0.len() > 0 ==> cut.1 < view(cut.0@[0]).len(),
        cut.0.len() == 0 ==> cut.1 == 0,
        dropping(records(cut.0@, view), cut.1 as int) == dropping(records(chunks@, view), n as int),
    ] {
        let mut remaining = chunks;
        let mut skip = n;
        order_ghost!(let wanted = dropping(records(remaining@, view), skip as int));
        order_ghost!(let original = remaining@);
        kernel_while!([!remaining.is_empty()] invariant [
            chunk_lengths(length, view),
            original == chunks@, wanted == dropping(records(chunks@, view), n as int),
            remaining.len() <= original.len(), remaining@ == original.skip(original.len() as int - remaining.len()),
            dropping(records(remaining@, view), skip as int) == wanted,
        ] decreases [remaining.len()] {
            let (first, rest) = remaining.split_first().unwrap();
            let len = length(first);
            if skip < len { return (remaining, skip); }
            kernel_proof! {
                records_head(remaining@, view);
                dropping_concat(view(*first), records(rest@, view), skip as int);
                assert(rest@ =~= original.skip(original.len() as int - rest.len()));
            }
            skip -= len;
            remaining = rest;
        });
        kernel_proof! { records_empty(remaining@, view); }
        (remaining, 0)
    }
}

order_generic! {
    #[inline]
    fn trim_chunks<C; T>(chunks: &mut std::collections::VecDeque<C>, n: usize, length: impl Fn(&C) -> usize,
                         retire: impl Fn(&C), partial: impl Fn(&C, usize) -> C) -> [drain: usize]
    ghost [view: spec_fn(C) -> Seq<T>, filling: Seq<T>]
    requires [
        n <= records(old(chunks)@, view).len() as int + filling.len(),
        chunk_lengths(length, view),
        forall |c: &C| retire.requires((c,)),
        forall |c: &C, i: usize| i < view(*c).len() ==> partial.requires((c, i)),
        forall |c: &C, i: usize, tail: C| i < view(*c).len() && #[trigger] partial.ensures((c, i), tail)
            ==> view(tail) == view(*c).skip(i as int),
    ]
    ensures [
        drain == vstd::math::max(0, n as int - records(old(chunks)@, view).len()),
        records(final(chunks)@, view) == dropping(records(old(chunks)@, view), n as int),
        drain <= filling.len(),
        records(final(chunks)@, view) + filling.skip(drain as int) ==
            (records(old(chunks)@, view) + filling).skip(n as int),
    ] {
        let mut skip = n;
        order_ghost!(let before = records(chunks@, view));
        order_ghost!(let requested = skip as int);
        kernel_while!([skip != 0] invariant [
            chunk_lengths(length, view),
            forall |c: &C| retire.requires((c,)),
            forall |c: &C, i: usize| i < view(*c).len() ==> partial.requires((c, i)),
            forall |c: &C, i: usize, tail: C| i < view(*c).len() && #[trigger] partial.ensures((c, i), tail)
                ==> view(tail) == view(*c).skip(i as int),
            before == records(old(chunks)@, view), requested == n,
            n <= before.len() as int + filling.len(),
            records(chunks@, view).len() as int - skip == before.len() as int - requested,
            dropping(records(chunks@, view), skip as int) == dropping(before, requested),
        ] decreases [chunks.len()] {
            order_ghost!(let current = chunks@);
            let Some(first) = chunks.pop_front() else {
                kernel_proof! {
                    records_empty(chunks@, view);
                    assert(dropping(records(chunks@, view), skip as int) =~= records(chunks@, view));
                    trim_reconstruct(before, filling, records(chunks@, view), requested, skip as int);
                }
                return skip;
            };
            retire(&first);
            let len = length(&first);
            kernel_proof! {
                records_head(current, view);
                dropping_concat(view(first), records(chunks@, view), skip as int);
            }
            if skip < len {
                let tail = partial(&first, skip);
                order_ghost!(let rest = chunks@);
                chunks.push_front(tail);
                kernel_proof! {
                    records_head(chunks@, view);
                    assert(chunks@.drop_first() =~= rest);
                    trim_reconstruct(before, filling, records(chunks@, view), requested, 0);
                }
                return 0;
            }
            skip -= len;
        });
        kernel_proof! {
            assert(dropping(records(chunks@, view), 0) =~= records(chunks@, view));
            trim_reconstruct(before, filling, records(chunks@, view), requested, 0);
        }
        0
    }
}

order_generic! {
    #[inline]
    fn take_items<C, T>(chunks: &[C], n: usize, items: impl Fn(&C) -> &[T], copy: impl Fn(&T) -> T) -> [out: Vec<T>]
    ghost [view: spec_fn(C) -> Seq<T>, copied: spec_fn(T) -> T]
    requires [
        forall |c: &C| items.requires((c,)),
        forall |c: &C, s: &[T]| #[trigger] items.ensures((c,), s) ==> s@ == view(*c),
        forall |item: &T| copy.requires((item,)),
        forall |item: &T, dst: T| #[trigger] copy.ensures((item,), dst) ==> dst == copied(*item),
    ]
    ensures [out@ == taking(records(chunks@, view), n as int).map_values(copied)] {
        let mut out = Vec::new();
        let mut remaining = chunks;
        let mut want = n;
        order_ghost!(let expected = taking(records(chunks@, view), n as int).map_values(copied));
        kernel_while!([want != 0 && !remaining.is_empty()] invariant [
            forall |c: &C| items.requires((c,)),
            forall |c: &C, s: &[T]| #[trigger] items.ensures((c,), s) ==> s@ == view(*c),
            forall |item: &T| copy.requires((item,)),
            forall |item: &T, dst: T| #[trigger] copy.ensures((item,), dst) ==> dst == copied(*item),
            expected == taking(records(chunks@, view), n as int).map_values(copied),
            out@ + taking(records(remaining@, view), want as int).map_values(copied) == expected,
        ] decreases [remaining.len()] {
            let (first, rest) = remaining.split_first().unwrap();
            let batch = items(first);
            let take = want.min(batch.len());
            let batch = &batch[..take];
            order_ghost!(let prefix = out@);
            kernel_proof! {
                records_head(remaining@, view);
                taking_concat(view(*first), records(rest@, view), want as int, copied);
            }
            verified_for!(item in batch.iter(), seen, invariant [
                forall |item: &T| copy.requires((item,)),
                forall |item: &T, dst: T| #[trigger] copy.ensures((item,), dst) ==> dst == copied(*item),
                out@ == prefix + batch@.take(seen.index@).map_values(copied),
            ] {
                out.push(copy(item));
                kernel_proof! {
                    assert(out@ =~= prefix + batch@.take(seen.index@ + 1).map_values(copied));
                }
            });
            kernel_proof! {
                assert(batch@.take(batch.len() as int) =~= taking(view(*first), want as int));
                assert(out@ + taking(records(rest@, view), want as int - take).map_values(copied) =~= expected);
            }
            want -= take;
            remaining = rest;
        });
        kernel_proof! {
            if remaining.is_empty() { records_empty(remaining@, view); }
            assert(taking(records(remaining@, view), want as int).map_values(copied) =~= Seq::<T>::empty());
            assert(out@ =~= expected);
        }
        out
    }
}

order_generic! {
    #[inline]
    fn count_chunks<C; T>(chunks: &[C], length: impl Fn(&C) -> usize) -> [count: usize]
    ghost [view: spec_fn(C) -> Seq<T>]
    requires [chunk_lengths(length, view), records(chunks@, view).len() <= usize::MAX]
    ensures [count == records(chunks@, view).len()] {
        let mut count = 0;
        kernel_proof! { assert(chunks@.skip(0) =~= chunks@); }
        verified_for!(chunk in chunks.iter(), seen, invariant [
            chunk_lengths(length, view),
            count as int + records(chunks@.skip(seen.index@), view).len() == records(chunks@, view).len(),
            records(chunks@, view).len() <= usize::MAX,
        ] {
            kernel_proof! {
                let i = seen.index@;
                records_head(chunks@.skip(i), view);
                assert(chunks@.skip(i).drop_first() =~= chunks@.skip(i + 1));
            }
            count += length(chunk);
        });
        kernel_proof! { records_empty(chunks@.skip(chunks.len() as int), view); }
        count
    }
}

verified_kernel! {
    #[inline]
    fn merge_through(lists: &mut [IntoIter<RankedItem>], heap: &mut impl PriorityQueue,
                     merged: &mut Vec<RankedItem>, index: usize,
                     priority: impl Fn(RankedItem, usize) -> Priority) -> [rank: RankedItem]
    ghost [before: Seq<Seq<RankedItem>>, key: spec_fn(RankedItem) -> (u64, i32)]
    requires [
        old(lists).len() == before.len(),
        forall |i: int| 0 <= i < before.len() ==> #[trigger] old(lists)@[i].remaining() == before[i],
        frontier(before, key, old(heap).members()),
        merge_prefix(old(merged)@, before, key),
        index < old(merged).len() as int + before.flatten().len() <= usize::MAX,
        forall |r: RankedItem, i: usize| priority.requires((r, i)),
        forall |r: RankedItem, i: usize, p: Priority| #[trigger] priority.ensures((r, i), p) ==> p == entry(key, r, i),
    ]
    ensures [
        final(lists).len() == before.len(),
        index < final(merged).len(), final(merged)@[index as int] == rank,
        final(merged)@.take(old(merged).len() as int) == old(merged)@,
        merge_ordered(final(merged)@, key),
        index as int + 1 == old(merged).len() as int + before.flatten().len() ==>
            final(merged)@.to_multiset() == old(merged)@.to_multiset().add(before.flatten().to_multiset()),
        exists |after: Seq<Seq<RankedItem>>| after.len() == final(lists).len() &&
            (forall |i: int| 0 <= i < after.len() ==> #[trigger] final(lists)@[i].remaining() == after[i]) &&
            #[trigger] frontier(after, key, final(heap).members()) &&
            merge_prefix(final(merged)@, after, key) &&
            final(merged).len() as int + after.flatten().len() == old(merged).len() as int + before.flatten().len() &&
            final(merged)@.to_multiset().add(after.flatten().to_multiset()) ==
                old(merged)@.to_multiset().add(before.flatten().to_multiset()),
    ] {
        order_ghost!(let mut pending = before);
        kernel_while!([merged.len() <= index] invariant [
            lists.len() == pending.len() == before.len(),
            forall |i: int| 0 <= i < pending.len() ==> #[trigger] lists@[i].remaining() == pending[i],
            frontier(pending, key, heap.members()),
            merge_prefix(merged@, pending, key),
            merged.len() >= old(merged).len(),
            merged@.take(old(merged).len() as int) == old(merged)@,
            index < merged.len() as int + pending.flatten().len() <= usize::MAX,
            merged.len() as int + pending.flatten().len() == old(merged).len() as int + before.flatten().len(),
            merged@.to_multiset().add(pending.flatten().to_multiset()) ==
                old(merged)@.to_multiset().add(before.flatten().to_multiset()),
            forall |r: RankedItem, i: usize| priority.requires((r, i)),
            forall |r: RankedItem, i: usize, p: Priority| #[trigger] priority.ensures((r, i), p) ==> p == entry(key, r, i),
        ] decreases [pending.flatten().len()] {
            order_ghost!(let heads = heap.members());
            order_ghost!(let done = merged@);
            kernel_proof! { some_head(pending, key, heads); }
            let p = heap.pop_min().expect("valid result index");
            let (_, _, list) = p;
            kernel_proof! {
                advance_merge(pending, done, key, heads, p);
                merge_move(pending, done, list as int);
            }
            let iter = &mut lists[list];
            order_ghost!(let rest = (*final(iter)).remaining());
            kernel_proof! { assert(iter.remaining() == pending[list as int]); }
            let rank = iter.next().expect("nonempty merge list");
            let next = iter.as_slice().first();
            order_ghost!(let after = pending.update(list as int, pending[list as int].drop_first()));
            if let Some(&next) = next {
                heap.push_head(priority(next, list));
            }
            merged.push(rank);
            kernel_proof! {
                advance_frontier(pending, after, key, heads, p);
                assert(frontier(after, key, heap.members()));
                assert(merged@.take(old(merged).len() as int) =~= old(merged)@);
                assert forall |i: int| 0 <= i < after.len() implies #[trigger] lists@[i].remaining() == after[i] by {
                    if i == list { assert(rest == after[i]); }
                }
                pending = after;
            }
        });
        kernel_proof! {
            assert(exists |after: Seq<Seq<RankedItem>>| after == pending && #[trigger] frontier(after, key, heap.members()));
            if index as int + 1 == old(merged).len() as int + before.flatten().len() {
                broadcast use vstd::multiset::group_multiset_axioms;
                broadcast use vstd::seq_lib::group_to_multiset_ensures;
                assert(pending.flatten() =~= Seq::<RankedItem>::empty());
            }
        }
        merged[index]
    }
}

order_trait! {
    trait ChunkDriver<T> {
        spec [spec fn policy(&self) -> ScanPolicy;]

        fn eligible(&self, _item: &T, i: usize) -> [ret: bool]
        ensures [ret == (self.policy())(i as int).0];

        fn cancelled(&self, i: usize) -> [ret: bool]
        ensures [ret == (self.policy())(i as int).1];

        fn score(&mut self, _item: &T, i: usize) -> [ret: MatchDecision]
        ensures [final(self).policy() == old(self).policy(), ret == (old(self).policy())(i as int).2];
    }
}

order_generic! {
    #[inline]
    fn scan_items<T>(items: &[T], cached: Option<ChunkBitmap>, chunk: u32, out: &mut Vec<RankedItem>,
                     driver: &mut impl ChunkDriver<T>) -> [bits: Option<ChunkBitmap>]
    ghost [policy: ScanPolicy]
    requires [items.len() <= CHUNK_SIZE, policy == old(driver).policy()]
    ensures [
        bits.is_some() <==> first_cancel(policy, items.len() as int, items.len() as int),
        exists |i: int| #[trigger] first_cancel(policy, i, items.len() as int)
            && final(out)@ == old(out)@ + scanned_ranks(policy, cached, chunk, i),
        bits.is_some() ==> forall |j: int| 0 <= j < CHUNK_SIZE ==>
            #[trigger] bitmap_at(bits.unwrap(), j) == (j < items.len() && cache_set(policy, cached, j)),
    ] {
        let mut bits = [0; CHUNK_SIZE / 64];
        let mut i = 0;
        kernel_proof! { bitmap_empty(bits); }
        kernel_while!([i < items.len()] invariant [
            items.len() <= CHUNK_SIZE, i <= items.len(), driver.policy() == policy,
            out@ == old(out)@ + scanned_ranks(policy, cached, chunk, i as int),
            forall |j: int| 0 <= j < i && j % 64 == 0 ==> !(#[trigger] policy(j)).1,
            forall |j: int| 0 <= j < CHUNK_SIZE ==>
                #[trigger] bitmap_at(bits, j) == (j < i && cache_set(policy, cached, j)),
        ] decreases [items.len() - i] {
            if i % 64 == 0 && driver.cancelled(i) {
                kernel_proof! {
                    assert(first_cancel(policy, i as int, items.len() as int));
                    assert(!first_cancel(policy, items.len() as int, items.len() as int));
                }
                return None;
            }
            let item = &items[i];
            if driver.eligible(item, i) && match &cached {
                Some(b) => bitmap_test(b, i),
                None => true,
            } {
                let decision = driver.score(item, i);
                if !matches!(decision, MatchDecision::Miss) {
                    order_ghost!(let before = bits);
                    bitmap_write(&mut bits, i, true);
                    kernel_proof! { bitmap_bit_update(before, bits, i, true); }
                }
                if let MatchDecision::Matched(points) = decision {
                    out.push(RankedItem { chunk, item: i as u32, points });
                }
            }
            kernel_proof! {
                reveal_with_fuel(scanned_ranks, 2);
                assert(out@ =~= old(out)@ + scanned_ranks(policy, cached, chunk, i as int + 1));
            }
            i += 1;
        });
        kernel_proof! { assert(first_cancel(policy, items.len() as int, items.len() as int)); }
        Some(bits)
    }
}

verified_kernel! {
    #[inline]
    fn ascii_pair(c: char, sensitive: bool) -> [pair: (u8, u8)]
    requires [(c as u32) < 128]
    ensures [pair == byte_pair(c, sensitive)] {
        let a = c as u8;
        (a, if sensitive { a } else { a.to_ascii_uppercase() })
    }
}

verified_kernel! {
    #[inline]
    fn ascii_tail(mut_rest: &[u8], tail: &[char], sensitive: bool,
                  find: impl Fn(u8, u8, &[u8]) -> Option<usize> + Copy) -> [passes: bool]
    requires [byte_search(find), forall |i: int| 0 <= i < tail.len() ==> ((#[trigger] tail@[i]) as u32) < 128]
    ensures [passes <==> byte_subseq(mut_rest@, pairs(tail@, sensitive), 0, mut_rest.len() as int)] {
        let mut rest = mut_rest;
        order_ghost!(let bytes = mut_rest@);
        order_ghost!(let needle = pairs(tail@, sensitive));
        order_ghost!(let mut lo = 0int);
        kernel_proof! {
            assert(needle.skip(0) =~= needle);
            assert(bytes.skip(0) =~= bytes);
            assert(bytes.len() == mut_rest.len());
        }
        verified_for!(c in tail.iter(), seen, invariant [
            byte_search(find), forall |i: int| 0 <= i < tail.len() ==> ((#[trigger] tail@[i]) as u32) < 128,
            bytes == mut_rest@, needle == pairs(tail@, sensitive),
            0 <= lo <= bytes.len() <= usize::MAX, rest@ == bytes.skip(lo),
            lo + rest.len() == bytes.len(),
            byte_subseq(bytes, needle, 0, bytes.len() as int) <==>
                byte_subseq(bytes, needle.skip(seen.index@), lo, bytes.len() as int),
        ] {
            let pair = ascii_pair(*c, sensitive);
            let local = find(pair.0, pair.1, rest);
            kernel_proof! {
                let i = seen.index@;
                let left = needle.skip(i);
                assert(first_byte(rest@, pair, 0, local));
                assert(local.is_some() ==> local.unwrap() < rest.len() && lo + local.unwrap() < bytes.len());
                let h = if local.is_some() { Some((lo + local.unwrap()) as usize) } else { None };
                assert(left[0] == pair);
                assert(rest@ =~= bytes.subrange(lo, bytes.len() as int));
                assert(bytes.take(bytes.len() as int) =~= bytes);
                slice_first_byte(bytes, pair, lo, bytes.len() as int, local, h);
                greedy_byte(bytes, left, lo, bytes.len() as int, h);
                assert(left.drop_first() =~= needle.skip(i + 1));
                if let Some(p) = local {
                    assert(h == Some((lo + p) as usize));
                    assert(h.unwrap() as int == lo + p);
                    assert(byte_subseq(bytes, needle, 0, bytes.len() as int) <==>
                        byte_subseq(bytes, needle.skip(i + 1), lo + p + 1, bytes.len() as int));
                }
            }
            let Some(next) = local else { return false; };
            rest = &rest[next + 1..];
            kernel_proof! {
                assert(rest@ =~= bytes.skip(lo + next + 1));
                lo = lo + next + 1;
            }
        });
        kernel_proof! {
            assert(needle.skip(needle.len() as int) =~= Seq::empty());
            subseq_empty(bytes, lo, bytes.len() as int);
        }
        true
    }
}

order_trait! {
    trait AsciiHits {
        spec [
            spec fn bytes(&self) -> Seq<u8>;
            spec fn pair(&self) -> (u8, u8);
            spec fn cursor(&self) -> int;
        ]

        fn next_hit(&mut self) -> [hit: Option<usize>]
        ensures [
            final(self).bytes() == old(self).bytes(), final(self).pair() == old(self).pair(),
            first_byte(old(self).bytes(), old(self).pair(), old(self).cursor(), hit),
            final(self).cursor() == next_cursor(old(self).bytes(), hit),
        ];
    }
}

verified_kernel! {
    #[inline]
    fn ascii_repeated_tail(tail: &[char], end: usize, hit: &mut Option<usize>, hits: &mut impl AsciiHits) -> [passes: bool]
    ghost [needle: Seq<(u8, u8)>, probe: int]
    requires [
        needle.len() == tail.len(),
        forall |i: int| 0 <= i < needle.len() ==> #[trigger] needle[i] == old(hits).pair(),
        old(hit).is_some(), old(hit).unwrap() < end <= old(hits).bytes().len(),
        first_byte(old(hits).bytes(), old(hits).pair(), probe, *old(hit)), probe <= end,
        old(hits).cursor() == next_cursor(old(hits).bytes(), *old(hit)),
    ]
    ensures [
        final(hits).bytes() == old(hits).bytes(), final(hits).pair() == old(hits).pair(),
        final(hits).cursor() == next_cursor(final(hits).bytes(), *final(hit)),
        exists |start: int| start <= end && #[trigger] first_byte(final(hits).bytes(), final(hits).pair(), start, *final(hit)),
        passes <==> byte_subseq(old(hits).bytes(), needle, old(hit).unwrap() as int + 1, end as int),
    ] {
        order_ghost!(let bytes = hits.bytes());
        order_ghost!(let pair = hits.pair());
        order_ghost!(let initial = hits.cursor());
        order_ghost!(let mut last_probe = probe);
        kernel_proof! { assert(needle.skip(0) =~= needle); }
        verified_for!(_c in tail.iter(), seen, invariant [
            bytes == old(hits).bytes(), pair == old(hits).pair(), initial == old(hit).unwrap() as int + 1,
            hits.bytes() == bytes, hits.pair() == pair, end <= bytes.len(),
            needle.len() == tail.len(), forall |i: int| 0 <= i < needle.len() ==> #[trigger] needle[i] == pair,
            hit.is_some(), hit.unwrap() < end,
            hits.cursor() == next_cursor(bytes, *hit),
            last_probe <= end, first_byte(bytes, pair, last_probe, *hit),
            byte_subseq(bytes, needle, initial, end as int) <==>
                byte_subseq(bytes, needle.skip(seen.index@), hits.cursor(), end as int),
        ] {
            kernel_proof! { last_probe = hits.cursor(); }
            *hit = hits.next_hit();
            kernel_proof! {
                let i = seen.index@;
                let left = needle.skip(i);
                assert(left[0] == pair);
                greedy_byte(bytes, left, last_probe, end as int, *hit);
                assert(left.drop_first() =~= needle.skip(i + 1));
            }
            if !matches!(*hit, Some(h) if h < end) {
                return false;
            }
        });
        kernel_proof! {
            assert(needle.skip(needle.len() as int) =~= Seq::empty());
            subseq_empty(bytes, hits.cursor(), end as int);
        }
        true
    }
}

verified_kernel! {
    #[inline]
    fn ascii_run(run: &AsciiBatchRun<'_>, query: &AsciiNeedle<'_>, hits: &mut impl AsciiHits,
                 find: impl Fn(u8, u8, &[u8]) -> Option<usize> + Copy, candidates: &mut ChunkBitmap) -> [unit: ()]
    requires [{
        let AsciiBatchRun { bytes, ends, base, first } = *run;
        let AsciiNeedle { head, tail, repeated, sensitive } = *query;
        valid_run(bytes@, ends@, base as int) && bytes.len() < usize::MAX && first as int + ends.len() <= CHUNK_SIZE &&
        (head as u32) < 128 && (forall |i: int| 0 <= i < tail.len() ==> ((#[trigger] tail@[i]) as u32) < 128) &&
        (repeated ==> forall |i: int| 0 <= i < tail.len() ==> #[trigger] tail@[i] == head) &&
        old(hits).bytes() == bytes@ && old(hits).pair() == byte_pair(head, sensitive) &&
        old(hits).cursor() == 0 && byte_search(find)
    },]
    ensures [{
        let AsciiBatchRun { bytes, ends, base, first } = *run;
        let AsciiNeedle { head, tail, sensitive, .. } = *query;
        forall |j: int| 0 <= j < CHUNK_SIZE ==> #[trigger] bitmap_at(*final(candidates), j) ==
            (bitmap_at(*old(candidates), j) && (first <= j < first as int + ends.len() ==>
                run_pass(bytes@, seq![byte_pair(head, sensitive)] + pairs(tail@, sensitive), ends@, base as int, j - first)))
    },] {
        let AsciiBatchRun { bytes, ends, base, first } = *run;
        let AsciiNeedle { head, tail, repeated, sensitive } = *query;
        // The head is consumed by the memchr iterator; only proofs need its value here.
        let _ = head;
        let mut hit = hits.next_hit();
        let mut start = 0usize;
        order_ghost!(let head_pair = byte_pair(head, sensitive));
        order_ghost!(let needle = seq![head_pair] + pairs(tail@, sensitive));
        order_ghost!(let mut probe = 0int);
        verified_for!((offset, &absolute) in ends.iter().enumerate(), seen, invariant [
            valid_run(bytes@, ends@, base as int), bytes.len() < usize::MAX,
            first as int + ends.len() <= CHUNK_SIZE,
            (head as u32) < 128, forall |i: int| 0 <= i < tail.len() ==> ((#[trigger] tail@[i]) as u32) < 128,
            repeated ==> forall |i: int| 0 <= i < tail.len() ==> #[trigger] tail@[i] == head,
            start as int == run_start(ends@, base as int, seen.index@),
            head_pair == byte_pair(head, sensitive), needle == seq![head_pair] + pairs(tail@, sensitive),
            hits.bytes() == bytes@, hits.pair() == head_pair, hits.cursor() == next_cursor(bytes@, hit),
            first_byte(bytes@, head_pair, probe, hit), 0 <= probe <= start, byte_search(find),
            forall |j: int| 0 <= j < CHUNK_SIZE ==> #[trigger] bitmap_at(*candidates, j) ==
                (bitmap_at(*old(candidates), j) && (first <= j < first as int + seen.index@ ==>
                    run_pass(bytes@, needle, ends@, base as int, j - first))),
        ] {
            let index = first + offset;
            let end = absolute as usize - base;
            kernel_proof! {
                assert(start <= end <= bytes.len());
            }
            kernel_while!([matches!(hit, Some(h) if h < start)] invariant [
                start <= bytes.len(), hits.bytes() == bytes@, hits.pair() == head_pair,
                hits.cursor() == next_cursor(bytes@, hit),
                first_byte(bytes@, head_pair, probe, hit), 0 <= probe <= start,
            ] decreases [start as int - probe] {
                kernel_proof! { probe = hits.cursor(); }
                hit = hits.next_hit();
            });
            order_ghost!(let head_hit = hit);
            kernel_proof! {
                assert(first_byte(bytes@, head_pair, start as int, hit));
                greedy_byte(bytes@, needle, start as int, end as int, hit);
                assert(needle.drop_first() =~= pairs(tail@, sensitive));
                probe = start as int;
            }
            let passes = if let Some(h) = hit {
                if h >= end {
                    false
                } else if repeated {
                    kernel_proof! {
                        assert forall |i: int| 0 <= i < tail.len() implies #[trigger] pairs(tail@, sensitive)[i] == head_pair by {
                            assert(tail@[i] == head);
                        }
                    }
                    order_ghost!(let tail_pairs = pairs(tail@, sensitive));
                    let ok = order_call!(ascii_repeated_tail(tail, end, &mut hit, hits), tail_pairs, probe);
                    kernel_proof! {
                        probe = choose |s: int| s <= end && #[trigger] first_byte(bytes@, head_pair, s, hit);
                        if probe < 0 {
                            assert(first_byte(bytes@, head_pair, 0, hit));
                            probe = 0;
                        }
                    }
                    ok
                } else {
                    let rest = &bytes[h + 1..end];
                    let ok = ascii_tail(rest, tail, sensitive, find);
                    kernel_proof! { subseq_in_slice(bytes@, pairs(tail@, sensitive), h as int + 1, end as int); }
                    ok
                }
            } else {
                false
            };
            kernel_proof! {
                assert(head_hit.is_some() || !passes);
                assert(passes == run_pass(bytes@, needle, ends@, base as int, seen.index@));
            }
            if !passes {
                order_ghost!(let before = *candidates);
                bitmap_write(candidates, index, false);
                kernel_proof! { bitmap_bit_update(before, *candidates, index, false); }
            }
            start = end + 1;
        });
    }
}

order_generic! {
    #[inline]
    fn scan_ticket<T>(chunks: &[T], ticket: usize) -> [work: Option<(&T, u32)>]
    requires []
    ensures [
        work.is_some() <==> ticket < chunks.len(),
        work.is_some() ==> *work.unwrap().0 == chunks@[ticket as int] && work.unwrap().1 == (#[verifier::truncate] (ticket as u32)),
        work.is_some() && ticket <= u32::MAX ==> work.unwrap().1 as int == ticket,
    ] {
        Some((chunks.get(ticket)?, ticket as u32))
    }
}

verified_kernel! {
    #[inline]
    fn find_ranked(count: usize, index: i32, get: impl Fn(usize) -> i32) -> [position: Option<usize>]
    ghost [indices: Seq<i32>]
    requires [
        indices.len() == count,
        forall |i: usize| i < count ==> get.requires((i,)),
        forall |i: usize, v: i32| i < count && #[trigger] get.ensures((i,), v) ==> v == indices[i as int],
    ]
    ensures [
        position.is_none() <==> forall |i: int| 0 <= i < count ==> #[trigger] indices[i] != index,
        position.is_some() ==> position.unwrap() < count && indices[position.unwrap() as int] == index &&
            forall |i: int| 0 <= i < position.unwrap() ==> #[trigger] indices[i] != index,
    ] {
        let mut i = 0;
        kernel_while!([i < count] invariant [
            i <= count, indices.len() == count,
            forall |k: usize| k < count ==> get.requires((k,)),
            forall |k: usize, v: i32| k < count && #[trigger] get.ensures((k,), v) ==> v == indices[k as int],
            forall |k: int| 0 <= k < i ==> #[trigger] indices[k] != index,
        ] decreases [count - i] {
            if get(i) == index { return Some(i); }
            i += 1;
        });
        None
    }
}

verified_kernel! {
    #[inline]
    fn bounds_collect(offsets: &[[i32; 2]]) -> [bounds: Bounds]
    requires []
    ensures [bounds_summary(offsets@, bounds)] {
        let mut bounds = Bounds { valid: false, min_begin: 0, min_end: 0, max_end: 0 };
        verified_for!(offset in offsets.iter(), seen, invariant [
            bounds_summary(offsets@.take(seen.index@), bounds),
        ] {
            order_ghost!(let old = bounds);
            bounds_add(&mut bounds, *offset);
            kernel_proof! {
                let prefix = offsets@.take(seen.index@);
                assert(prefix.push(*offset) =~= offsets@.take(seen.index@ + 1));
                extend_bounds(prefix, *offset, old, bounds);
            }
        });
        kernel_proof! { assert(offsets@.take(offsets.len() as int) =~= offsets@); }
        bounds
    }
}

verified_kernel! {
    #[inline]
    fn pattern_criteria(criteria: &[Criterion]) -> [flags: (bool, bool)]
    requires []
    ensures [criteria_flags(criteria@, 1, flags.0, flags.1)] {
        let mut forward = true;
        let mut with_pos = false;
        let mut i = criteria.len();
        kernel_while!([i > 1] invariant [
            i <= criteria.len(),
            i == 0 ==> criteria.len() == 0 && forward && !with_pos,
            criteria_flags(criteria@, i as int, forward, with_pos),
        ] decreases [i] {
            i -= 1;
            order_ghost!(let before = (forward, with_pos));
            match criteria[i] {
                Criterion::Chunk => with_pos = true,
                Criterion::End => forward = false,
                Criterion::Begin => forward = true,
                Criterion::Pathname => { with_pos = true; forward = false; }
                _ => (),
            }
            kernel_proof! { flags_step(criteria@, i as int, before, (forward, with_pos)); }
        });
        (forward, with_pos)
    }
}
