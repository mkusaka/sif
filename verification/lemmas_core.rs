use crate::result::RankedItem;
use vstd::prelude::*;
use vstd::set_lib::{lemma_int_range, lemma_map_size, lemma_subset_equality, set_int_range};

verus! {

/// Compare any two packed keys given their decoded digits, most significant first.
/// `pack_rank` supplies the decoding hypotheses for keys returned to production.
proof fn rank_key_order(x: u64, y: u64, a: (u16, u16, u16, u16), b: (u16, u16, u16, u16))
    requires
        a.0 == (x >> 48) as u16, a.1 == (x >> 32) as u16,
        a.2 == (x >> 16) as u16, a.3 == x as u16,
        b.0 == (y >> 48) as u16, b.1 == (y >> 32) as u16,
        b.2 == (y >> 16) as u16, b.3 == y as u16,
    ensures
        (x == y) == (a == b),
        (x < y) == (a.0 < b.0 || a.0 == b.0 && (
            a.1 < b.1 || a.1 == b.1 && (a.2 < b.2 || a.2 == b.2 && a.3 < b.3)
        )),
{
    assert((x == y) == ((x >> 48) as u16 == (y >> 48) as u16
        && (x >> 32) as u16 == (y >> 32) as u16
        && (x >> 16) as u16 == (y >> 16) as u16 && x as u16 == y as u16)) by (bit_vector);
    assert((x < y) == (((x >> 48) as u16) < (y >> 48) as u16
        || (x >> 48) as u16 == (y >> 48) as u16 && (((x >> 32) as u16) < (y >> 32) as u16
        || (x >> 32) as u16 == (y >> 32) as u16 && (((x >> 16) as u16) < (y >> 16) as u16
        || (x >> 16) as u16 == (y >> 16) as u16 && (x as u16) < y as u16)))) by (bit_vector);
}

pub(crate) open spec fn ordinal(i: i64, n: i64) -> int {
    if i < 0 { n as int + 1 + i } else { i as int }
}

pub(crate) open spec fn field_start(begin: i64, n: i64) -> int {
    if begin == 0 { 1 } else { ordinal(begin, n) }
}

pub(crate) open spec fn field_end(end: i64, n: i64) -> int {
    if end == 0 { n as int } else { ordinal(end, n) }
}

pub(crate) open spec fn field_selected(begin: i64, end: i64, n: i64, position: int) -> bool {
    field_start(begin, n) <= position <= field_end(end, n)
}

pub(crate) open spec fn radix_digit(rank: RankedItem, shift: u32) -> u8 {
    let p = rank.points;
    let key = (p@[0] as u64 + 0x1_0000u64 * p@[1] as u64 + 0x1_0000_0000u64 * p@[2] as u64
        + 0x1_0000_0000_0000u64 * p@[3] as u64) as u64;
    (key >> shift) as u8
}

/// Number of digits strictly below `bucket` in the first `len` ranks.
pub(crate) open spec fn radix_before(src: Seq<RankedItem>, shift: u32, bucket: int, len: int) -> int
    decreases len,
{
    if len <= 0 { 0 } else {
        radix_before(src, shift, bucket, len - 1)
            + if (radix_digit(src[len - 1], shift) as int) < bucket { 1int } else { 0int }
    }
}

pub(crate) open spec fn radix_frequency(src: Seq<RankedItem>, shift: u32, bucket: int, len: int) -> int {
    radix_before(src, shift, bucket + 1, len) - radix_before(src, shift, bucket, len)
}

pub(crate) proof fn radix_cumulative(src: Seq<RankedItem>, shift: u32, b: int, c: int, len: int)
    requires 0 <= len <= src.len(), 0 <= b <= c <= 256,
    ensures
        radix_before(src, shift, 0, len) == 0,
        radix_before(src, shift, 256, len) == len,
        0 <= radix_before(src, shift, b, len) <= radix_before(src, shift, c, len) <= len,
    decreases len,
{
    if len != 0 {
        radix_cumulative(src, shift, b, c, len - 1);
    }
}

pub(crate) proof fn radix_frequency_grows(src: Seq<RankedItem>, shift: u32, b: int, lo: int, hi: int)
    requires 0 <= lo <= hi <= src.len(),
    ensures radix_frequency(src, shift, b, lo) <= radix_frequency(src, shift, b, hi),
    decreases hi - lo,
{
    if lo < hi {
        radix_frequency_grows(src, shift, b, lo, hi - 1);
    }
}

pub(crate) proof fn radix_uniform(src: Seq<RankedItem>, shift: u32, b: int, len: int)
    requires 0 <= len <= src.len(), 0 <= b < 256,
        radix_frequency(src, shift, b, len) == len,
    ensures forall |i: int| 0 <= i < len ==> #[trigger] radix_digit(src[i], shift) as int == b,
    decreases len,
{
    if len > 0 {
        radix_cumulative(src, shift, b, b + 1, len - 1);
        assert(radix_frequency(src, shift, b, len - 1) == len - 1);
        radix_uniform(src, shift, b, len - 1);
    }
}

pub(crate) open spec fn radix_position(src: Seq<RankedItem>, shift: u32, i: int) -> int {
    let b = radix_digit(src[i], shift) as int;
    radix_before(src, shift, b, src.len() as int) + radix_frequency(src, shift, b, i)
}

pub(crate) proof fn radix_position_in_bucket(src: Seq<RankedItem>, shift: u32, i: int)
    requires 0 <= i < src.len(),
    ensures
        0 <= radix_position(src, shift, i) < src.len(),
        radix_before(src, shift, radix_digit(src[i], shift) as int, src.len() as int)
            <= radix_position(src, shift, i)
            < radix_before(src, shift, radix_digit(src[i], shift) as int + 1, src.len() as int),
{
    let b = radix_digit(src[i], shift) as int;
    radix_cumulative(src, shift, b, b + 1, src.len() as int);
    radix_cumulative(src, shift, b, b + 1, i);
    radix_frequency_grows(src, shift, b, i + 1, src.len() as int);
    assert(radix_frequency(src, shift, b, i + 1) == radix_frequency(src, shift, b, i) + 1);
}

pub(crate) proof fn radix_position_order(src: Seq<RankedItem>, shift: u32, i: int, j: int)
    requires 0 <= i < src.len(), 0 <= j < src.len(),
        radix_digit(src[i], shift) < radix_digit(src[j], shift) ||
            radix_digit(src[i], shift) == radix_digit(src[j], shift) && i < j,
    ensures radix_position(src, shift, i) < radix_position(src, shift, j),
{
    let a = radix_digit(src[i], shift) as int;
    let b = radix_digit(src[j], shift) as int;
    if a < b {
        radix_position_in_bucket(src, shift, i);
        radix_position_in_bucket(src, shift, j);
        radix_cumulative(src, shift, a + 1, b, src.len() as int);
    } else {
        radix_frequency_grows(src, shift, a, i + 1, j);
        assert(radix_frequency(src, shift, a, i + 1) == radix_frequency(src, shift, a, i) + 1);
    }
}

/// The position map is a bijection of slots, even with identical input ranks.
proof fn radix_position_bijection(src: Seq<RankedItem>, shift: u32)
    ensures
        set_int_range(0, src.len() as int).injective_on(|i: int| radix_position(src, shift, i)),
        set_int_range(0, src.len() as int).map(|i: int| radix_position(src, shift, i))
            == set_int_range(0, src.len() as int),
{
    hide(radix_before);
    let n = src.len() as int;
    let slots = set_int_range(0, n);
    let pos = |i: int| radix_position(src, shift, i);
    let image = slots.map(pos);
    lemma_int_range(0, n);
    assert forall |i: int, j: int| slots.contains(i) && slots.contains(j) && pos(i) == pos(j) implies i == j by {
        if i != j {
            let a = radix_digit(src[i], shift);
            let b = radix_digit(src[j], shift);
            if a < b || a == b && i < j {
                radix_position_order(src, shift, i, j);
            } else {
                radix_position_order(src, shift, j, i);
            }
        }
    }
    assert(slots.injective_on(pos));
    lemma_map_size(slots, image, pos);
    assert forall |j: int| image.contains(j) implies slots.contains(j) by {
        slots.lemma_map_contains(pos, j);
        let i = choose |i: int| slots.contains(i) && pos(i) == j;
        radix_position_in_bucket(src, shift, i);
    }
    assert(image.subset_of(slots));
    lemma_subset_equality(image, slots);
}

proof fn radix_input_slot(src: Seq<RankedItem>, shift: u32, j: int) -> (i: int)
    requires 0 <= j < src.len(),
    ensures 0 <= i < src.len(), radix_position(src, shift, i) == j,
{
    let slots = set_int_range(0, src.len() as int);
    let pos = |i: int| radix_position(src, shift, i);
    radix_position_bijection(src, shift);
    lemma_int_range(0, src.len() as int);
    slots.lemma_map_contains(pos, j);
    choose |i: int| slots.contains(i) && pos(i) == j
}

/// A placement by `radix_position` is sorted (stability follows from
/// `radix_position_order` for equal digits).
proof fn radix_pass_sorted_at(src: Seq<RankedItem>, dst: Seq<RankedItem>, shift: u32, i: int, j: int)
    requires
        dst.len() == src.len(),
        forall |k: int| 0 <= k < src.len() ==> {
            let p = #[trigger] radix_position(src, shift, k);
            0 <= p < src.len() && dst[p] == src[k]
        },
        0 <= i < j < dst.len(),
    ensures radix_digit(dst[i], shift) <= radix_digit(dst[j], shift),
{
    let a = radix_input_slot(src, shift, i);
    let b = radix_input_slot(src, shift, j);
    assert(dst[i] == src[a] && dst[j] == src[b]);
    if radix_digit(src[a], shift) > radix_digit(src[b], shift) {
        radix_position_order(src, shift, b, a);
    }
}

pub(crate) open spec fn word_bit(word: u64, bit: u32) -> bool {
    (word >> bit) & 1 == 1
}

pub(crate) proof fn bitmap_read_bit(word: u64, bit: u32)
    requires bit < 64,
    ensures (word & (1u64 << bit) != 0) == word_bit(word, bit),
{
    assert((word & (1u64 << bit) != 0) == ((word >> bit) & 1 == 1)) by (bit_vector)
        requires bit < 64;
}

pub(crate) proof fn bitmap_write_bit(word: u64, bit: u32, set: bool, updated: u64)
    requires bit < 64,
        updated == if set { word | (1u64 << bit) } else { word & !(1u64 << bit) },
    ensures forall |j: u32| j < 64 ==>
        #[trigger] word_bit(updated, j) == if j == bit { set } else { word_bit(word, j) },
{
    assert forall |j: u32| j < 64 implies
        #[trigger] word_bit(updated, j) == if j == bit { set } else { word_bit(word, j) } by {
        assert(((updated >> j) & 1 == 1) == (if j == bit { set } else { (word >> j) & 1 == 1 }))
            by (bit_vector) requires bit < 64, j < 64,
                updated == if set { word | (1u64 << bit) } else { word & !(1u64 << bit) };
    }
}

} // verus!
