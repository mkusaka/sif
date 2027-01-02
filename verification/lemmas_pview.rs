use vstd::prelude::*;

verus! {

// `encode_utf8` writes the scalar at the start of the buffer and returns
// a mutable string referring to exactly those bytes.
pub assume_specification<'a>[ char::encode_utf8 ](c: char, buf: &'a mut [u8]) -> (s: &'a mut str)
    requires old(buf)@.len() >= vstd::utf8::encode_scalar(c as u32).len(),
    ensures s@ == seq![c], final(buf)@.len() == old(buf)@.len(),
        final(buf)@ == vstd::utf8::encode_utf8(final(s)@) + old(buf)@.skip(vstd::utf8::encode_scalar(c as u32).len() as int),
;

pub(crate) open spec fn cursor_at(target: int, count: int) -> int {
    vstd::math::max(0, vstd::math::min(target, count - 1))
}

pub(crate) open spec fn cursor_destination(cy: int, delta: int, count: int, cycle: bool) -> int {
    if cycle && cy == count - 1 && delta > 0 { 0 }
    else if cycle && cy == 0 && delta < 0 && cy + delta <= count - 1 { count - 1 }
    else { cy + delta }
}

pub(crate) open spec fn clipped_i32(n: int) -> int {
    vstd::math::min(i32::MAX as int, vstd::math::max(i32::MIN as int, n))
}

pub(crate) open spec fn position_target(n: int, count: int) -> int {
    if n > 0 { n - 1 } else if n < 0 { count + n } else { 0 }
}

pub(crate) open spec fn jump_target(label: int, offset: int, count: int, height: int) -> bool {
    0 <= label < height && 0 <= offset && label + offset < count
}

pub(crate) open spec fn cut<T>(s: Seq<T>, lo: int, hi: int) -> Seq<T> {
    s.take(lo) + s.skip(hi)
}

pub(crate) proof fn append_copy<T: Clone>(before: Seq<T>, after: Seq<T>, part: Seq<T>)
    requires after.len() == before.len() + part.len(),
        forall|i: int| 0 <= i < after.len() ==> if i < before.len() {
            #[trigger] after[i] == before[i]
        } else { cloned(part[i - before.len()], after[i]) },
        forall|x: T, y: T| #[trigger] cloned(x, y) ==> x == y,
    ensures after == before + part,
{
    assert(after =~= before + part);
}

pub(crate) open spec fn block_ready(bytes: Seq<u8>, capacity: int) -> bool {
    bytes.len() >= capacity
}

pub(crate) open spec fn hex(c: char) -> int {
    if '0' <= c <= '9' { c as int - '0' as int }
    else if 'a' <= c <= 'f' { c as int - 'a' as int + 10 }
    else if 'A' <= c <= 'F' { c as int - 'A' as int + 10 }
    else { -1 }
}

pub(crate) open spec fn json_atom(s: Seq<char>, c: char) -> bool {
    (s.len() == 1 && s[0] == c && c >= ' ' && c != '"' && c != '\\')
    || (s.len() == 2 && s[0] == '\\' && match s[1] {
        '"' => c == '"', '\\' => c == '\\', '/' => c == '/',
        'b' => c == '\x08', 'f' => c == '\x0c', 'n' => c == '\n', 'r' => c == '\r', 't' => c == '\t',
        _ => false,
    })
    || (s.len() == 6 && s[0] == '\\' && s[1] == 'u'
        && 0 <= hex(s[2]) && 0 <= hex(s[3]) && 0 <= hex(s[4]) && 0 <= hex(s[5])
        && c as int == hex(s[2]) * 4096 + hex(s[3]) * 256 + hex(s[4]) * 16 + hex(s[5]))
}

pub(crate) open spec fn json_atom_len(s: Seq<char>) -> int {
    if s[0] != '\\' { 1 } else if s[1] == 'u' { 6 } else { 2 }
}

// Grammar for the subset emitted by this encoder: a Unicode scalar is
// either literal or one escape; a non-BMP scalar is always literal.
#[verifier::opaque]
pub(crate) open spec fn json_decodes(s: Seq<char>, text: Seq<char>) -> bool
    decreases text.len(),
{
    if text.len() == 0 { s.len() == 0 } else {
        let k = json_atom_len(s);
        k <= s.len() && json_atom(s.take(k), text[0])
            && json_decodes(s.skip(k), text.drop_first())
    }
}

pub(crate) proof fn json_empty(s: Seq<char>, text: Seq<char>)
    requires s.len() == 0, text.len() == 0,
    ensures json_decodes(s, text),
{ reveal(json_decodes); }

pub(crate) proof fn json_append(s: Seq<char>, text: Seq<char>, part: Seq<char>, c: char)
    requires json_decodes(s, text), json_atom(part, c),
    ensures json_decodes(s + part, text.push(c)),
    decreases text.len(),
{
    reveal_with_fuel(json_decodes, 2);
    assert(part.take(part.len() as int) =~= part);
    assert(json_atom_len(part) == part.len());
    if text.len() == 0 {
        assert(s + part =~= part);
        assert(part.skip(part.len() as int) =~= Seq::<char>::empty());
        assert(text.push(c).drop_first() =~= Seq::<char>::empty());
    } else {
        let k = json_atom_len(s);
        assert((s + part).take(k) =~= s.take(k));
        assert((s + part).skip(k) =~= s.skip(k) + part);
        assert(text.push(c).drop_first() =~= text.drop_first().push(c));
        json_append(s.skip(k), text.drop_first(), part, c);
    }
}

pub(crate) open spec fn json_string(encoded: Seq<char>, text: Seq<char>) -> bool {
    encoded.len() >= 2 && encoded.first() == '"' && encoded.last() == '"'
        && json_decodes(encoded.subrange(1, encoded.len() - 1), text)
}

pub(crate) proof fn hex_parts(n: u16)
    ensures (n >> 12) < 16, ((n >> 8) & 15) < 16, ((n >> 4) & 15) < 16, (n & 15) < 16,
        n as int == (n >> 12) as int * 4096 + ((n >> 8) & 15) as int * 256
            + ((n >> 4) & 15) as int * 16 + (n & 15) as int,
{
    assert(n == ((n >> 12) << 12) | (((n >> 8) & 15) << 8) | (((n >> 4) & 15) << 4) | (n & 15)) by (bit_vector);
    assert((n >> 12) < 16 && ((n >> 8) & 15) < 16 && ((n >> 4) & 15) < 16 && (n & 15) < 16) by (bit_vector);
    assert(n as u32 == (n >> 12) as u32 * 4096 + ((n >> 8) & 15) as u32 * 256
        + ((n >> 4) & 15) as u32 * 16 + (n & 15) as u32) by (bit_vector);
}

use crate::lemmas_core::{field_start, field_end, field_selected, ordinal};
use crate::view::{FieldBytes, FieldRange};
use vstd::math::{min, max};

pub(crate) open spec fn field_prefix_index(begin: i64, end: i64, count: i64) -> int {
    if begin == end && begin != 0 && !(1 <= ordinal(begin, count) <= count) { 0 }
    else { max(0, field_start(begin, count) - 1) }
}

pub(crate) open spec fn field_selection<T>(tokens: Seq<T>, range: (i64, i64)) -> Seq<T> {
    let n = tokens.len() as i64;
    let lo = max(0, field_start(range.0, n) - 1);
    let hi = min(tokens.len() as int, field_end(range.1, n));
    if lo < hi { tokens.subrange(lo, hi) } else { Seq::empty() }
}

pub(crate) proof fn field_slice_bounds(begin: i64, end: i64, n: i64, lo: int, hi: int)
    requires 0 <= n, 0 <= lo, hi <= n,
        forall|p: int| 1 <= p <= n ==> (lo < p <= hi) == #[trigger] field_selected(begin, end, n, p),
    ensures (lo < hi) == (max(0, field_start(begin, n) - 1) < min(n as int, field_end(end, n))),
        lo < hi ==> lo == max(0, field_start(begin, n) - 1) && hi == min(n as int, field_end(end, n)),
{
    let a = max(0, field_start(begin, n) - 1);
    let b = min(n as int, field_end(end, n));
    if lo < hi {
        assert(field_selected(begin, end, n, lo + 1));
        assert(field_selected(begin, end, n, hi));
    }
    if a < b {
        assert(field_selected(begin, end, n, a + 1));
        assert(field_selected(begin, end, n, b));
        assert(lo <= a < hi && lo <= b - 1 < hi);
    }
}

pub(crate) open spec fn joined_fields<T: FieldBytes>(tokens: Seq<T>) -> Seq<u8> {
    tokens.flat_map(|t: T| t.field_bytes())
}

pub(crate) open spec fn transformed_fields<T: FieldBytes, R: FieldRange>(tokens: Seq<T>, ranges: Seq<R>) -> Seq<u8> {
    ranges.flat_map(|r: R| joined_fields(field_selection(tokens, r.field_range())))
}

pub(crate) proof fn joined_empty<T: FieldBytes>()
    ensures joined_fields::<T>(Seq::empty()) == Seq::<u8>::empty(),
{
    assert(Seq::<T>::empty().map_values(|t: T| t.field_bytes()) =~= Seq::<Seq<u8>>::empty());
}

pub(crate) proof fn transformed_empty<T: FieldBytes, R: FieldRange>(tokens: Seq<T>)
    ensures transformed_fields(tokens, Seq::<R>::empty()) == Seq::<u8>::empty(),
{
    assert(Seq::<R>::empty().map_values(|r: R| joined_fields(field_selection(tokens, r.field_range())))
        =~= Seq::<Seq<u8>>::empty());
}

pub(crate) proof fn joined_push<T: FieldBytes>(tokens: Seq<T>, t: T)
    ensures joined_fields(tokens.push(t)) == joined_fields(tokens) + t.field_bytes(),
{
    let f = |t: T| t.field_bytes();
    assert(tokens.push(t).map_values(f) =~= tokens.map_values(f).push(f(t)));
    tokens.map_values(f).lemma_flatten_push(f(t));
}

pub(crate) proof fn transformed_push<T: FieldBytes, R: FieldRange>(tokens: Seq<T>, ranges: Seq<R>, r: R)
    ensures transformed_fields(tokens, ranges.push(r)) == transformed_fields(tokens, ranges)
        + joined_fields(field_selection(tokens, r.field_range())),
{
    let f = |r: R| joined_fields(field_selection(tokens, r.field_range()));
    assert(ranges.push(r).map_values(f) =~= ranges.map_values(f).push(f(r)));
    ranges.map_values(f).lemma_flatten_push(f(r));
}

pub(crate) open spec fn page_index(i: int, n: int) -> int {
    if i < 0 { i + n } else if i >= n { i - n } else { i }
}

pub(crate) open spec fn page_position(i: int, start: int, direction: int, cycle: bool, count: int, n: int) -> bool {
    let raw = start + count * direction;
    i == raw || cycle && (i == raw + n || i == raw - n)
}

pub(crate) open spec fn page_prefix(heights: Seq<i32>, start: int, direction: int, cycle: bool, count: int) -> bool {
    forall|j: int| 0 <= j < count ==> #[trigger] page_index(start + j * direction, heights.len() as int) >= 0
        && page_index(start + j * direction, heights.len() as int) < heights.len()
        && (cycle || 0 <= start + j * direction < heights.len())
}

#[verifier::opaque]
pub(crate) open spec fn page_rows(heights: Seq<i32>, start: int, direction: int, count: int) -> int
    decreases count,
{
    if count <= 0 { 0 } else {
        page_rows(heights, start, direction, count - 1)
        + heights[page_index(start + (count - 1) * direction, heights.len() as int)]
    }
}

pub(crate) proof fn page_rows_step(heights: Seq<i32>, start: int, direction: int, count: int)
    requires count >= 0,
    ensures page_rows(heights, start, direction, count + 1) == page_rows(heights, start, direction, count)
        + heights[page_index(start + count * direction, heights.len() as int)],
{ reveal_with_fuel(page_rows, 1); }

pub(crate) proof fn page_prefix_step(heights: Seq<i32>, start: int, direction: int, cycle: bool, count: int)
    requires page_prefix(heights, start, direction, cycle, count),
        0 <= page_index(start + count * direction, heights.len() as int) < heights.len(),
        cycle || 0 <= start + count * direction < heights.len(),
    ensures page_prefix(heights, start, direction, cycle, count + 1),
{}

pub(crate) open spec fn page_fits(heights: Seq<i32>, start: int, direction: int, budget: int, cycle: bool, k: int) -> bool {
    &&& 0 <= k <= heights.len()
    &&& page_prefix(heights, start, direction, cycle, k)
    &&& page_rows(heights, start, direction, k) <= budget
}

// The longest in-bounds prefix whose row sum fits. The action still scrolls
// one logical line if even the first line is too tall or there is no body.
pub(crate) open spec fn page_amount(heights: Seq<i32>, start: int, direction: int, budget: int, cycle: bool, amount: int) -> bool {
    exists |k: int| #![auto] page_fits(heights, start, direction, budget, cycle, k)
        && !page_fits(heights, start, direction, budget, cycle, k + 1) && amount == max(1, k)
}

pub(crate) proof fn page_stop_outside(heights: Seq<i32>, start: int, dir: int, rows: int, k: int)
    requires page_fits(heights, start, dir, rows, false, k), !(0 <= start + k * dir < heights.len()),
    ensures page_amount(heights, start, dir, rows, false, max(1, k)),
{
    assert(!page_prefix(heights, start, dir, false, k + 1)) by {
        if page_prefix(heights, start, dir, false, k + 1) {
            assert(page_index(start + k * dir, heights.len() as int) >= 0);
        }
    }
    assert(!page_fits(heights, start, dir, rows, false, k + 1));
}

pub(crate) proof fn page_stop_full(heights: Seq<i32>, start: int, dir: int, rows: int, cycle: bool, k: int)
    requires page_fits(heights, start, dir, rows, cycle, k), page_rows(heights, start, dir, k + 1) > rows,
    ensures page_amount(heights, start, dir, rows, cycle, max(1, k)),
{}

pub(crate) proof fn page_stop_end(heights: Seq<i32>, start: int, dir: int, rows: int, cycle: bool, k: int)
    requires page_fits(heights, start, dir, rows, cycle, k), k == heights.len(),
    ensures page_amount(heights, start, dir, rows, cycle, max(1, k)),
{}

#[verifier::opaque]
pub(crate) open spec fn width_sum(ws: Seq<i32>) -> int
    decreases ws.len(),
{
    if ws.len() == 0 { 0 } else { ws[0] as int + width_sum(ws.drop_first()) }
}

pub(crate) open spec fn first_overflow(ws: Seq<i32>, used: int, max: int, i: int) -> bool {
    &&& 0 <= i < ws.len()
    &&& used + width_sum(ws.take(i + 1)) > max
    &&& forall|j: int| 1 <= j <= i ==> used + #[trigger] width_sum(ws.take(j)) <= max
}

#[verifier::opaque]
pub(crate) open spec fn wrap_overflows(ws: Seq<i32>, used: int, max: int, continuation: int) -> int
    decreases ws.len(),
{
    if exists |i: int| first_overflow(ws, used, max, i) {
        let i = choose |i: int| first_overflow(ws, used, max, i);
        1 + wrap_overflows(ws.skip(i + 1), ws[i] as int, continuation, continuation)
    } else { 0 }
}

pub(crate) proof fn wrap_empty(ws: Seq<i32>, used: int, max: int, continuation: int)
    requires ws.len() == 0,
    ensures wrap_overflows(ws, used, max, continuation) == 0,
{ reveal_with_fuel(wrap_overflows, 1); }

proof fn width_head(ws: Seq<i32>, i: int)
    requires 0 <= i < ws.len(),
    ensures width_sum(ws.take(i + 1)) == ws[0] + width_sum(ws.drop_first().take(i)),
{
    reveal_with_fuel(width_sum, 1);
    assert(ws.take(i + 1).drop_first() =~= ws.drop_first().take(i));
}

proof fn first_overflow_unique(ws: Seq<i32>, used: int, max: int, i: int, j: int)
    requires first_overflow(ws, used, max, i), first_overflow(ws, used, max, j),
    ensures i == j,
{
    assert(width_sum(ws.take(i + 1)) + used > max);
    assert(width_sum(ws.take(j + 1)) + used > max);
}

proof fn width_first(ws: Seq<i32>)
    requires ws.len() > 0,
    ensures width_sum(ws.take(1)) == ws[0],
{
    width_head(ws, 0);
    reveal_with_fuel(width_sum, 1);
}

proof fn first_overflow_shift(ws: Seq<i32>, used: int, max: int, i: int)
    requires ws.len() > 0, used + ws[0] <= max, 0 <= i < ws.len() - 1,
    ensures first_overflow(ws, used, max, i + 1) == first_overflow(ws.drop_first(), used + ws[0], max, i),
{
    let suffix = ws.drop_first();
    let next = used + ws[0];
    width_head(ws, i + 1);
    if first_overflow(ws, used, max, i + 1) {
        assert forall|j: int| 1 <= j <= i implies next + #[trigger] width_sum(suffix.take(j)) <= max by {
            width_head(ws, j);
            assert(used + width_sum(ws.take(j + 1)) <= max);
        }
    }
    if first_overflow(suffix, next, max, i) {
        assert forall|j: int| 1 <= j <= i + 1 implies used + #[trigger] width_sum(ws.take(j)) <= max by {
            if j == 1 { width_first(ws); }
            else {
                width_head(ws, j - 1);
                assert(next + width_sum(suffix.take(j - 1)) <= max);
            }
        }
    }
}

pub(crate) proof fn wrap_step(ws: Seq<i32>, used: int, max: int, continuation: int)
    requires ws.len() > 0,
    ensures wrap_overflows(ws, used, max, continuation) == if used + ws[0] > max {
        1 + wrap_overflows(ws.drop_first(), ws[0] as int, continuation, continuation)
    } else { wrap_overflows(ws.drop_first(), used + ws[0], max, continuation) },
{
    reveal_with_fuel(wrap_overflows, 1);
    let suffix = ws.drop_first();
    let next = used + ws[0];
    width_first(ws);
    if next > max {
        assert(first_overflow(ws, used, max, 0));
        let i = choose |i: int| first_overflow(ws, used, max, i);
        first_overflow_unique(ws, used, max, 0, i);
        assert(ws.skip(1) =~= suffix);
    } else if exists|i: int| first_overflow(ws, used, max, i) {
        let i = choose|i: int| first_overflow(ws, used, max, i);
        assert(i > 0);
        first_overflow_shift(ws, used, max, i - 1);
        assert(first_overflow(suffix, next, max, i - 1));
        let j = choose|j: int| first_overflow(suffix, next, max, j);
        first_overflow_unique(suffix, next, max, i - 1, j);
        assert(ws.skip(i + 1) =~= suffix.skip(j + 1));
    } else {
        assert(!(exists|j: int| first_overflow(suffix, next, max, j))) by {
            if exists|j: int| first_overflow(suffix, next, max, j) {
                let j = choose|j: int| first_overflow(suffix, next, max, j);
                first_overflow_shift(ws, used, max, j);
                assert(first_overflow(ws, used, max, j + 1));
            }
        }
    }
}

use crate::view::{RunMask, SelectedItem, SelectionRun};
use crate::lemmas_core::word_bit;
use vstd::set_lib::{set_int_range, lemma_int_range};

pub(crate) open spec fn run_distance(first: i32, reversed: bool, index: i32) -> int {
    let d = if reversed { first as int - index } else { index as int - first };
    if d < 0 { d + 0x1_0000_0000 } else { d }
}

pub(crate) proof fn distance_unique(first: i32, reversed: bool, a: i32, b: i32)
    ensures run_distance(first, reversed, a) == run_distance(first, reversed, b) ==> a == b,
{}

pub(crate) open spec fn removed_bit(bitmap: Seq<u64>, pos: int) -> bool {
    0 <= pos && pos / 64 < bitmap.len() && word_bit(bitmap[pos / 64], (pos % 64) as u32)
}

pub(crate) open spec fn live_positions(run: &RunMask) -> Set<int> {
    set_int_range(0, run.initial_len as int).filter(|p: int| !removed_bit(run.removed@, p))
}

pub(crate) open spec fn run_valid(run: &RunMask) -> bool {
    &&& run.initial_len <= 0x1_0000_0000int
    &&& run.first_order as int + run.initial_len <= i64::MAX
    &&& run.removed@.len() > 0 && run.initial_len > 0 ==> (run.initial_len as int - 1) / 64 < run.removed@.len()
    &&& live_positions(run).len() == run.len
}

pub(crate) open spec fn same_run(a: &RunMask, b: &RunMask) -> bool {
    a.first_index == b.first_index && a.reversed == b.reversed && a.first_order == b.first_order
        && a.initial_len == b.initial_len
}

pub(crate) proof fn empty_bitmap_run(run: &RunMask)
    requires run.removed@.len() == 0, run.len == run.initial_len, run.initial_len <= 0x1_0000_0000int,
        run.first_order as int + run.initial_len <= i64::MAX,
    ensures run_valid(run), live_positions(run) == set_int_range(0, run.initial_len as int),
{
    lemma_int_range(0, run.initial_len as int);
    assert(live_positions(run) =~= set_int_range(0, run.initial_len as int));
}

pub(crate) proof fn zeros_remove_nothing(bitmap: Seq<u64>)
    requires forall|i: int| 0 <= i < bitmap.len() ==> #[trigger] bitmap[i] == 0,
    ensures forall|p: int| !#[trigger] removed_bit(bitmap, p),
{
    assert forall|p: int| !#[trigger] removed_bit(bitmap, p) by {
        if 0 <= p && p / 64 < bitmap.len() {
            let k = (p % 64) as u32;
            assert((0u64 >> k) & 1 == 0) by (bit_vector);
        }
    }
}

pub(crate) proof fn remove_one_bit(before: Seq<u64>, after: Seq<u64>, p: int)
    requires 0 <= p, p / 64 < before.len(), after.len() == before.len(),
        forall|i: int| 0 <= i < after.len() && i != p / 64 ==> #[trigger] after[i] == before[i],
        forall|b: u32| b < 64 ==> #[trigger] word_bit(after[p / 64], b) ==
            if b == (p % 64) as u32 { true } else { word_bit(before[p / 64], b) },
    ensures forall|q: int| #[trigger] removed_bit(after, q) == (q == p || removed_bit(before, q)),
{
    assert forall|q: int| #[trigger] removed_bit(after, q) == (q == p || removed_bit(before, q)) by {
        if 0 <= q && q / 64 == p / 64 {
            vstd::arithmetic::div_mod::lemma_fundamental_div_mod(q, 64);
            vstd::arithmetic::div_mod::lemma_fundamental_div_mod(p, 64);
        }
    }
}

pub(crate) proof fn zero_run_is_empty(run: &RunMask)
    requires run_valid(run), run.len == 0,
    ensures live_positions(run).is_empty(),
{
    broadcast use vstd::set_lib::group_set_properties;
}

pub(crate) open spec fn run_selected<M>(run: &Option<SelectionRun<M>>, key: i32) -> Option<int> {
    match run {
        Some(active) => {
            let p = run_distance(active.mask.first_index, active.mask.reversed, key);
            if live_positions(&active.mask).contains(p) { Some(active.mask.first_order as int + p) } else { None }
        }
        None => None,
    }
}

pub(crate) open spec fn selected_order<M, T>(run: &Option<SelectionRun<M>>, singles: Map<i32, SelectedItem<T>>, key: i32) -> Option<int> {
    if run_selected(run, key).is_some() { run_selected(run, key) }
    else if singles.contains_key(key) { Some(singles[key].order as int) } else { None }
}

pub(crate) open spec fn selection_valid<M, T>(run: &Option<SelectionRun<M>>, singles: Map<i32, SelectedItem<T>>) -> bool {
    &&& (run.is_some() ==> run_valid(&run.unwrap().mask) && run.unwrap().mask.len > 0)
    &&& forall|key: i32| #[trigger] singles.contains_key(key) ==> run_selected(run, key).is_none()
}

pub(crate) proof fn selection_remove_run<M, T>(old: &Option<SelectionRun<M>>, new: &Option<SelectionRun<M>>,
    singles: Map<i32, SelectedItem<T>>, index: i32)
    requires selection_valid(old, singles), old.is_some(), run_selected(old, index).is_some(),
        match new {
            Some(active) => run_valid(&active.mask) && active.mask.len > 0 && same_run(&old.unwrap().mask, &active.mask)
                && live_positions(&active.mask) == live_positions(&old.unwrap().mask).remove(
                    run_distance(active.mask.first_index, active.mask.reversed, index)),
            None => live_positions(&old.unwrap().mask).len() == 1,
        },
    ensures selection_valid(new, singles),
        forall|key: i32| #[trigger] selected_order(new, singles, key) ==
            if key == index { None } else { selected_order(old, singles, key) },
{
    broadcast use vstd::set_lib::group_set_properties;
    let mask = &old.unwrap().mask;
    let p = run_distance(mask.first_index, mask.reversed, index);
    assert(!singles.contains_key(index));
    if new.is_none() {
        assert(live_positions(mask) =~= Set::empty().insert(p)) by {
            let singleton = Set::empty().insert(p);
            assert(singleton.subset_of(live_positions(mask)));
            vstd::set_lib::lemma_subset_equality(singleton, live_positions(mask));
        }
    }
    assert forall|key: i32| #[trigger] run_selected(new, key) ==
        if key == index { None } else { run_selected(old, key) } by {
        distance_unique(mask.first_index, mask.reversed, key, index);
    }
}

pub(crate) open spec fn selection_len<M, T>(run: &Option<SelectionRun<M>>, singles: Map<i32, SelectedItem<T>>) -> int {
    singles.len() + if let Some(active) = run { active.mask.len as int } else { 0 }
}

use crate::view::SelectionSource;

pub(crate) open spec fn from_run<T, M: SelectionSource<T>>(run: &SelectionRun<M>, index: i32, until: int) -> Option<SelectedItem<T>> {
    let p = run_distance(run.mask.first_index, run.mask.reversed, index);
    if p < until && live_positions(&run.mask).contains(p) {
        Some(SelectedItem { order: (run.mask.first_order as int + p) as i64, item: run.merger.source()[p].1 })
    } else { None }
}

pub(crate) open spec fn materialized_prefix<T, M: SelectionSource<T>>(run: &SelectionRun<M>, old: Map<i32, SelectedItem<T>>,
    result: Map<i32, SelectedItem<T>>, until: int) -> bool {
    forall |index: i32| #[trigger] result.get(index) == if from_run(run, index, until).is_some() {
        from_run(run, index, until)
    } else { old.get(index) }
}

pub(crate) proof fn materialize_skip<T, M: SelectionSource<T>>(run: &SelectionRun<M>, old: Map<i32, SelectedItem<T>>,
    result: Map<i32, SelectedItem<T>>, from: int, until: int)
    requires materialized_prefix(run, old, result, from), from <= until,
        forall |p: int| from <= p < until ==> !#[trigger] live_positions(&run.mask).contains(p),
    ensures materialized_prefix(run, old, result, until),
{
    assert forall |key: i32| #[trigger] result.get(key) == if from_run(run, key, until).is_some() {
        from_run(run, key, until)
    } else { old.get(key) } by {
        let p = run_distance(run.mask.first_index, run.mask.reversed, key);
        if from <= p < until { assert(!live_positions(&run.mask).contains(p)); }
        assert(from_run(run, key, until) == from_run(run, key, from));
    }
}

pub(crate) proof fn materialize_one<T, M: SelectionSource<T>>(run: &SelectionRun<M>, old: Map<i32, SelectedItem<T>>,
    before: Map<i32, SelectedItem<T>>, after: Map<i32, SelectedItem<T>>, p: int)
    requires materialized_prefix(run, old, before, p), live_positions(&run.mask).contains(p), run_valid(&run.mask),
        p < run.merger.source().len(), run_distance(run.mask.first_index, run.mask.reversed, run.merger.source()[p].0) == p,
        after == before.insert(run.merger.source()[p].0, SelectedItem {
            item: run.merger.source()[p].1, order: (run.mask.first_order as int + p) as i64,
        }),
    ensures materialized_prefix(run, old, after, p + 1),
{
    assert forall |index: i32| #[trigger] after.get(index) == if from_run(run, index, p + 1).is_some() {
        from_run(run, index, p + 1)
    } else { old.get(index) } by {
        distance_unique(run.mask.first_index, run.mask.reversed, index, run.merger.source()[p].0);
        assert(before.get(index) == if from_run(run, index, p).is_some() { from_run(run, index, p) } else { old.get(index) });
    }
}

use crate::view::SgrStyle;
use crate::lemmas_pterm::{digits_between, sgr_decimal, sgr_result, sgr_separator};

pub(crate) open spec fn empty_sgr() -> SgrStyle {
    SgrStyle { fg: -1i32, bg: -1i32, ul: -1i32, attr: 0 }
}

pub(crate) open spec fn sgr_assign(style: SgrStyle, target: i64, color: i32) -> SgrStyle {
    SgrStyle {
        fg: if target == 38 { color } else { style.fg },
        bg: if target == 48 { color } else { style.bg },
        ul: if target == 58 { color } else { style.ul },
        attr: style.attr,
    }
}

pub(crate) open spec fn sgr_channel(style: SgrStyle, target: i64) -> i32 {
    if target == 38 { style.fg } else if target == 48 { style.bg } else { style.ul }
}

pub(crate) open spec fn valid_sgr_state(mode: i32, target: i64) -> bool {
    (0 <= mode <= 2 || 10 <= mode <= 12) && (target == 38 || target == 48 || target == 58)
}

pub(crate) open spec fn sgr_flags(num: i64, sub: Option<i64>) -> (i32, i32) {
    match num {
        1 => (1, 0), 2 => (16, 0), 3 => (32, 0), 5 => (2, 0), 7 => (4, 0), 9 => (64, 0),
        22 => (0, 17), 23 => (0, 32), 24 => (0, (7i32 << 13) | 8),
        25 => (0, 2), 27 => (0, 4), 29 => (0, 64),
        4 => match sub {
            None => (8, 0), Some(0) => (0, (7i32 << 13) | 8),
            Some(n) => (8i32 | ((if 2 <= n <= 5 { (n - 1) as i32 } else { 0 }) << 13u32), 7i32 << 13),
        },
        _ => (0, 0),
    }
}

pub(crate) open spec fn sgr_transition(style: SgrStyle, mode: i32, target: i64, num: i64, sub: Option<i64>)
    -> (SgrStyle, i32, i64)
{
    let n = #[verifier::truncate] (num as i32);
    if mode == 1 { (style, if num == 2 { 10 } else if num == 5 { 2 } else { 0 }, target) }
    else if mode == 2 { (sgr_assign(style, target, n), 0, target) }
    else if mode == 10 { (sgr_assign(style, target, (1i32 << 24) | (n << 16)), 11, target) }
    else if mode == 11 || mode == 12 {
        (sgr_assign(style, target, sgr_channel(style, target) | if mode == 11 { n << 8 } else { n }),
            if mode == 11 { 12 } else { 0 }, target)
    } else if num == 38 || num == 48 || num == 58 { (style, 1, num) }
    else if num == 0 { (empty_sgr(), 0, target) }
    else if num == 39 || num == 49 || num == 59 { (sgr_assign(style, (num - 1) as i64, -1i32), 0, target) }
    else if 30 <= num <= 37 { (sgr_assign(style, 38, (num - 30) as i32), 0, target) }
    else if 40 <= num <= 47 { (sgr_assign(style, 48, (num - 40) as i32), 0, target) }
    else if 90 <= num <= 97 { (sgr_assign(style, 38, (num - 82) as i32), 0, target) }
    else if 100 <= num <= 107 { (sgr_assign(style, 48, (num - 92) as i32), 0, target) }
    else {
        let (set, clear) = sgr_flags(num, sub);
        (SgrStyle { attr: (style.attr & !clear) | set, ..style }, 0, target)
    }
}

pub(crate) open spec fn sgr_end(bytes: Seq<u8>, i: int) -> bool {
    0 <= i <= bytes.len()
    && (i == bytes.len() || sgr_separator(bytes[i]))
    && forall |j: int| 0 <= j < i ==> !sgr_separator(#[trigger] bytes[j])
}

pub(crate) open spec fn sgr_comp(bytes: Seq<u8>) -> (i64, Option<u8>, Seq<u8>) {
    let end = choose|i: int| sgr_end(bytes, i);
    (if end == 0 || !digits_between(bytes, 0, end) { -1i64 } else { sgr_decimal(bytes, end) },
     if end == bytes.len() { None } else { Some(bytes[end]) },
     bytes.skip(if end == bytes.len() { end } else { end + 1 }))
}

pub(crate) proof fn sgr_parse_exact(bytes: Seq<u8>, num: i64, sep: Option<u8>, rest: Seq<u8>)
    requires sgr_result(bytes, bytes.len() - rest.len() - if sep.is_some() { 1int } else { 0int }, num, sep, rest),
    ensures sgr_comp(bytes) == (num, sep, rest),
{
    let i = bytes.len() - rest.len() - if sep.is_some() { 1int } else { 0int };
    assert(sgr_end(bytes, i));
    let j = choose |j: int| sgr_end(bytes, j);
    if i < j { assert(sgr_separator(bytes[i])); }
    if j < i { assert(sgr_separator(bytes[j])); }
    if i == bytes.len() { assert(rest =~= bytes.skip(i)); }
}

pub(crate) proof fn sgr_end_exists(bytes: Seq<u8>)
    ensures exists|i: int| sgr_end(bytes, i),
    decreases bytes.len(),
{
    if bytes.len() == 0 || sgr_separator(bytes[0]) {
        assert(sgr_end(bytes, 0));
    } else {
        let tail = bytes.drop_first();
        sgr_end_exists(tail);
        let i = choose|i: int| sgr_end(tail, i);
        assert forall|j: int| 0 <= j < i + 1 implies !sgr_separator(#[trigger] bytes[j]) by {
            if j > 0 { assert(bytes[j] == tail[j - 1]); }
        }
        assert(sgr_end(bytes, i + 1));
    }
}

#[verifier::opaque]
pub(crate) open spec fn sgr_fold(bytes: Seq<u8>, style: SgrStyle, mode: i32, target: i64, seen: bool) -> SgrStyle
    decreases bytes.len(),
    via sgr_fold_decreases
{
    if bytes.len() == 0 {
        let base = if seen { style } else { empty_sgr() };
        if mode == 0 { base } else { sgr_assign(base, target, -1i32) }
    } else {
        let (num, sep, tail) = sgr_comp(bytes);
        if num == -1 { sgr_fold(tail, style, mode, target, seen) }
        else {
            let extra = mode == 0 && num == 4 && sep == Some(b':');
            let (sub, remainder) = if extra { (Some(sgr_comp(tail).0), sgr_comp(tail).2) } else { (None, tail) };
            let (next, next_mode, next_target) = sgr_transition(style, mode, target, num, sub);
            sgr_fold(remainder, next, next_mode, next_target, true)
        }
    }
}

#[verifier::decreases_by]
proof fn sgr_fold_decreases(bytes: Seq<u8>, style: SgrStyle, mode: i32, target: i64, seen: bool) {
    sgr_end_exists(bytes);
    let (_, _, tail) = sgr_comp(bytes);
    sgr_end_exists(tail);
}

pub(crate) proof fn sgr_fold_step(bytes: Seq<u8>, style: SgrStyle, mode: i32, target: i64, seen: bool)
    requires bytes.len() > 0,
    ensures {
        let (num, sep, tail) = sgr_comp(bytes);
        let extra = mode == 0 && num == 4 && sep == Some(b':');
        let (sub, remainder) = if extra { (Some(sgr_comp(tail).0), sgr_comp(tail).2) } else { (None, tail) };
        let (next, m, t) = sgr_transition(style, mode, target, num, sub);
        sgr_fold(bytes, style, mode, target, seen) == if num == -1 { sgr_fold(tail, style, mode, target, seen) }
            else { sgr_fold(remainder, next, m, t, true) }
    },
{
    sgr_end_exists(bytes);
    reveal_with_fuel(sgr_fold, 1);
}

use crate::lemmas_pterm::{ansi_span, before_ansi_action};
use crate::lemmas_ptext::decoded_count;
use crate::view::ColoredSpan;

#[verifier::opaque]
pub(crate) open spec fn ordered_spans<S>(spans: Seq<ColoredSpan<S>>, limit: int) -> bool {
    forall |i: int| 0 <= i < spans.len() ==> {
        let pair = (#[trigger] spans[i]).offset@;
        0 <= pair[0] <= pair[1] <= limit && (i == 0 || spans[i - 1].offset@[1] <= pair[0])
    }
}

pub(crate) proof fn widen_spans<S>(spans: Seq<ColoredSpan<S>>, begin: int, end: int)
    requires ordered_spans(spans, begin), begin <= end,
    ensures ordered_spans(spans, end),
{ reveal(ordered_spans); }

pub(crate) proof fn empty_spans<S>(spans: Seq<ColoredSpan<S>>)
    requires spans.len() == 0,
    ensures ordered_spans(spans, 0),
{ reveal(ordered_spans); }

pub(crate) proof fn decoded_nonnegative(text: Seq<u8>)
    ensures decoded_count(text) >= 0,
    decreases text.len(),
{
    if text.len() > 0 {
        let n = crate::lemmas_ptext::scalar_step(text);
        decoded_nonnegative(text.skip(n));
    }
}

pub(crate) proof fn span_opened<S>(old: Seq<ColoredSpan<S>>, new: Seq<ColoredSpan<S>>, at: int)
    requires 0 <= at, ordered_spans(old, at), new.len() == old.len() + 1,
        new.drop_last() == old, new.last().offset@[0] == at, new.last().offset@[1] == at,
    ensures ordered_spans(new, at),
{
    reveal(ordered_spans);
    assert forall |i: int| 0 <= i < new.len() implies {
        let pair = (#[trigger] new[i]).offset@;
        0 <= pair[0] <= pair[1] <= at && (i == 0 || new[i - 1].offset@[1] <= pair[0])
    } by {
        if i < old.len() { assert(new[i] == old[i]); }
        if i > 0 { assert(new[i - 1] == old[i - 1]); }
    }
}

pub(crate) proof fn span_closed<S>(old: Seq<ColoredSpan<S>>, new: Seq<ColoredSpan<S>>, end: int)
    requires ordered_spans(old, end), new.len() == old.len(), old.len() > 0,
        new.drop_last() == old.drop_last(), new.last().offset@[0] == old.last().offset@[0], new.last().offset@[1] == end,
    ensures ordered_spans(new, end),
{
    reveal(ordered_spans);
    assert forall |i: int| 0 <= i < new.len() implies {
        let pair = (#[trigger] new[i]).offset@;
        0 <= pair[0] <= pair[1] <= end && (i == 0 || new[i - 1].offset@[1] <= pair[0])
    } by {
        if i < old.len() - 1 { assert(new[i] == new.drop_last()[i] && old[i] == old.drop_last()[i]); }
        else { assert(new[i] == new.last() && old[i] == old.last()); }
        if i > 0 { assert(new[i - 1] == new.drop_last()[i - 1] && old[i - 1] == old.drop_last()[i - 1]); }
        assert(0 <= old[i].offset@[0] <= old[i].offset@[1] <= end);
    }
}

pub(crate) open spec fn trace_end(steps: Seq<(int,int)>) -> int {
    if steps.len() == 0 { 0 } else { steps.last().1 }
}

pub(crate) open spec fn trace_newline(bytes: Seq<u8>, a: int, b: int) -> bool {
    b == a + 1 && bytes[a] == b'\n'
}

pub(crate) open spec fn trace_is_step(bytes: Seq<u8>, steps: Seq<(int,int)>, i: int) -> bool {
    let from = if i == 0 { 0 } else { steps[i - 1].1 };
    let (a, b) = steps[i];
    &&& 0 <= from <= a < b <= bytes.len()
    &&& ansi_span(bytes.skip(from), a - from, b - from)
}

pub(crate) open spec fn ansi_trace(bytes: Seq<u8>, steps: Seq<(int, int)>) -> bool {
    0 <= trace_end(steps) <= bytes.len() && forall|i: int| 0 <= i < steps.len() ==> #[trigger] trace_is_step(bytes, steps, i)
}

#[verifier::opaque]
pub(crate) open spec fn trace_bytes(bytes: Seq<u8>, steps: Seq<(int,int)>) -> Seq<u8>
    decreases steps.len(),
{
    if steps.len() == 0 { Seq::empty() } else {
        let (a, b) = steps.last();
        let prefix = steps.drop_last();
        trace_bytes(bytes, prefix) + bytes.subrange(trace_end(prefix), a)
            + if trace_newline(bytes, a, b) { seq![b'\n'] } else { Seq::empty() }
    }
}

#[verifier::opaque]
pub(crate) open spec fn trace_runes(bytes: Seq<u8>, steps: Seq<(int,int)>) -> int
    decreases steps.len(),
{
    if steps.len() == 0 { 0 } else {
        let (a, b) = steps.last();
        let prefix = steps.drop_last();
        trace_runes(bytes, prefix) + decoded_count(bytes.subrange(trace_end(prefix), a))
            + if trace_newline(bytes, a, b) { 1int } else { 0int }
    }
}

pub(crate) proof fn ansi_initial(bytes: Seq<u8>)
    ensures ansi_trace(bytes, Seq::empty()), trace_runes(bytes, Seq::empty()) == 0, trace_bytes(bytes, Seq::empty()) == Seq::<u8>::empty(),
{
    reveal_with_fuel(trace_runes, 1);
    reveal_with_fuel(trace_bytes, 1);
}

pub(crate) proof fn trace_step(bytes: Seq<u8>, steps: Seq<(int,int)>, rest: Seq<u8>, a: int, b: int)
    requires ansi_trace(bytes, steps), rest == bytes.skip(trace_end(steps)),
        0 <= a < b <= rest.len(), ansi_span(rest, a, b),
    ensures {
        let from = trace_end(steps);
        let next = steps.push((from + a, from + b));
        let newline = trace_newline(rest, a, b);
        &&& ansi_trace(bytes, next)
        &&& bytes.skip(trace_end(next)) == rest.skip(b)
        &&& trace_bytes(bytes, next) == trace_bytes(bytes, steps) + rest.take(a) + if newline { seq![b'\n'] } else { Seq::empty() }
        &&& trace_runes(bytes, next) == trace_runes(bytes, steps) + decoded_count(rest.take(a)) + if newline { 1int } else { 0int }
    },
{
    reveal_with_fuel(trace_bytes, 1);
    reveal_with_fuel(trace_runes, 1);
    let from = trace_end(steps);
    let next = steps.push((from + a, from + b));
    assert(next.drop_last() =~= steps);
    assert(bytes.skip(from + b) =~= rest.skip(b));
    assert(bytes.subrange(from, from + a) =~= rest.take(a));
    assert(bytes[from + a] == rest[a]);
    assert forall |i: int| 0 <= i < next.len() implies #[trigger] trace_is_step(bytes, next, i) by {
        if i < steps.len() { assert(trace_is_step(bytes, steps, i)); }
        if i == steps.len() && i > 0 { assert(next[i - 1] == steps.last()); }
    }
}

use vstd::utf8::{valid_utf8, decode_utf8, encode_utf8};

pub(crate) open spec fn trace_fragments_valid(bytes: Seq<u8>, steps: Seq<(int,int)>) -> bool {
    forall |i: int| 0 <= i < steps.len() ==> valid_utf8(bytes.subrange(
        if i == 0 { 0 } else { steps[i - 1].1 }, (#[trigger] steps[i]).0))
}

proof fn decoded_valid(bytes: Seq<u8>)
    requires valid_utf8(bytes),
    ensures decoded_count(bytes) == decode_utf8(bytes).len(),
    decreases bytes.len(),
{
    use vstd::utf8::*;
    reveal(valid_utf8);
    reveal(decode_utf8);
    if bytes.len() > 0 {
        let n = length_of_first_scalar(bytes);
        assert(bytes.skip(n) =~= pop_first_scalar(bytes));
        decoded_valid(pop_first_scalar(bytes));
    }
}

proof fn decoded_concat(a: Seq<u8>, b: Seq<u8>)
    requires valid_utf8(a), valid_utf8(b),
    ensures valid_utf8(a + b), decoded_count(a + b) == decoded_count(a) + decoded_count(b),
{
    use vstd::utf8::*;
    valid_utf8_concat(a, b);
    decoded_valid(a);
    decoded_valid(b);
    decoded_valid(a + b);
    let x = decode_utf8(a);
    let y = decode_utf8(b);
    decode_utf8_encode_utf8(a);
    decode_utf8_encode_utf8(b);
    encode_utf8_concat(x, y);
    encode_utf8_decode_utf8(x + y);
    assert(encode_utf8(x + y) == a + b);
}

proof fn decoded_trace(bytes: Seq<u8>, steps: Seq<(int,int)>)
    requires trace_fragments_valid(bytes, steps),
    ensures valid_utf8(trace_bytes(bytes, steps)), decoded_count(trace_bytes(bytes, steps)) == trace_runes(bytes, steps),
    decreases steps.len(),
{
    reveal_with_fuel(trace_bytes, 1);
    reveal_with_fuel(trace_runes, 1);
    if steps.len() > 0 {
        let prev = steps.drop_last();
        assert forall |i: int| 0 <= i < prev.len() implies valid_utf8(bytes.subrange(
            if i == 0 { 0 } else { prev[i - 1].1 }, (#[trigger] prev[i]).0)) by {
            assert(prev[i] == steps[i]);
            if i > 0 { assert(prev[i - 1] == steps[i - 1]); }
        }
        decoded_trace(bytes, prev);
        let (a,b) = steps.last();
        let part = bytes.subrange(trace_end(prev), a);
        let next = trace_bytes(bytes, prev) + part;
        if prev.len() > 0 { assert(prev.last() == steps[steps.len() - 2]); }
        assert(steps[steps.len() - 1] == (a,b));
        decoded_concat(trace_bytes(bytes, prev), part);
        let lf = seq![b'\n'];
        if trace_newline(bytes, a, b) {
            valid_lf(lf);
            decoded_concat(next, lf);
        } else { assert(next + Seq::<u8>::empty() =~= next); }
    } else { reveal(valid_utf8); }
}

proof fn valid_lf(lf: Seq<u8>)
    requires lf == seq![b'\n'],
    ensures valid_utf8(lf), decoded_count(lf) == 1,
{
    reveal_with_fuel(valid_utf8, 2);
    reveal_with_fuel(decoded_count, 2);
    assert(crate::lemmas_ptext::scalar_step(lf) == 1);
    assert(lf.skip(1) =~= Seq::<u8>::empty());
    assert(vstd::utf8::pop_first_scalar(lf) =~= Seq::<u8>::empty());
}

// Newline is a scanner event but not a removed escape. Offsets count the
// decoded fragments: invalid UTF-8 fragments can join across a removed frame.
pub(crate) open spec fn ansi_extracted<S>(input: Seq<u8>, output: Seq<u8>, spans: Seq<ColoredSpan<S>>) -> bool {
    exists|steps: Seq<(int,int)>| #![trigger ansi_trace(input, steps)] {
        let tail = input.skip(trace_end(steps));
        &&& ansi_trace(input, steps)
        &&& before_ansi_action(tail, tail.len() as int)
        &&& output == trace_bytes(input, steps) + tail
        &&& ordered_spans(spans, trace_runes(input, steps) + decoded_count(tail))
        &&& (trace_fragments_valid(input, steps) && valid_utf8(tail) ==>
            valid_utf8(output) && ordered_spans(spans, decoded_count(output)))
    }
}

pub(crate) proof fn extracted_witness<S>(input: Seq<u8>, output: Option<Vec<u8>>, spans: Seq<ColoredSpan<S>>, steps: Seq<(int,int)>)
    requires ansi_trace(input, steps),
        before_ansi_action(input.skip(trace_end(steps)), input.len() - trace_end(steps)),
        output.is_some() ==> output.unwrap()@ == trace_bytes(input, steps) + input.skip(trace_end(steps)),
        output.is_none() ==> steps.len() == 0,
        ordered_spans(spans, trace_runes(input, steps) + decoded_count(input.skip(trace_end(steps)))),
    ensures ansi_extracted(input, if output.is_some() { output.unwrap()@ } else { input }, spans),
{
    if output.is_none() {
        reveal_with_fuel(trace_bytes, 1);
        assert(input =~= trace_bytes(input, steps) + input.skip(trace_end(steps)));
    }
    let tail = input.skip(trace_end(steps));
    if trace_fragments_valid(input, steps) && valid_utf8(tail) {
        decoded_trace(input, steps);
        decoded_concat(trace_bytes(input, steps), tail);
    }
}

pub(crate) open spec fn ansi_stripped(input: Seq<u8>, output: Seq<u8>) -> bool {
    exists|steps: Seq<(int,int)>| #![trigger ansi_trace(input, steps)] {
        let tail = input.skip(trace_end(steps));
        &&& ansi_trace(input, steps)
        &&& before_ansi_action(tail, tail.len() as int)
        &&& output == trace_bytes(input, steps) + tail
    }
}

pub(crate) proof fn strip_complete(input: Seq<u8>, steps: Seq<(int,int)>)
    requires ansi_trace(input, steps),
        before_ansi_action(input.skip(trace_end(steps)), input.len() - trace_end(steps)),
    ensures ansi_stripped(input, trace_bytes(input, steps) + input.skip(trace_end(steps))),
{}

pub(crate) open spec fn trim_budget(width: i32, ellipsis: i32) -> int {
    max(0, width as int - ellipsis)
}

#[verifier::opaque]
pub(crate) open spec fn trim_width(q: Seq<(usize,i32)>) -> int
    decreases q.len(),
{
    if q.len() == 0 { 0 } else { q[0].1 as int + trim_width(q.drop_first()) }
}

#[verifier::opaque]
pub(crate) open spec fn trim_len(q: Seq<(usize,i32)>) -> int
    decreases q.len(),
{
    if q.len() == 0 { 0 } else { q[0].0 as int + trim_len(q.drop_first()) }
}

pub(crate) open spec fn trim_sizes(q: Seq<(usize,i32)>) -> bool {
    forall |i: int| 0 <= i < q.len() ==> (#[trigger] q[i]).1 >= 0
}

pub(crate) proof fn trim_sum_step(q: Seq<(usize,i32)>)
    requires q.len() > 0,
    ensures trim_width(q) == q[0].1 + trim_width(q.drop_first()), trim_len(q) == q[0].0 + trim_len(q.drop_first()),
{
    reveal_with_fuel(trim_width, 1);
    reveal_with_fuel(trim_len, 1);
}

pub(crate) proof fn trim_nonnegative(q: Seq<(usize,i32)>)
    requires trim_sizes(q),
    ensures trim_width(q) >= 0, trim_len(q) >= 0,
    decreases q.len(),
{
    reveal_with_fuel(trim_width, 1);
    reveal_with_fuel(trim_len, 1);
    if q.len() > 0 {
        let r = q.drop_first();
        assert forall|i: int| 0 <= i < r.len() implies (#[trigger] r[i]).1 >= 0 by {
            assert(r[i] == q[i + 1]);
        }
        trim_nonnegative(r);
    }
}

pub(crate) open spec fn trim_queue_progress(old: Seq<(usize,i32)>, new: Seq<(usize,i32)>, width: int, skip: int,
    limit: int, adjusted: int, trimmed: int) -> bool {
    let count = old.len() - new.len();
    &&& 0 <= count <= old.len()
    &&& new == old.skip(count)
    &&& adjusted == width - trim_width(old.take(count))
    &&& trimmed == skip + trim_len(old.take(count))
    &&& forall |i: int| 0 <= i < count ==> width - #[trigger] trim_width(old.take(i)) > limit
}

pub(crate) open spec fn trim_queue_cut(old: Seq<(usize,i32)>, new: Seq<(usize,i32)>, width: int, skip: int,
    limit: int, out: (i32,usize)) -> bool {
    trim_queue_progress(old, new, width, skip, limit, out.0 as int, out.1 as int)
        && (new.len() == 0 || out.0 <= limit)
}

pub(crate) proof fn trim_queue_start(q: Seq<(usize,i32)>, width: int, skip: int, limit: int)
    ensures trim_queue_progress(q, q, width, skip, limit, width, skip),
{
    reveal_with_fuel(trim_width, 1);
    reveal_with_fuel(trim_len, 1);
    assert(q.skip(0) =~= q);
}

proof fn trim_extend(q: Seq<(usize,i32)>, n: int)
    requires 0 <= n < q.len(),
    ensures trim_width(q.take(n + 1)) == trim_width(q.take(n)) + q[n].1,
        trim_len(q.take(n + 1)) == trim_len(q.take(n)) + q[n].0,
    decreases n,
{
    trim_sum_step(q.take(n + 1));
    assert(q.take(n + 1)[0] == q[0]);
    if n > 0 {
        let tail = q.drop_first();
        trim_sum_step(q.take(n));
        assert(q.take(n)[0] == q[0] && tail[n - 1] == q[n]);
        trim_extend(tail, n - 1);
        assert(q.take(n).drop_first() =~= tail.take(n - 1));
        assert(q.take(n + 1).drop_first() =~= tail.take(n));
    } else {
        reveal_with_fuel(trim_width, 1);
        reveal_with_fuel(trim_len, 1);
    }
}

pub(crate) proof fn trim_queue_step(old: Seq<(usize,i32)>, new: Seq<(usize,i32)>, width: int, skip: int,
    limit: int, adjusted: int, trimmed: int)
    requires trim_queue_progress(old, new, width, skip, limit, adjusted, trimmed),
        new.len() > 0, adjusted > limit, trim_sizes(new),
    ensures trim_queue_progress(old, new.drop_first(), width, skip, limit, adjusted - new[0].1, trimmed + new[0].0),
        trim_sizes(new.drop_first()),
{
    let n = old.len() - new.len();
    let tail = new.drop_first();
    assert(tail =~= old.skip(n + 1));
    trim_extend(old, n);
    assert forall|i: int| 0 <= i < tail.len() implies (#[trigger] tail[i]).1 >= 0 by {
        assert(tail[i] == new[i + 1]);
    }
}

pub(crate) open spec fn contained_axis(parent: int, end: int, origin: int, extent: int) -> bool {
    parent <= origin <= origin + extent <= end
}

pub(crate) open spec fn adjoining_bands(origin: int, end: int, a: int, width_a: int, b: int, width_b: int) -> bool {
    &&& contained_axis(origin, end, a, width_a)
    &&& contained_axis(origin, end, b, width_b)
    &&& a + width_a <= b || b + width_b <= a
}

use crate::view::PageGeometry;

pub(crate) open spec fn edge_position(offset: int, forward: bool, n: int) -> int {
    if forward { offset + n } else { offset - n }
}

pub(crate) open spec fn edge_prefix(measured: Seq<i32>, offset: int, geometry: PageGeometry, forward: bool) -> bool {
    &&& forall|i: int| 0 <= i < measured.len() ==> 0 <= #[trigger] edge_position(offset, forward, i) < geometry.count
    &&& forall|i: int| 1 <= i < measured.len() ==> #[trigger] page_rows(measured, 0, 1, i) < geometry.height
}

pub(crate) open spec fn edge_end(measured: Seq<i32>, offset: int, geometry: PageGeometry, forward: bool, edge: int) -> bool {
    let n = measured.len() as int;
    let rows = page_rows(measured, 0, 1, n);
    &&& edge_prefix(measured, offset, geometry, forward)
    &&& if n > 0 && rows >= geometry.height {
        edge == edge_position(offset, forward, n - 1) + if !forward && rows > geometry.height { 1int } else { 0int }
    } else {
        edge == edge_position(offset, forward, n) && !(0 <= edge < geometry.count)
    }
}

pub(crate) open spec fn page_edge(offset: int, geometry: PageGeometry, forward: bool, edge: int) -> bool {
    exists |m: Seq<i32>| #[trigger] edge_end(m, offset, geometry, forward, edge)
}

pub(crate) proof fn edge_start(m: Seq<i32>, height: int)
    requires m.len() == 0,
    ensures page_rows(m, 0, 1, 0) == 0,
{ reveal_with_fuel(page_rows, 1); }

proof fn page_rows_push(m: Seq<i32>, line: i32, i: int)
    requires 0 <= i <= m.len(),
    ensures page_rows(m.push(line), 0, 1, i) == page_rows(m, 0, 1, i),
    decreases i,
{
    reveal_with_fuel(page_rows, 1);
    if i > 0 { page_rows_push(m, line, i - 1); }
}

pub(crate) proof fn edge_step(m: Seq<i32>, lines: i32, offset: int, geo: PageGeometry, forward: bool)
    requires edge_prefix(m, offset, geo, forward), 0 <= edge_position(offset, forward, m.len() as int) < geo.count,
        m.len() == 0 || page_rows(m, 0, 1, m.len() as int) < geo.height,
    ensures edge_prefix(m.push(lines), offset, geo, forward),
        page_rows(m.push(lines), 0, 1, m.len() as int + 1) == page_rows(m, 0, 1, m.len() as int) + lines,
{
    let next = m.push(lines);
    assert forall|i: int| 1 <= i < next.len() implies #[trigger] page_rows(next, 0, 1, i) < geo.height by {
        page_rows_push(m, lines, i);
    }
    page_rows_push(m, lines, m.len() as int);
    page_rows_step(next, 0, 1, m.len() as int);
}

pub(crate) proof fn edge_stop(m: Seq<i32>, offset: int, geo: PageGeometry, forward: bool, edge: int)
    requires edge_end(m, offset, geo, forward, edge),
    ensures page_edge(offset, geo, forward, edge),
{}

pub(crate) open spec fn strict_ends(ends: Seq<usize>, len: int) -> bool {
    (forall |i: int| 0 <= i < ends.len() ==> #[trigger] ends[i] < len)
        && (forall |i: int| 1 <= i < ends.len() ==> ends[i - 1] < #[trigger] ends[i])
}

pub(crate) open spec fn record_ranges(ends: Seq<usize>) -> Seq<(usize, usize)> {
    Seq::new(ends.len(), |i: int| (if i == 0 { 0 } else { (ends[i - 1] + 1) as usize }, ends[i]))
}

pub(crate) open spec fn record_frontier(whole: Seq<usize>, rest: Seq<usize>, slots: Seq<(usize, usize)>, start: int) -> bool {
    &&& slots.len() <= whole.len()
    &&& rest.len() + slots.len() == whole.len()
    &&& rest == whole.skip(slots.len() as int)
    &&& slots == record_ranges(whole.take(slots.len() as int))
    &&& start == if slots.len() == 0 { 0int } else { whole[slots.len() - 1] as int + 1 }
}

pub(crate) proof fn records_start(whole: Seq<usize>, slots: Seq<(usize, usize)>)
    requires slots.len() == 0,
    ensures record_frontier(whole, whole, slots, 0),
{
    assert(whole.skip(0) =~= whole);
    assert(slots =~= record_ranges(whole.take(0)));
}

pub(crate) proof fn records_advance(whole: Seq<usize>, rest: Seq<usize>, slots: Seq<(usize, usize)>, start: int)
    requires 0 < slots.len() <= whole.len(),
        record_frontier(whole, whole.skip(slots.len() - 1), slots.drop_last(), slots.last().0 as int),
        rest == whole.skip(slots.len() - 1).drop_first(), slots.last().1 == whole[slots.len() - 1],
        start == slots.last().1 as int + 1,
    ensures record_frontier(whole, rest, slots, start),
{
    assert(rest =~= whole.skip(slots.len() as int));
    let n = slots.len() as int;
    let before = slots.drop_last();
    assert forall|i: int| 0 <= i < n implies #[trigger] slots[i] == record_ranges(whole.take(n))[i] by {
        if i < n - 1 {
            assert(slots[i] == before[i]);
            assert(before[i] == record_ranges(whole.take(n - 1))[i]);
        } else {
            assert(slots[i] == slots.last());
        }
    }
    assert(slots =~= record_ranges(whole.take(n)));
}

}
