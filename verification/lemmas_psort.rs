macro_rules! order_imports {
    ($($item:item)*) => { $($item)* };
}
macro_rules! order_ghost {
    (let $($decl:tt)*) => {
        vstd::prelude::proof_decl! { let ghost $($decl)*; }
    };
}

macro_rules! order_trait {
    (trait $name:ident $(<$type_arg:ident>)? { spec [$($spec:tt)*] $(fn $method:ident($($args:tt)*) -> [$out:ident: $ret:ty]
        $(requires [$($pre:tt)*])? ensures [$($post:tt)*];)* }) => {
        vstd::prelude::verus! {
            pub(crate) trait $name $(<$type_arg>)? {
                $($spec)*
                $(fn $method($($args)*) -> ($out: $ret) $(requires $($pre)*)? ensures $($post)*;)*
            }
        }
    };
}
macro_rules! order_generic {
    ($(#[$attr:meta])* fn $name:ident<$($tyvar:ident),+ $(; $($gvar:ident),+)?>($($arg:ident: $ty:ty),*) -> [$out:ident: $ret:ty]
        $(ghost [$($ghost:ident: $gty:ty),+])? requires [$($pre:tt)*] ensures [$($post:tt)*] $body:block) => {
        vstd::prelude::verus! {
            $(#[$attr])*
            pub(crate) fn $name<$($tyvar),+ $(, $($gvar),+)?>($($arg: $ty,)* $($(Ghost($ghost): Ghost<$gty>),+)?) -> ($out: $ret)
                requires $($pre)*
                ensures $($post)*
            $body
        }
    };
}
macro_rules! order_call {
    ($name:ident($($arg:expr),*), $($ghost:expr),+) => {
        vstd::prelude::verus_exec_expr! { $name($($arg,)* $(Ghost($ghost)),+) }
    };
}
macro_rules! order_structs {
    ($($item:item)*) => { vstd::prelude::verus! { $($item)* } };
}
macro_rules! order_uses {
    ($($name:ident),+) => { use crate::engine::{$($name),+}; };
}

use crate::lemmas_core::{radix_digit, radix_position, radix_position_order};
use crate::result::RankedItem;
use vstd::{multiset::Multiset, prelude::*};

verus! {

pub(crate) open spec fn sat_point(value: int) -> int {
    vstd::math::min(u16::MAX as int, vstd::math::max(0, value))
}

#[verifier::prophetic]
pub(crate) open spec fn text_access(get: impl Fn(usize) -> char, text: Seq<char>) -> bool {
    (forall |i: usize| i < text.len() ==> get.requires((i,))) &&
    (forall |i: usize, c: char| i < text.len() && #[trigger] get.ensures((i,), c) ==> c == text[i as int])
}

pub(crate) open spec fn white(c: char) -> bool {
    vstd::std_specs::char::is_white_space(c)
}

pub(crate) open spec fn separator(c: char) -> bool {
    c == '/' || c == '\\'
}

pub(crate) open spec fn white_prefix(text: Seq<char>, begin: usize, stop: int) -> bool {
    0 <= stop <= vstd::math::max(0, text.len() as int - 1) &&
    (stop + 1 < text.len() ==> stop == begin || !white(text[stop])) &&
    (forall |i: int| 0 <= i < stop ==> i != begin && white(#[trigger] text[i]))
}

pub(crate) open spec fn last_separator(text: Seq<char>, last: int) -> bool {
    -1 <= last < text.len() && (last >= 0 ==> separator(text[last])) &&
    (forall |i: int| last < i < text.len() ==> !separator(#[trigger] text[i]))
}

pub(crate) open spec fn chunk_edges(text: Seq<char>, begin: usize, end: usize, left: int, right: int) -> bool {
    0 <= left <= begin && (left > 0 ==> white(text[left - 1])) &&
    end <= right <= vstd::math::max(end as int, text.len() as int) &&
    (right < text.len() ==> white(text[right])) &&
    (forall |i: int| left <= i < begin ==> !white(#[trigger] text[i])) &&
    (forall |i: int| end <= i < right ==> !white(#[trigger] text[i]))
}

pub(crate) open spec fn point_for(bounds: crate::order::Bounds, c: crate::order::Criterion,
                                 text: Seq<char>, trimmed: u16, score: i32, point: u16) -> bool {
    use crate::order::Criterion::*;
    let cap = u16::MAX as int;
    match c {
        Score => point as int == cap - sat_point(score as int),
        Length => point == trimmed,
        _ if !bounds.valid => point == u16::MAX,
        Chunk => exists |left: int, right: int| #[trigger] chunk_edges(text, bounds.min_begin, bounds.max_end, left, right)
            && point as int == sat_point(right as i64 as int - left),
        Pathname => exists |last: int| #[trigger] last_separator(text, last) &&
            point as int == if last <= bounds.min_begin { sat_point(bounds.min_begin as int - last) } else { cap },
        Begin | End => exists |stop: int| #[trigger] white_prefix(text, bounds.min_begin, stop) &&
            point as int == if c == Begin { sat_point(bounds.min_end as int - stop) }
            else if bounds.max_end as i64 <= stop { cap }
            else { sat_point(cap - ((bounds.max_end as i64 as int - stop) * cap) / (trimmed as int + 1)) },
    }
}

pub(crate) open spec fn rank_key(r: RankedItem) -> u64 {
    let p = r.points;
    (p@[0] as u64 + 0x1_0000u64 * p@[1] as u64 + 0x1_0000_0000u64 * p@[2] as u64
        + 0x1_0000_0000_0000u64 * p@[3] as u64) as u64
}

pub(crate) open spec fn rank_lt(a: RankedItem, b: RankedItem, tac: bool) -> bool {
    let x = if tac { b } else { a };
    let y = if tac { a } else { b };
    rank_key(a) < rank_key(b) || rank_key(a) == rank_key(b) &&
        (x.chunk < y.chunk || x.chunk == y.chunk && x.item < y.item)
}

pub(crate) proof fn rank_total(a: RankedItem, b: RankedItem, c: RankedItem, tac: bool)
    ensures
        !rank_lt(a, a, tac),
        rank_lt(a, b, tac) ==> !rank_lt(b, a, tac),
        rank_lt(a, b, tac) && rank_lt(b, c, tac) ==> rank_lt(a, c, tac),
        !rank_lt(a, b, tac) && !rank_lt(b, a, tac) <==> a == b,
{
    if !rank_lt(a, b, tac) && !rank_lt(b, a, tac) {
        let x = a.points;
        let y = b.points;
        let (a0, a1, a2, a3) = (x@[0], x@[1], x@[2], x@[3]);
        let (b0, b1, b2, b3) = (y@[0], y@[1], y@[2], y@[3]);
        assert(rank_key(a) == rank_key(b));
        assert(a0 == b0 && a1 == b1 && a2 == b2 && a3 == b3) by (bit_vector)
            requires (a0 as u64 + 0x1_0000u64 * a1 as u64 + 0x1_0000_0000u64 * a2 as u64
                + 0x1_0000_0000_0000u64 * a3 as u64) as u64 ==
                (b0 as u64 + 0x1_0000u64 * b1 as u64 + 0x1_0000_0000u64 * b2 as u64
                + 0x1_0000_0000_0000u64 * b3 as u64) as u64;
        assert(x@ =~= y@);
        assert(x =~= y);
    }
}

pub(crate) proof fn or_trace(items: Seq<RankedItem>, trace: Seq<u64>, n: int)
    requires trace.len() == items.len() + 1, 0 <= n <= items.len(),
        trace[0] == 0,
        forall |j: int| 0 <= j < items.len() ==> trace[j + 1] == #[trigger] trace[j] | rank_key(items[j]),
    ensures
        forall |i: int, s: u32| 0 <= i < n && s < 64 && (trace[n] >> s) as u8 == 0 ==>
            #[trigger] radix_digit(items[i], s) == 0,
        forall |s: u32| s < 64 ==> #[trigger] crate::lemmas_core::word_bit(trace[n], s) ==
            (exists |i: int| 0 <= i < n && #[trigger] crate::lemmas_core::word_bit(rank_key(items[i]), s)),
    decreases n,
{
    if n > 0 {
        or_trace(items, trace, n - 1);
        let old = trace[n - 1];
        let new = trace[n];
        let key = rank_key(items[n - 1]);
        assert(new == old | key);
        assert forall |i: int, s: u32| 0 <= i < n && s < 64 && (new >> s) as u8 == 0 implies
            #[trigger] radix_digit(items[i], s) == 0 by {
            assert(new == old | key);
            assert((new >> s) as u8 == 0 ==> (old >> s) as u8 == 0 && (key >> s) as u8 == 0) by (bit_vector)
                requires new == old | key;
            if i < n - 1 { assert(radix_digit(items[i], s) == 0); }
        }
        assert forall |s: u32| s < 64 implies #[trigger] crate::lemmas_core::word_bit(new, s) ==
            (exists |i: int| 0 <= i < n && #[trigger] crate::lemmas_core::word_bit(rank_key(items[i]), s)) by {
            use crate::lemmas_core::word_bit;
            assert(word_bit(new, s) == (word_bit(old, s) || word_bit(key, s))) by (bit_vector)
                requires new == old | key;
            if word_bit(key, s) {
                assert(word_bit(rank_key(items[n - 1]), s));
            } else if !word_bit(old, s) {
                assert forall |i: int| 0 <= i < n implies !#[trigger] word_bit(rank_key(items[i]), s) by {
                    if i < n - 1 { assert(!word_bit(rank_key(items[i]), s)); }
                }
            }
        }
    } else {
        assert forall |s: u32| s < 64 implies !#[trigger] crate::lemmas_core::word_bit(trace[n], s) by {
            assert(!crate::lemmas_core::word_bit(0, s)) by (bit_vector);
        }
    }
}

pub(crate) open spec fn low_key(k: u64, bits: u32) -> u64 {
    if bits == 0 { 0 } else if bits >= 64 { k } else { k & (u64::MAX >> ((64 - bits) as u32)) }
}

// A witness over occurrences, not merely over values (duplicate ranks are allowed).
pub(crate) open spec fn placement<T>(a: Seq<T>, b: Seq<T>, p: spec_fn(int) -> int) -> bool {
    a.len() == b.len() &&
    (forall |i: int| 0 <= i < a.len() ==> 0 <= #[trigger] p(i) < b.len() && b[p(i)] == a[i]) &&
    (forall |i: int, j: int| 0 <= i < j < a.len() ==> #[trigger] p(i) != #[trigger] p(j))
}

pub(crate) open spec fn occurrence_order(a: Seq<RankedItem>, p: spec_fn(int) -> int, bits: u32, tac: bool) -> bool {
    forall |i: int, j: int| 0 <= i < a.len() && 0 <= j < a.len() && (
        low_key(rank_key(a[i]), bits) < low_key(rank_key(a[j]), bits) ||
        low_key(rank_key(a[i]), bits) == low_key(rank_key(a[j]), bits) &&
            (if tac { i > j } else { i < j })
    ) ==> #[trigger] p(i) < #[trigger] p(j)
}

pub(crate) open spec fn sorted_keys(a: Seq<RankedItem>) -> bool {
    forall |i: int, j: int| 0 <= i < j < a.len() ==> rank_key(#[trigger] a[i]) <= rank_key(#[trigger] a[j])
}

pub(crate) proof fn append_digit(x: u64, y: u64, shift: u32)
    requires shift < 64, shift % 8 == 0,
    ensures {
        let d = (x >> shift) as u8;
        let e = (y >> shift) as u8;
        let n = (shift + 8) as u32;
        (low_key(x, n) < low_key(y, n)) <==> (d < e || d == e && low_key(x, shift) < low_key(y, shift))
    }, {
        let n = (shift + 8) as u32;
        assert(shift == 0 || shift == 8 || shift == 16 || shift == 24 || shift == 32 || shift == 40 || shift == 48 || shift == 56);
        assert((low_key(x, n) < low_key(y, n)) <==>
            (((x >> shift) as u8) < (y >> shift) as u8 || (x >> shift) as u8 == (y >> shift) as u8 && low_key(x, shift) < low_key(y, shift))) by (bit_vector)
            requires n == (shift + 8) as u32, shift == 0 || shift == 8 || shift == 16 || shift == 24 || shift == 32 || shift == 40 || shift == 48 || shift == 56;
}

pub(crate) open spec fn composed(p: spec_fn(int) -> int, q: spec_fn(int) -> int) -> spec_fn(int) -> int {
    |i: int| q(p(i))
}

pub(crate) open spec fn pass_map(b: Seq<RankedItem>, shift: u32, written: bool) -> spec_fn(int) -> int {
    |i: int| if written { radix_position(b, shift, i) } else { i }
}

pub(crate) proof fn compose<T>(a: Seq<T>, b: Seq<T>, c: Seq<T>, p: spec_fn(int) -> int, q: spec_fn(int) -> int)
    requires placement(a, b, p), placement(b, c, q),
    ensures placement(a, c, composed(p, q)),
{
    assert forall |i: int| 0 <= i < a.len() implies 0 <= q(p(i)) < c.len() && c[q(p(i))] == a[i] by {
        assert(b[p(i)] == a[i]);
    }
    assert forall |i: int, j: int| 0 <= i < j < a.len() implies #[trigger] q(p(i)) != #[trigger] q(p(j)) by {
        assert(p(i) != p(j));
        assert(0 <= p(i) < b.len() && 0 <= p(j) < b.len());
        if p(i) < p(j) { assert(q(p(i)) != q(p(j))); }
        else { assert(q(p(j)) != q(p(i))); }
    }
}

pub(crate) proof fn extend_order(a: Seq<RankedItem>, b: Seq<RankedItem>, c: Seq<RankedItem>,
                           p: spec_fn(int) -> int, written: bool, shift: u32)
    requires shift < 64, shift % 8 == 0,
        placement(a, b, p), occurrence_order(a, p, shift, false),
        written ==> c.len() == b.len() && forall |i: int| 0 <= i < b.len() ==>
            0 <= #[trigger] radix_position(b, shift, i) < c.len() && c[radix_position(b, shift, i)] == b[i],
        !written ==> c == b && forall |i: int| 0 <= i < b.len() ==>
            #[trigger] radix_digit(b[i], shift) == radix_digit(b[0], shift),
    ensures
        placement(a, c, composed(p, pass_map(b, shift, written))),
        occurrence_order(a, composed(p, pass_map(b, shift, written)), (shift + 8) as u32, false),
{
    let q = pass_map(b, shift, written);
    assert forall |i: int, j: int| 0 <= i < b.len() && 0 <= j < b.len() && (
        radix_digit(b[i], shift) < radix_digit(b[j], shift) ||
        radix_digit(b[i], shift) == radix_digit(b[j], shift) && i < j
    ) implies #[trigger] q(i) < #[trigger] q(j) by {
        if written { radix_position_order(b, shift, i, j); }
    }
    assert forall |i: int, j: int| 0 <= i < j < b.len() implies #[trigger] q(i) != #[trigger] q(j) by {
        if radix_digit(b[i], shift) <= radix_digit(b[j], shift) { assert(q(i) < q(j)); }
        else { assert(q(j) < q(i)); }
    }
    assert(placement(b, c, q));
    compose(a, b, c, p, q);
    let n = (shift + 8) as u32;
    let r = composed(p, q);
    assert forall |i: int, j: int| 0 <= i < a.len() && 0 <= j < a.len() && (
        low_key(rank_key(a[i]), n) < low_key(rank_key(a[j]), n) ||
        low_key(rank_key(a[i]), n) == low_key(rank_key(a[j]), n) && i < j
    ) implies #[trigger] r(i) < #[trigger] r(j) by {
        let x = rank_key(a[i]);
        let y = rank_key(a[j]);
        append_digit(x, y, shift);
        append_digit(y, x, shift);
        assert(b[p(i)] == a[i] && b[p(j)] == a[j]);
        assert(radix_digit(b[p(i)], shift) == (x >> shift) as u8);
        assert(radix_digit(b[p(j)], shift) == (y >> shift) as u8);
        if (x >> shift) as u8 == (y >> shift) as u8 { assert(p(i) < p(j)); }
    }
}

pub(crate) proof fn placed_input<T>(a: Seq<T>, b: Seq<T>, p: spec_fn(int) -> int, j: int) -> (i: int)
    requires placement(a, b, p), 0 <= j < b.len(),
    ensures 0 <= i < a.len(), p(i) == j, a[i] == b[j],
{
    use vstd::set_lib::{lemma_int_range, lemma_map_size, lemma_subset_equality, set_int_range};
    let n = a.len() as int;
    let slots = set_int_range(0, n);
    let image = slots.map(p);
    lemma_int_range(0, n);
    assert forall |i: int, k: int| slots.contains(i) && slots.contains(k) && p(i) == p(k) implies i == k by {
        if i < k { assert(p(i) != p(k)); }
        if k < i { assert(p(k) != p(i)); }
    }
    assert(slots.injective_on(p));
    lemma_map_size(slots, image, p);
    assert forall |k: int| image.contains(k) implies slots.contains(k) by {
        slots.lemma_map_contains(p, k);
        let i = choose |i: int| slots.contains(i) && p(i) == k;
        assert(0 <= p(i) < n);
    }
    assert(image.subset_of(slots));
    lemma_subset_equality(image, slots);
    slots.lemma_map_contains(p, j);
    choose |i: int| slots.contains(i) && p(i) == j
}

pub(crate) proof fn placed_multiset<T>(a: Seq<T>, b: Seq<T>, p: spec_fn(int) -> int)
    requires placement(a, b, p),
    ensures a.to_multiset() == b.to_multiset(),
    decreases a.len(),
{
    broadcast use vstd::seq_lib::group_to_multiset_ensures;
    broadcast use vstd::multiset::group_multiset_axioms;
    if a.len() == 0 {
        assert(a =~= b);
    } else {
        let last = a.len() as int - 1;
        let r = p(last);
        assert(0 <= r < b.len() && b[r] == a[last]);
        let aa = a.drop_last();
        let bb = b.remove(r);
        let q = |i: int| if p(i) < r { p(i) } else { p(i) - 1 };
        b.remove_ensures(r);
        assert forall |i: int| 0 <= i < aa.len() implies 0 <= #[trigger] q(i) < bb.len() && bb[q(i)] == aa[i] by {
            assert(p(i) != p(last));
            assert(b[p(i)] == a[i]);
        }
        assert forall |i: int, j: int| 0 <= i < j < aa.len() implies #[trigger] q(i) != #[trigger] q(j) by {
            assert(p(i) != p(j) && p(i) != p(last) && p(j) != p(last));
        }
        placed_multiset(aa, bb, q);
        assert(a =~= aa.push(a[last]));
        assert(bb.to_multiset() == b.to_multiset().remove(b[r]));
        assert(b.to_multiset().count(b[r]) > 0) by { assert(b.contains(b[r])); }
        assert(a.to_multiset() =~= b.to_multiset());
    }
}

pub(crate) proof fn placed_sorted(a: Seq<RankedItem>, b: Seq<RankedItem>, p: spec_fn(int) -> int, tac: bool)
    requires placement(a, b, p), occurrence_order(a, p, 64, tac),
    ensures sorted_keys(b),
{
    assert forall |i: int, j: int| 0 <= i < j < b.len() implies
        rank_key(#[trigger] b[i]) <= rank_key(#[trigger] b[j]) by {
        let x = placed_input(a, b, p, i);
        let y = placed_input(a, b, p, j);
        if rank_key(b[j]) < rank_key(b[i]) { assert(p(y) < p(x)); }
    }
}

pub(crate) open spec fn mirror(first: int, end: int) -> spec_fn(int) -> int {
    |i: int| if first <= i < end { first + end - 1 - i } else { i }
}

pub(crate) open spec fn reversal_progress(s: Seq<RankedItem>, p: spec_fn(int) -> int, first: int) -> bool {
    (forall |i: int| 0 <= i < s.len() ==> (i < first ==> 0 <= #[trigger] p(i) < first)
        && (i >= first ==> p(i) == i)) &&
    (forall |i: int, j: int| 0 <= i < j < s.len() ==> {
        let a = rank_key(s[i]);
        let b = rank_key(s[j]);
        let x = #[trigger] p(i);
        let y = #[trigger] p(j);
        if a == b && j < first { y < x } else { x < y }
    })
}

pub(crate) proof fn mirror_placement<T>(done: Seq<T>, group: Seq<T>, remaining: Seq<T>)
    ensures placement((done + group) + remaining, (done + group.reverse()) + remaining,
                      mirror(done.len() as int, done.len() as int + group.len())),
{
    let first = done.len() as int;
    let end = first + group.len();
    let before = (done + group) + remaining;
    let after = (done + group.reverse()) + remaining;
    let q = mirror(first, end);
    assert forall |i: int| 0 <= i < before.len() implies 0 <= #[trigger] q(i) < after.len() && after[q(i)] == before[i] by {
        if first <= i < end { assert(group.reverse()[q(i) - first] == group[i - first]); }
    }
    assert forall |i: int, j: int| 0 <= i < j < before.len() implies #[trigger] q(i) != #[trigger] q(j) by {}
}

pub(crate) proof fn reverse_group(a: Seq<RankedItem>, b: Seq<RankedItem>, c: Seq<RankedItem>,
                                  p: spec_fn(int) -> int, first: int, end: int)
    requires
        sorted_keys(a), 0 <= first < end <= a.len(), placement(a, b, p), reversal_progress(a, p, first),
        first == 0 || rank_key(a[first - 1]) < rank_key(a[first]),
        end == a.len() || rank_key(a[first]) < rank_key(a[end]),
        forall |i: int| first <= i < end ==> rank_key(#[trigger] a[i]) == rank_key(a[first]),
        placement(b, c, mirror(first, end)),
    ensures placement(a, c, composed(p, mirror(first, end))),
        reversal_progress(a, composed(p, mirror(first, end)), end),
{
    let q = mirror(first, end);
    let r = composed(p, q);
    compose(a, b, c, p, q);
    assert forall |i: int| 0 <= i < a.len() implies (i < end ==> 0 <= #[trigger] r(i) < end)
        && (i >= end ==> r(i) == i) by {
        assert(if i < first { 0 <= p(i) < first } else { p(i) == i });
    }
    assert forall |i: int, j: int| 0 <= i < j < a.len() implies {
        let x = #[trigger] r(i);
        let y = #[trigger] r(j);
        if rank_key(a[i]) == rank_key(a[j]) && j < end { y < x } else { x < y }
    } by {
        assert(if i < first { 0 <= p(i) < first } else { p(i) == i });
        assert(if j < first { 0 <= p(j) < first } else { p(j) == j });
        if i < first && first <= j {
            assert(rank_key(a[i]) <= rank_key(a[first - 1]));
            assert(rank_key(a[first]) <= rank_key(a[j]));
        }
        if first <= i < j < end {
            assert(rank_key(a[i]) == rank_key(a[first]) == rank_key(a[j]));
        }
    }
}

pub(crate) proof fn reversed_order(s: Seq<RankedItem>, p: spec_fn(int) -> int)
    requires sorted_keys(s), reversal_progress(s, p, s.len() as int),
    ensures occurrence_order(s, p, 64, true),
{
    assert forall |i: int, j: int| 0 <= i < s.len() && 0 <= j < s.len() && (rank_key(s[i]) < rank_key(s[j]) ||
        rank_key(s[i]) == rank_key(s[j]) && i > j) implies #[trigger] p(i) < #[trigger] p(j) by {
        if i < j { assert(p(i) < p(j)); }
        else { assert(p(i) < p(j)); }
    }
}

pub(crate) proof fn compose_tac(a: Seq<RankedItem>, b: Seq<RankedItem>, c: Seq<RankedItem>,
                                 p: spec_fn(int) -> int, q: spec_fn(int) -> int)
    requires placement(a, b, p), occurrence_order(a, p, 64, false),
             placement(b, c, q), occurrence_order(b, q, 64, true),
    ensures placement(a, c, composed(p, q)), occurrence_order(a, composed(p, q), 64, true),
{
    compose(a, b, c, p, q);
    let r = composed(p, q);
    assert forall |i: int, j: int| 0 <= i < a.len() && 0 <= j < a.len() && (rank_key(a[i]) < rank_key(a[j]) ||
        rank_key(a[i]) == rank_key(a[j]) && i > j) implies #[trigger] r(i) < #[trigger] r(j) by {
        assert(0 <= p(i) < b.len() && b[p(i)] == a[i]);
        assert(0 <= p(j) < b.len() && b[p(j)] == a[j]);
        if rank_key(a[i]) == rank_key(a[j]) { assert(p(j) < p(i)); }
    }
}

pub(crate) open spec fn oriented_index(i: int, count: int, tac: bool) -> int {
    if tac { count - 1 - i } else { i }
}

pub(crate) open spec fn distance32(min: i32, max: i32) -> int {
    if max >= min { max as int - min } else { max as int - min + 0x1_0000_0000int }
}

pub(crate) proof fn wrapping_distance(min: i32, max: i32, raw: i64, diff: u32)
    requires raw as int == max as int - min, diff == #[verifier::truncate] (raw as u32),
    ensures diff as int == distance32(min, max),
{
    if raw < 0 {
        let adjusted = (raw + 0x1_0000_0000i64) as i64;
        assert(raw as u32 == adjusted as u32) by (bit_vector)
            requires adjusted == (raw + 0x1_0000_0000i64) as i64;
    }
}

pub(crate) proof fn pass_order_distance(min: i32, max: i32, start: i32, count: usize, tac: bool)
    requires count != 0, count as int == distance32(min, max),
        start == if tac { max.wrapping_sub(1) } else { min },
    ensures count as int == distance32(min, max),
        tac ==> distance32(min, start) == count as int - 1,
{
    if tac && max == i32::MIN {
        assert(start == i32::MAX);
    }
}

pub(crate) open spec fn cache_value<const N: usize>(entries: Map<Seq<u8>, [u64; N]>, key: Seq<u8>) -> Option<[u64; N]> {
    if entries.contains_key(key) { Some(entries[key]) } else { None }
}

pub(crate) open spec fn cache_candidate<const N: usize>(entries: Map<Seq<u8>, [u64; N]>, key: Seq<u8>, i: int) -> Option<[u64; N]> {
    let prefix = cache_value(entries, key.take(key.len() as int - i));
    if prefix.is_some() { prefix } else { cache_value(entries, key.skip(i)) }
}

pub(crate) open spec fn records<C, T>(chunks: Seq<C>, view: spec_fn(C) -> Seq<T>) -> Seq<T> {
    chunks.map_values(view).flatten()
}

pub(crate) proof fn records_head<C, T>(chunks: Seq<C>, view: spec_fn(C) -> Seq<T>)
    requires chunks.len() > 0,
    ensures records(chunks, view) == view(chunks[0]) + records(chunks.drop_first(), view),
{
    let segs = chunks.map_values(view);
    assert(segs.drop_first() =~= chunks.drop_first().map_values(view));
}

pub(crate) proof fn records_append<C, T>(chunks: Seq<C>, next: C, view: spec_fn(C) -> Seq<T>)
    ensures records(chunks.push(next), view) == records(chunks, view) + view(next),
{
    assert(chunks.push(next).map_values(view) =~= chunks.map_values(view).push(view(next)));
    chunks.map_values(view).lemma_flatten_push(view(next));
}

pub(crate) proof fn records_empty<C, T>(chunks: Seq<C>, view: spec_fn(C) -> Seq<T>)
    requires chunks.len() == 0,
    ensures records(chunks, view) == Seq::<T>::empty(),
{}

pub(crate) open spec fn dropping<T>(values: Seq<T>, count: int) -> Seq<T> {
    values.skip(vstd::math::min(count, values.len() as int))
}

#[verifier::prophetic]
pub(crate) open spec fn chunk_lengths<C, T>(length: impl Fn(&C) -> usize, view: spec_fn(C) -> Seq<T>) -> bool {
    (forall |c: &C| length.requires((c,))) &&
    (forall |c: &C, n: usize| #[trigger] length.ensures((c,), n) ==> n == view(*c).len())
}

pub(crate) proof fn dropping_concat<T>(a: Seq<T>, b: Seq<T>, n: int)
    requires n >= 0,
    ensures n >= a.len() ==> dropping(a + b, n) == dropping(b, n - a.len()),
        n < a.len() ==> dropping(a + b, n) == a.skip(n) + b,
{
    if n >= a.len() { assert(dropping(a + b, n) =~= dropping(b, n - a.len())); }
    else { assert(dropping(a + b, n) =~= a.skip(n) + b); }
}

pub(crate) proof fn trim_reconstruct<T>(chunks: Seq<T>, filling: Seq<T>, kept: Seq<T>, n: int, drain: int)
    requires
        0 <= n <= chunks.len() as int + filling.len(),
        drain == vstd::math::max(0, n - chunks.len()),
        kept == dropping(chunks, n),
    ensures 0 <= drain <= filling.len(),
        kept + filling.skip(drain) == (chunks + filling).skip(n),
{
    dropping_concat(chunks, filling, n);
    if n >= chunks.len() {
        assert(kept =~= Seq::empty());
        assert(dropping(filling, drain) =~= filling.skip(drain));
    } else {
        assert(filling.skip(0) =~= filling);
        assert(kept =~= chunks.skip(n));
    }
}

/// A completed, uncancelled fetch-add schedule starts at zero, reaches the
/// first out-of-range ticket, and does not wrap. In modification order its
/// successful in-range tickets then identify each chunk exactly once.
pub(crate) proof fn scan_coverage(total: usize, workers: usize, issued: Seq<usize>)
    requires
        0 < workers <= total, total as int + workers <= usize::MAX,
        total < issued.len() <= total as int + workers,
        forall |i: int| 0 <= i < issued.len() ==> #[trigger] issued[i] == i,
    ensures
        forall |chunk: int| 0 <= chunk < total ==> (#[trigger] issued[chunk]) == chunk,
        forall |i: int, j: int| 0 <= i < j < issued.len() ==> #[trigger] issued[i] != #[trigger] issued[j],
        forall |i: int| total <= i < issued.len() ==> #[trigger] issued[i] >= total,
{}

pub(crate) open spec fn taking<T>(values: Seq<T>, count: int) -> Seq<T> {
    values.take(vstd::math::min(count, values.len() as int))
}

pub(crate) proof fn taking_concat<T>(a: Seq<T>, b: Seq<T>, n: int, f: spec_fn(T) -> T)
    requires n >= 0,
    ensures taking(a + b, n).map_values(f) == taking(a, n).map_values(f) +
        taking(b, vstd::math::max(0, n - a.len())).map_values(f),
{
    assert(taking(a + b, n).map_values(f) =~= taking(a, n).map_values(f) +
        taking(b, vstd::math::max(0, n - a.len())).map_values(f));
}

pub(crate) open spec fn priority_le(a: crate::order::Priority, b: crate::order::Priority) -> bool {
    a.0 < b.0 || a.0 == b.0 && (a.1 < b.1 || a.1 == b.1 && a.2 <= b.2)
}

pub assume_specification<T, A: std::alloc::Allocator>[ std::vec::IntoIter::<T, A>::as_slice ](iter: &std::vec::IntoIter<T, A>) -> (rest: &[T])
    ensures rest@ == vstd::std_specs::iter::IteratorSpec::remaining(iter),
;

pub(crate) open spec fn entry(key: spec_fn(RankedItem) -> (u64, i32), rank: RankedItem, list: usize) -> crate::order::Priority {
    let k = key(rank);
    (k.0, k.1, list)
}

pub(crate) open spec fn rank_le(key: spec_fn(RankedItem) -> (u64, i32), a: RankedItem, b: RankedItem) -> bool {
    priority_le(entry(key, a, 0), entry(key, b, 0))
}

pub(crate) open spec fn head_count(lists: Seq<Seq<RankedItem>>, key: spec_fn(RankedItem) -> (u64, i32),
                                  p: crate::order::Priority) -> nat {
    let l = p.2 as int;
    if l < lists.len() && lists[l].len() > 0 && p == entry(key, lists[l][0], p.2) { 1 } else { 0 }
}

pub(crate) open spec fn frontier(lists: Seq<Seq<RankedItem>>, key: spec_fn(RankedItem) -> (u64, i32),
                                heap: Multiset<crate::order::Priority>) -> bool {
    forall |p: crate::order::Priority| #[trigger] heap.count(p) == head_count(lists, key, p)
}

pub(crate) open spec fn merge_ordered(s: Seq<RankedItem>, key: spec_fn(RankedItem) -> (u64, i32)) -> bool {
    forall |i: int, j: int| 0 <= i < j < s.len() ==> rank_le(key, #[trigger] s[i], #[trigger] s[j])
}

pub(crate) open spec fn merge_prefix(done: Seq<RankedItem>, lists: Seq<Seq<RankedItem>>,
                                     key: spec_fn(RankedItem) -> (u64, i32)) -> bool {
    merge_ordered(done, key) &&
    (forall |l: int| 0 <= l < lists.len() ==> merge_ordered(#[trigger] lists[l], key)) &&
    (forall |l: int, i: int, j: int| 0 <= l < lists.len() && 0 <= i < done.len() && 0 <= j < lists[l].len()
       ==> rank_le(key, #[trigger] done[i], #[trigger] lists[l][j]))
}

pub(crate) proof fn some_head(lists: Seq<Seq<RankedItem>>, key: spec_fn(RankedItem) -> (u64, i32),
    heap: Multiset<crate::order::Priority>)
    requires lists.len() <= usize::MAX, frontier(lists, key, heap), lists.flatten().len() > 0,
    ensures heap.len() > 0,
    decreases lists.len(),
{
    broadcast use vstd::multiset::group_multiset_axioms;
    if heap.len() == 0 {
        assert(heap =~= Multiset::empty());
        nonempty_list(lists);
        let i = choose |i: int| 0 <= i < lists.len() && (#[trigger] lists[i]).len() > 0;
        let p = entry(key, lists[i][0], i as usize);
        assert(head_count(lists, key, p) == 1);
        assert(heap.count(p) == 1);
    }
}

proof fn nonempty_list(lists: Seq<Seq<RankedItem>>)
    requires lists.flatten().len() > 0,
    ensures exists |i: int| 0 <= i < lists.len() && (#[trigger] lists[i]).len() > 0,
    decreases lists.len(),
{
    if lists[0].len() == 0 {
        let tail = lists.drop_first();
        nonempty_list(tail);
        let i = choose |i: int| 0 <= i < tail.len() && (#[trigger] tail[i]).len() > 0;
        assert(lists[i + 1].len() > 0);
    }
}

pub(crate) proof fn advance_frontier(lists: Seq<Seq<RankedItem>>, next: Seq<Seq<RankedItem>>,
    key: spec_fn(RankedItem) -> (u64, i32), heap: Multiset<crate::order::Priority>, p: crate::order::Priority)
    requires frontier(lists, key, heap), heap.contains(p),
        next == lists.update(p.2 as int, lists[p.2 as int].drop_first()),
    ensures frontier(next, key, if next[p.2 as int].len() == 0 { heap.remove(p) }
       else { heap.remove(p).insert(entry(key, next[p.2 as int][0], p.2)) }),
{
    broadcast use vstd::multiset::group_multiset_axioms;
    let l = p.2 as int;
    assert(heap.count(p) > 0);
    assert(0 <= l < lists.len() && lists[l].len() > 0 && p == entry(key, lists[l][0], p.2));
    let trimmed = heap.remove(p);
    let after = if next[l].len() == 0 { trimmed } else { trimmed.insert(entry(key, next[l][0], p.2)) };
    assert forall |q: crate::order::Priority| #[trigger] after.count(q) == head_count(next, key, q) by {
        if q.2 == p.2 {
            assert(heap.count(q) == if q == p { 1nat } else { 0nat });
            assert(trimmed.count(q) == 0);
        }
    }
}

pub(crate) proof fn advance_merge(lists: Seq<Seq<RankedItem>>, done: Seq<RankedItem>,
    key: spec_fn(RankedItem) -> (u64, i32), heap: Multiset<crate::order::Priority>, p: crate::order::Priority)
    requires merge_prefix(done, lists, key), lists.len() <= usize::MAX,
        frontier(lists, key, heap), heap.contains(p),
        forall |q: crate::order::Priority| #[trigger] heap.contains(q) ==> priority_le(p, q),
    ensures
        p.2 < lists.len(), lists[p.2 as int].len() > 0,
        entry(key, lists[p.2 as int][0], p.2) == p,
        merge_prefix(done.push(lists[p.2 as int][0]), lists.update(p.2 as int, lists[p.2 as int].drop_first()), key),
{
    broadcast use vstd::multiset::group_multiset_axioms;
    let l = p.2 as int;
    assert(heap.count(p) > 0);
    let r = lists[l][0];
    let buf = done.push(r);
    let next = lists.update(l, lists[l].drop_first());
    assert forall |i: int, j: int| 0 <= i < j < buf.len() implies rank_le(key, #[trigger] buf[i], #[trigger] buf[j]) by {
        if j == done.len() { assert(rank_le(key, done[i], lists[l][0])); }
    }
    assert forall |s: int| 0 <= s < next.len() implies merge_ordered(#[trigger] next[s], key) by {
        if s == l {
            assert forall |i: int, j: int| 0 <= i < j < next[s].len() implies
                rank_le(key, #[trigger] next[s][i], #[trigger] next[s][j]) by {
                assert(lists[s][i + 1] == next[s][i] && lists[s][j + 1] == next[s][j]);
            }
        }
    }
    assert forall |s: int, i: int, j: int| 0 <= s < next.len() && 0 <= i < buf.len() && 0 <= j < next[s].len()
        implies rank_le(key, #[trigger] buf[i], #[trigger] next[s][j]) by {
        let k = if s == l { j + 1 } else { j };
        assert(next[s][j] == lists[s][k]);
        if i < done.len() { assert(rank_le(key, done[i], lists[s][k])); }
        else {
            let q = entry(key, lists[s][0], s as usize);
            assert(heap.count(q) == 1);
            assert(heap.contains(q));
            if k > 0 { assert(rank_le(key, lists[s][0], lists[s][k])); }
        }
    }
}

pub(crate) proof fn merge_move(lists: Seq<Seq<RankedItem>>, done: Seq<RankedItem>, l: int)
    requires 0 <= l < lists.len(), lists[l].len() > 0,
    ensures
        lists.flatten().len() == lists.update(l, lists[l].drop_first()).flatten().len() + 1,
        done.to_multiset().add(lists.flatten().to_multiset()) ==
            done.push(lists[l][0]).to_multiset().add(lists.update(l, lists[l].drop_first()).flatten().to_multiset()),
{
    use vstd::seq_lib::lemma_flatten_concat;
    broadcast use vstd::seq_lib::group_to_multiset_ensures;
    broadcast use vstd::multiset::group_multiset_axioms;
    let a = lists.take(l);
    let b = lists.skip(l + 1);
    let mid = lists[l];
    let tail = mid.drop_first();
    let next = lists.update(l, tail);
    assert(lists =~= a + (seq![mid] + b));
    assert(next =~= a + (seq![tail] + b));
    lemma_flatten_concat(a, seq![mid] + b);
    lemma_flatten_concat(a, seq![tail] + b);
    lemma_flatten_concat(seq![mid], b);
    lemma_flatten_concat(seq![tail], b);
    seq![mid].lemma_flatten_one_element();
    seq![tail].lemma_flatten_one_element();
    assert(lists.flatten() =~= a.flatten() + (mid + b.flatten()));
    assert(next.flatten() =~= a.flatten() + (tail + b.flatten()));
    assert(lists.flatten().remove(a.flatten().len() as int) =~= next.flatten());
    assert(lists.flatten()[a.flatten().len() as int] == mid[0]);
    assert(lists.flatten().contains(mid[0]));
    assert(lists.flatten().to_multiset().count(mid[0]) > 0);
    assert(done.to_multiset().add(lists.flatten().to_multiset()) =~=
        done.push(mid[0]).to_multiset().add(next.flatten().to_multiset()));
}

pub(crate) type ScanPolicy = spec_fn(int) -> (bool, bool, crate::order::MatchDecision);

pub(crate) open spec fn bitmap_at(bits: crate::order::ChunkBitmap, i: int) -> bool {
    crate::lemmas_core::word_bit(bits@[i / 64], (i % 64) as u32)
}

pub(crate) open spec fn passes_cache(cache: Option<crate::order::ChunkBitmap>, i: int) -> bool {
    cache.is_none() || bitmap_at(cache.unwrap(), i)
}

pub(crate) open spec fn match_selected(policy: ScanPolicy, cache: Option<crate::order::ChunkBitmap>, i: int) -> Option<crate::order::MatchDecision> {
    if policy(i).0 && passes_cache(cache, i) { Some(policy(i).2) } else { None }
}

pub(crate) open spec fn cache_set(policy: ScanPolicy, cache: Option<crate::order::ChunkBitmap>, i: int) -> bool {
    matches!(match_selected(policy, cache, i), Some(crate::order::MatchDecision::Denied | crate::order::MatchDecision::Matched(_)))
}

pub(crate) open spec fn scanned_ranks(policy: ScanPolicy, cache: Option<crate::order::ChunkBitmap>,
                                    chunk: u32, len: int) -> Seq<RankedItem>
    decreases len,
{
    if len <= 0 { Seq::empty() } else {
        let i = len - 1;
        let prev = scanned_ranks(policy, cache, chunk, i);
        match match_selected(policy, cache, i) {
            Some(crate::order::MatchDecision::Matched(points)) => prev.push(RankedItem { chunk, item: i as u32, points }),
            _ => prev,
        }
    }
}

pub(crate) open spec fn first_cancel(policy: ScanPolicy, i: int, n: int) -> bool {
    0 <= i <= n &&
    (i < n ==> i % 64 == 0 && policy(i).1) &&
    (forall |j: int| 0 <= j < i && j % 64 == 0 ==> !(#[trigger] policy(j)).1)
}

pub(crate) proof fn bitmap_empty(bits: crate::order::ChunkBitmap)
    requires forall |i: int| 0 <= i < bits@.len() ==> #[trigger] bits@[i] == 0,
    ensures forall |i: int| 0 <= i < crate::order::CHUNK_SIZE ==> !#[trigger] bitmap_at(bits, i),
{
    assert forall |i: int| 0 <= i < crate::order::CHUNK_SIZE implies !#[trigger] bitmap_at(bits, i) by {
        assert(bits@[i / 64] == 0);
        let k = (i % 64) as u32;
        assert(crate::lemmas_core::word_bit(0, k) == false) by (bit_vector);
    }
}

pub(crate) proof fn bitmap_bit_update(old: crate::order::ChunkBitmap, new: crate::order::ChunkBitmap, i: usize, set: bool)
    requires i < crate::order::CHUNK_SIZE,
        forall |j: int| 0 <= j < old@.len() && j != i / 64 ==> #[trigger] new@[j] == old@[j],
        forall |j: u32| j < 64 ==> #[trigger] crate::lemmas_core::word_bit(new@[(i / 64) as int], j) ==
          if j == (i % 64) as u32 { set } else { crate::lemmas_core::word_bit(old@[(i / 64) as int], j) },
    ensures forall |j: int| 0 <= j < crate::order::CHUNK_SIZE ==> #[trigger] bitmap_at(new, j) ==
        if j == i { set } else { bitmap_at(old, j) },
{
    assert forall |j: int| 0 <= j < crate::order::CHUNK_SIZE implies #[trigger] bitmap_at(new, j) ==
        if j == i { set } else { bitmap_at(old, j) } by {
        if j / 64 == (i as int) / 64 {
            vstd::arithmetic::div_mod::lemma_fundamental_div_mod(j, 64);
            vstd::arithmetic::div_mod::lemma_fundamental_div_mod(i as int, 64);
        }
    }
}

pub(crate) open spec fn byte_pair(c: char, sensitive: bool) -> (u8, u8) {
    let a = c as u32 as u8;
    (a, if sensitive || a < b'a' || a > b'z' { a } else { (a - 32) as u8 })
}

pub(crate) open spec fn byte_hit(b: u8, pair: (u8, u8)) -> bool {
    b == pair.0 || b == pair.1
}

pub(crate) open spec fn first_byte(bytes: Seq<u8>, pair: (u8, u8), start: int, hit: Option<usize>) -> bool {
    let stop = if hit.is_some() { hit.unwrap() as int } else { bytes.len() as int };
    (hit.is_some() ==> start <= stop < bytes.len() && byte_hit(bytes[stop], pair)) &&
    (forall |i: int| start <= i < stop ==> !byte_hit(#[trigger] bytes[i], pair))
}

pub(crate) open spec fn seq_witness(bytes: Seq<u8>, needle: Seq<(u8, u8)>, lo: int, hi: int, pos: Seq<int>) -> bool {
    pos.len() == needle.len() &&
    (forall |i: int| 0 <= i < pos.len() ==> lo <= #[trigger] pos[i] < hi && byte_hit(bytes[pos[i]], needle[i])) &&
    (forall |i: int, j: int| 0 <= i < j < pos.len() ==> #[trigger] pos[i] < #[trigger] pos[j])
}

pub(crate) open spec fn byte_subseq(bytes: Seq<u8>, needle: Seq<(u8, u8)>, lo: int, hi: int) -> bool {
    exists |pos: Seq<int>| #[trigger] seq_witness(bytes, needle, lo, hi, pos)
}

pub(crate) proof fn subseq_empty(bytes: Seq<u8>, lo: int, hi: int)
    ensures byte_subseq(bytes, Seq::empty(), lo, hi),
{
    assert(seq_witness(bytes, Seq::empty(), lo, hi, Seq::empty()));
}

pub(crate) proof fn greedy_byte(bytes: Seq<u8>, needle: Seq<(u8, u8)>, lo: int, hi: int, hit: Option<usize>)
    requires needle.len() > 0, 0 <= lo <= hi <= bytes.len(), first_byte(bytes, needle[0], lo, hit),
    ensures byte_subseq(bytes, needle, lo, hi) <==> hit.is_some() && hit.unwrap() < hi &&
        byte_subseq(bytes, needle.drop_first(), hit.unwrap() as int + 1, hi),
{
    if byte_subseq(bytes, needle, lo, hi) {
        let w = choose |w: Seq<int>| #[trigger] seq_witness(bytes, needle, lo, hi, w);
        assert(byte_hit(bytes[w[0]], needle[0]));
        assert(hit.is_some() && hit.unwrap() <= w[0]);
        let tail = w.drop_first();
        assert forall |i: int| 0 <= i < tail.len() implies hit.unwrap() as int + 1 <= #[trigger] tail[i] < hi &&
            byte_hit(bytes[tail[i]], needle.drop_first()[i]) by { assert(w[0] < w[i + 1]); }
        assert forall |i: int, j: int| 0 <= i < j < tail.len() implies #[trigger] tail[i] < #[trigger] tail[j] by {
            assert(w[i + 1] < w[j + 1]);
        }
        assert(seq_witness(bytes, needle.drop_first(), hit.unwrap() as int + 1, hi, tail));
    }
    if hit.is_some() && hit.unwrap() < hi && byte_subseq(bytes, needle.drop_first(), hit.unwrap() as int + 1, hi) {
        let h = hit.unwrap() as int;
        let tail = choose |tail: Seq<int>| #[trigger] seq_witness(bytes, needle.drop_first(), h + 1, hi, tail);
        let w = seq![h] + tail;
        assert forall |i: int| 0 <= i < w.len() implies lo <= #[trigger] w[i] < hi && byte_hit(bytes[w[i]], needle[i]) by {
            if i > 0 { assert(tail[i - 1] == w[i]); }
        }
        assert forall |i: int, j: int| 0 <= i < j < w.len() implies #[trigger] w[i] < #[trigger] w[j] by {
            if i > 0 { assert(tail[i - 1] < tail[j - 1]); }
        }
        assert(seq_witness(bytes, needle, lo, hi, w));
    }
}

pub(crate) open spec fn pairs(needle: Seq<char>, sensitive: bool) -> Seq<(u8, u8)> {
    needle.map_values(|c: char| byte_pair(c, sensitive))
}

#[verifier::prophetic]
pub(crate) open spec fn byte_search(find: impl Fn(u8, u8, &[u8]) -> Option<usize>) -> bool {
    (forall |a: u8, b: u8, s: &[u8]| find.requires((a, b, s))) &&
    (forall |a: u8, b: u8, s: &[u8], h: Option<usize>| #[trigger] find.ensures((a, b, s), h) ==> first_byte(s@, (a, b), 0, h))
}

pub(crate) proof fn slice_first_byte(bytes: Seq<u8>, a: (u8, u8), lo: int, hi: int, local: Option<usize>, global: Option<usize>)
    requires 0 <= lo <= hi <= bytes.len(), first_byte(bytes.subrange(lo, hi), a, 0, local),
        (local.is_some() <==> global.is_some()), local.is_some() ==> global.unwrap() as int == local.unwrap() as int + lo,
    ensures first_byte(bytes.take(hi), a, lo, global),
{
    let stop = if local.is_some() { global.unwrap() as int } else { hi };
    assert forall |i: int| lo <= i < stop implies !byte_hit(#[trigger] bytes[i], a) by {
        assert(bytes.subrange(lo, hi)[i - lo] == bytes[i]);
    }
}

pub(crate) proof fn subseq_in_slice(bytes: Seq<u8>, needle: Seq<(u8, u8)>, lo: int, hi: int)
    requires 0 <= lo <= hi <= bytes.len(),
    ensures byte_subseq(bytes, needle, lo, hi) <==> byte_subseq(bytes.subrange(lo, hi), needle, 0, hi - lo),
{
    let slice = bytes.subrange(lo, hi);
    if byte_subseq(bytes, needle, lo, hi) {
        let w = choose |w: Seq<int>| #[trigger] seq_witness(bytes, needle, lo, hi, w);
        let v = w.map_values(|p: int| p - lo);
        assert forall |i: int| 0 <= i < v.len() implies 0 <= #[trigger] v[i] < hi - lo && byte_hit(slice[v[i]], needle[i]) by {
            assert(slice[v[i]] == bytes[w[i]]);
        }
        assert forall |i: int, j: int| 0 <= i < j < v.len() implies #[trigger] v[i] < #[trigger] v[j] by {
            assert(w[i] < w[j]);
        }
        assert(seq_witness(slice, needle, 0, hi - lo, v));
    }
    if byte_subseq(slice, needle, 0, hi - lo) {
        let v = choose |v: Seq<int>| #[trigger] seq_witness(slice, needle, 0, hi - lo, v);
        let w = v.map_values(|p: int| p + lo);
        assert forall |i: int| 0 <= i < w.len() implies lo <= #[trigger] w[i] < hi && byte_hit(bytes[w[i]], needle[i]) by {
            assert(bytes[w[i]] == slice[v[i]]);
        }
        assert forall |i: int, j: int| 0 <= i < j < w.len() implies #[trigger] w[i] < #[trigger] w[j] by {
            assert(v[i] < v[j]);
        }
        assert(seq_witness(bytes, needle, lo, hi, w));
    }
}

pub(crate) open spec fn next_cursor(bytes: Seq<u8>, hit: Option<usize>) -> int {
    if hit.is_some() { hit.unwrap() as int + 1 } else { bytes.len() as int }
}

pub(crate) open spec fn valid_run(bytes: Seq<u8>, ends: Seq<u32>, base: int) -> bool {
    (forall |i: int| 0 <= i < ends.len() ==> 0 <= (#[trigger] ends[i]) as int - base <= bytes.len()) &&
    (forall |i: int| 0 < i < ends.len() ==> (#[trigger] ends[i - 1]) < (#[trigger] ends[i]))
}

pub(crate) open spec fn run_start(ends: Seq<u32>, base: int, i: int) -> int {
    if i == 0 { 0 } else { ends[i - 1] as int - base + 1 }
}

pub(crate) open spec fn run_pass(bytes: Seq<u8>, needle: Seq<(u8, u8)>, ends: Seq<u32>, base: int, i: int) -> bool {
    byte_subseq(bytes, needle, run_start(ends, base, i), ends[i] as int - base)
}

pub(crate) open spec fn valid_offset(off: [i32; 2]) -> bool { off@[0] < off@[1] }

pub(crate) open spec fn begins(off: [i32; 2]) -> usize { #[verifier::truncate] (off@[0] as usize) }
pub(crate) open spec fn ends(off: [i32; 2]) -> usize { #[verifier::truncate] (off@[1] as usize) }

pub(crate) open spec fn bounds_summary(s: Seq<[i32; 2]>, b: crate::order::Bounds) -> bool {
    (b.valid <==> exists |i: int| 0 <= i < s.len() && #[trigger] valid_offset(s[i])) &&
    (!b.valid ==> b.min_begin == 0 && b.min_end == 0 && b.max_end == 0) &&
    (b.valid ==> b.min_begin <= u16::MAX && b.min_end <= u16::MAX) &&
    (forall |i: int| 0 <= i < s.len() && #[trigger] valid_offset(s[i]) ==>
        b.min_begin <= begins(s[i]) && b.min_end <= ends(s[i]) <= b.max_end) &&
    (b.valid && b.min_begin < u16::MAX ==> exists |i: int| 0 <= i < s.len() && #[trigger] valid_offset(s[i]) && b.min_begin == begins(s[i])) &&
    (b.valid && b.min_end < u16::MAX ==> exists |i: int| 0 <= i < s.len() && #[trigger] valid_offset(s[i]) && b.min_end == ends(s[i])) &&
    (b.max_end > 0 ==> exists |i: int| 0 <= i < s.len() && #[trigger] valid_offset(s[i]) && b.max_end == ends(s[i]))
}

pub(crate) proof fn extend_bounds(s: Seq<[i32; 2]>, offset: [i32; 2], a: crate::order::Bounds, b: crate::order::Bounds)
    requires bounds_summary(s, a),
        !valid_offset(offset) ==> a == b,
        valid_offset(offset) ==> b.valid &&
            b.min_begin == vstd::math::min(begins(offset) as int, if a.valid { a.min_begin as int } else { u16::MAX as int }) &&
            b.min_end == vstd::math::min(ends(offset) as int, if a.valid { a.min_end as int } else { u16::MAX as int }) &&
            b.max_end == vstd::math::max(ends(offset) as int, a.max_end as int),
    ensures bounds_summary(s.push(offset), b),
{
    let t = s.push(offset);
    let n = s.len() as int;
    assert(t[n] == offset);
    assert forall |i: int| 0 <= i < t.len() && #[trigger] valid_offset(t[i]) implies
        b.min_begin <= begins(t[i]) && b.min_end <= ends(t[i]) <= b.max_end by {
        if i < n { assert(valid_offset(s[i])); }
    }
    assert(b.valid <==> exists |i: int| 0 <= i < t.len() && #[trigger] valid_offset(t[i])) by {
        if a.valid {
            let i = choose |i: int| 0 <= i < n && #[trigger] valid_offset(s[i]);
            assert(valid_offset(t[i]));
        } else if !valid_offset(offset) {
            assert forall |i: int| 0 <= i < t.len() implies !#[trigger] valid_offset(t[i]) by {
                if i < n { assert(!valid_offset(s[i])); }
            }
        }
    }
    if b.valid && b.min_begin < u16::MAX && !(valid_offset(offset) && b.min_begin == begins(offset)) {
        let i = choose |i: int| 0 <= i < n && #[trigger] valid_offset(s[i]) && a.min_begin == begins(s[i]);
        assert(valid_offset(t[i]) && b.min_begin == begins(t[i]));
    }
    if b.valid && b.min_end < u16::MAX && !(valid_offset(offset) && b.min_end == ends(offset)) {
        let i = choose |i: int| 0 <= i < n && #[trigger] valid_offset(s[i]) && a.min_end == ends(s[i]);
        assert(valid_offset(t[i]) && b.min_end == ends(t[i]));
    }
    if b.max_end > 0 && !(valid_offset(offset) && b.max_end == ends(offset)) {
        let i = choose |i: int| 0 <= i < n && #[trigger] valid_offset(s[i]) && a.max_end == ends(s[i]);
        assert(valid_offset(t[i]) && b.max_end == ends(t[i]));
    }
}

pub(crate) open spec fn match_direction(c: crate::order::Criterion) -> Option<bool> {
    use crate::order::Criterion::*;
    match c { Begin => Some(true), End | Pathname => Some(false), _ => None }
}

pub(crate) open spec fn needs_pos(c: crate::order::Criterion) -> bool {
    c == crate::order::Criterion::Chunk || c == crate::order::Criterion::Pathname
}

pub(crate) open spec fn criteria_flags(s: Seq<crate::order::Criterion>, start: int, forward: bool, with_pos: bool) -> bool {
    (with_pos <==> exists |i: int| start <= i < s.len() && #[trigger] needs_pos(s[i])) &&
    ((forall |i: int| start <= i < s.len() ==> #[trigger] match_direction(s[i]).is_none()) ==> forward) &&
    (forall |i: int| start <= i < s.len() && #[trigger] match_direction(s[i]).is_some() &&
        (forall |j: int| start <= j < i ==> #[trigger] match_direction(s[j]).is_none()) ==>
        match_direction(s[i]) == Some(forward))
}

pub(crate) proof fn flags_step(s: Seq<crate::order::Criterion>, i: int, before: (bool, bool), after: (bool, bool))
    requires 0 <= i < s.len(), criteria_flags(s, i + 1, before.0, before.1),
        after.1 == (needs_pos(s[i]) || before.1),
        after.0 == if match_direction(s[i]).is_some() { match_direction(s[i]).unwrap() } else { before.0 },
    ensures criteria_flags(s, i, after.0, after.1),
{
    assert(after.1 <==> exists |j: int| i <= j < s.len() && #[trigger] needs_pos(s[j])) by {
        if before.1 {
            let j = choose |j: int| i + 1 <= j < s.len() && #[trigger] needs_pos(s[j]);
            assert(i <= j < s.len());
        }
    }
    assert forall |j: int| i <= j < s.len() && #[trigger] match_direction(s[j]).is_some() &&
        (forall |k: int| i <= k < j ==> #[trigger] match_direction(s[k]).is_none()) implies
        match_direction(s[j]) == Some(after.0) by {
        if j != i { assert(match_direction(s[i]).is_none()); }
    }
}

} // verus!
