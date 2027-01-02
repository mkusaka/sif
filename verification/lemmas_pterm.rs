use vstd::prelude::*;

verus! {

pub open spec fn digit(b: u8) -> bool { b'0' <= b <= b'9' }

use crate::screen::ColorCell;

pub ghost struct Field {
    pub text: Seq<u8>,
    pub begin: usize,
    pub end: usize,
    pub prefix: i32,
    pub len: usize,
}

#[verifier::opaque]
pub open spec fn field_prefix(fields: Seq<Field>, n: int, initial: i32) -> i32
    decreases n,
{
    if n <= 0 { initial } else {
        vstd::wrapping::i32_specs::wrapping_add(field_prefix(fields.drop_last(), n - 1, initial), fields[n - 1].len as i32)
    }
}

pub proof fn field_prefix_push(fields: Seq<Field>, first: i32)
    requires fields.len() > 0,
    ensures field_prefix(fields, fields.len() as int, first) ==
        vstd::wrapping::i32_specs::wrapping_add(
            field_prefix(fields.drop_last(), fields.len() - 1, first), fields.last().len as i32),
{
    reveal_with_fuel(field_prefix, 1);
}

pub proof fn fields_initial(fields: Seq<Field>, text: Seq<u8>, start: int)
    requires fields.len() == 0, 0 <= start <= text.len(),
    ensures awk_tokens(fields, text, start, start), field_prefix(fields, 0, start as i32) == start as i32,
{
    reveal_with_fuel(field_prefix, 1);
    reveal(fields_partition);
}

pub open spec fn ordered_ends(ends: Seq<usize>, lo: int, hi: int) -> bool {
    (forall|i: int| 0 <= i < ends.len() ==> lo <= #[trigger] ends[i] <= hi)
        && (forall|i: int, j: int| 0 <= i < j < ends.len() ==> #[trigger] ends[i] <= #[trigger] ends[j])
}

pub open spec fn offset_split_prefix(fields: Seq<Field>, rest: Seq<usize>, ends: Seq<usize>) -> bool {
    fields.len() + rest.len() == ends.len() && ends.skip(fields.len() as int) == rest
        && (forall|i: int| 0 <= i < fields.len() ==> (#[trigger] fields[i]).end == ends[i])
}

pub proof fn offset_split_link(fields: Seq<Field>, rest: Seq<usize>, ends: Seq<usize>)
    requires fields.len() > 0, offset_split_prefix(fields.drop_last(), ends.skip(fields.len() - 1), ends),
        fields.len() <= ends.len(), fields.last().end == ends[fields.len() - 1],
        rest == ends.skip(fields.len() - 1).skip(1),
    ensures offset_split_prefix(fields, rest, ends),
{
    assert(ends.skip(fields.len() - 1).skip(1) =~= ends.skip(fields.len() as int));
    assert forall|i: int| 0 <= i < fields.len() implies (#[trigger] fields[i]).end == ends[i] by {
        if i < fields.len() - 1 { assert(fields[i] == fields.drop_last()[i]); }
    }
}

#[verifier::opaque]
pub open spec fn fields_partition(fields: Seq<Field>, text: Seq<u8>, start: int, end: int) -> bool {
    0 <= start <= end <= text.len()
    && (if fields.len() == 0 { end == start } else { fields.last().end == end })
    && (forall|i: int| 0 <= i < fields.len() ==> {
        let f = #[trigger] fields[i];
        start <= f.begin <= f.end <= end && f.text == text.subrange(f.begin as int, f.end as int)
            && f.begin == (if i == 0 { start } else { fields[i - 1].end as int })
            && f.prefix == field_prefix(fields.take(i), i, start as i32)
    })
}

#[verifier::opaque]
pub open spec fn awk_field(f: Field, text: Seq<u8>, start: int) -> bool {
    f.begin < f.end && (f.begin != start ==> awk_boundary(text, f.begin as int))
        && (f.end < text.len() ==> awk_boundary(text, f.end as int))
        && (forall|j: int| f.begin < j < f.end ==> !(#[trigger] awk_boundary(text, j)))
}

pub open spec fn awk_tokens(fields: Seq<Field>, text: Seq<u8>, start: int, end: int) -> bool {
    fields_partition(fields, text, start, end)
        && (forall|i: int| 0 <= i < fields.len() ==> awk_field(#[trigger] fields[i], text, start))
}

pub proof fn partition_end(fields: Seq<Field>, text: Seq<u8>, start: int, end: int)
    requires fields_partition(fields, text, start, end),
    ensures 0 <= start <= end <= text.len(),
        if fields.len() == 0 { end == start } else { fields.last().end == end },
{
    reveal(fields_partition);
}

pub proof fn fields_extend(fields: Seq<Field>, text: Seq<u8>, start: int, begin: int, end: int)
    requires fields.len() > 0, fields_partition(fields.drop_last(), text, start, begin),
        begin <= end <= text.len(), fields.last().begin == begin, fields.last().end == end,
        fields.last().prefix == field_prefix(fields.drop_last(), fields.len() - 1, start as i32),
        fields.last().text == text.subrange(begin, end),
    ensures fields_partition(fields, text, start, end),
{
    reveal(fields_partition);
    assert forall|i: int| 0 <= i < fields.len() implies {
        let f = #[trigger] fields[i];
        start <= f.begin <= f.end <= end && f.text == text.subrange(f.begin as int, f.end as int)
            && f.begin == (if i == 0 { start } else { fields[i - 1].end as int })
            && f.prefix == field_prefix(fields.take(i), i, start as i32)
    } by {
        if i < fields.len() - 1 {
            assert(fields[i] == fields.drop_last()[i]);
            assert(fields.take(i) =~= fields.drop_last().take(i));
        } else {
            assert(fields.take(i) =~= fields.drop_last());
        }
    }
}

pub proof fn awk_field_end(f: Field, text: Seq<u8>, start: int)
    requires awk_field(f, text, start), f.end < text.len(),
    ensures awk_boundary(text, f.end as int),
{
    reveal(awk_field);
}

pub proof fn awk_make_field(f: Field, text: Seq<u8>, start: int)
    requires f.begin < f.end, f.begin != start ==> awk_boundary(text, f.begin as int),
        f.end < text.len() ==> awk_boundary(text, f.end as int),
        forall|j: int| f.begin < j < f.end ==> !(#[trigger] awk_boundary(text, j)),
    ensures awk_field(f, text, start),
{
    reveal(awk_field);
}

#[verifier::spinoff_prover]
pub proof fn awk_tokens_extend(fields: Seq<Field>, text: Seq<u8>, start: int, begin: int, end: int)
    requires fields.len() > 0, awk_tokens(fields.drop_last(), text, start, begin),
        begin < end <= text.len(), fields.last().begin == begin, fields.last().end == end,
        fields.last().prefix == field_prefix(fields.drop_last(), fields.len() - 1, start as i32),
        fields.last().text == text.subrange(begin, end),
        end < text.len() ==> awk_boundary(text, end),
        forall|j: int| begin < j < end ==> !(#[trigger] awk_boundary(text, j)),
    ensures awk_tokens(fields, text, start, end),
{
    fields_extend(fields, text, start, begin, end);
    assert(awk_field(fields.last(), text, start)) by {
        let prior = fields.drop_last();
        partition_end(prior, text, start, begin);
        if start < begin {
            assert(prior.len() > 0 && prior.last().end == begin);
            assert(awk_field(prior[prior.len() - 1], text, start));
            awk_field_end(prior.last(), text, start);
        }
        awk_make_field(fields.last(), text, start);
    };
    assert forall|i: int| 0 <= i < fields.len() implies awk_field(#[trigger] fields[i], text, start) by {
        if i < fields.len() - 1 { assert(fields[i] == fields.drop_last()[i]); }
    }
}

pub(crate) open spec fn color_same(a: ColorCell, b: ColorCell) -> bool {
    a.ansi == b.ansi && a.matched == b.matched && a.nth == b.nth && a.bg == b.bg
}

pub(crate) open spec fn color_active(c: ColorCell) -> bool {
    c.ansi.is_some() || c.matched || c.nth
}

pub(crate) open spec fn color_mark_property(a: ColorCell, b: ColorCell, is_match: bool, inside: bool) -> bool {
    a.ansi == b.ansi && a.bg == b.bg && a.matched == (b.matched || is_match && inside)
        && a.nth == (b.nth || !is_match && inside)
}

pub open spec fn mark_covers(ranges: Seq<[i32; 2]>, n: int, p: int) -> bool {
    exists|j: int| 0 <= j < n && (#[trigger] ranges[j])@[0] <= p < ranges[j]@[1]
}

pub proof fn mark_covers_extend(ranges: Seq<[i32; 2]>, n: int, p: int)
    requires 0 <= n < ranges.len(),
    ensures mark_covers(ranges, n + 1, p) == (mark_covers(ranges, n, p) || ranges[n]@[0] <= p < ranges[n]@[1]),
{
    if mark_covers(ranges, n + 1, p) {
        let j = choose|j: int| 0 <= j < n + 1 && (#[trigger] ranges[j])@[0] <= p < ranges[j]@[1];
        if j < n { assert(mark_covers(ranges, n, p)); }
    } else if mark_covers(ranges, n, p) {
        let j = choose|j: int| 0 <= j < n && (#[trigger] ranges[j])@[0] <= p < ranges[j]@[1];
        assert(ranges[j]@[0] <= p < ranges[j]@[1]);
    }
}

pub open spec fn painted(spans: Seq<(usize, usize)>, p: int) -> bool {
    exists|i: int| 0 <= i < spans.len() && (#[trigger] spans[i]).0 <= p < spans[i].1
}

pub(crate) open spec fn color_partition(spans: Seq<(usize, usize)>, cells: Seq<ColorCell>, end: int) -> bool {
    (forall|i: int| 0 <= i < spans.len() ==> (#[trigger] spans[i]).0 < spans[i].1 <= end)
    && (forall|i: int, j: int| 0 <= i < j < spans.len() ==> (#[trigger] spans[i]).1 <= (#[trigger] spans[j]).0)
    && (forall|p: int| 0 <= p < end ==> (#[trigger] painted(spans, p)) == color_active(cells[p]))
}

pub(crate) proof fn color_partition_extend(spans: Seq<(usize, usize)>, cells: Seq<ColorCell>,
    start: int, end: int, c: ColorCell)
    requires 0 <= start <= end <= usize::MAX, end <= cells.len(),
        color_partition(spans, cells, start),
        forall|p: int| start <= p < end ==> color_same(#[trigger] cells[p], c),
    ensures color_partition(if start < end && color_active(c) { spans.push((start as usize, end as usize)) }
        else { spans }, cells, end),
{
    let added = start < end && color_active(c);
    let next = if added { spans.push((start as usize, end as usize)) } else { spans };
    assert forall|p: int| 0 <= p < end implies (#[trigger] painted(next, p)) == color_active(cells[p]) by {
        if p < start {
            if painted(next, p) {
                let i = choose|i: int| 0 <= i < next.len() && (#[trigger] next[i]).0 <= p < next[i].1;
                assert(i < spans.len() && spans[i] == next[i]);
                assert(painted(spans, p));
            } else if painted(spans, p) {
                let i = choose|i: int| 0 <= i < spans.len() && (#[trigger] spans[i]).0 <= p < spans[i].1;
                assert(next[i] == spans[i]);
            }
        } else {
            assert(color_same(cells[p], c));
            if added {
                assert(next[spans.len() as int] == (start as usize, end as usize));
            } else if painted(next, p) {
                let i = choose|i: int| 0 <= i < next.len() && (#[trigger] next[i]).0 <= p < next[i].1;
                assert(spans[i].1 <= start);
            }
        }
    }
}

pub proof fn positive_divisor_remainder(x: int, d: int)
    requires d > 0,
    ensures {
        let r = vstd::arithmetic::div_mod::rust_rem(x, d);
        -d < r < d && (if r < 0 { r + d } else { r }) == x % d
    },
{
    use vstd::arithmetic::div_mod::{lemma_fundamental_div_mod, lemma_fundamental_div_mod_converse_mod, lemma_mod_bound};
    lemma_mod_bound(x, d);
    if x == 0 { lemma_fundamental_div_mod_converse_mod(0, d, 0, 0); }
    if x < 0 {
        let r = (-x) % d;
        let q = (-x) / d;
        lemma_fundamental_div_mod(-x, d);
        lemma_mod_bound(-x, d);
        if r == 0 {
            assert(x == -q * d) by (nonlinear_arith) requires -x == d * q;
            lemma_fundamental_div_mod_converse_mod(x, d, -q, 0);
        } else {
            assert(x == (-q - 1) * d + (d - r)) by (nonlinear_arith) requires -x == d * q + r;
            lemma_fundamental_div_mod_converse_mod(x, d, -q - 1, d - r);
        }
    }
}

#[verifier::opaque]
pub open spec fn preview_addends(parts: Seq<(bool, i64)>, n: int) -> i64
    decreases n,
{
    if n <= 0 { -1i64 } else {
        vstd::wrapping::i64_specs::wrapping_add(preview_addends(parts, n - 1), parts[n - 1].1)
    }
}

pub open spec fn preview_expression_value(parts: Seq<(bool, i64)>, value: (i64, Option<i64>), n: int) -> bool {
    0 <= n <= parts.len() && (forall|i: int| 0 <= i < n ==> !(#[trigger] parts[i]).0)
        && value.0 == preview_addends(parts, n)
        && match value.1 {
            None => n == parts.len(),
            Some(denom) => n < parts.len() && parts[n] == (true, denom),
        }
}

pub open spec fn preview_prefix(parts: Seq<(bool, i64)>, rest: Seq<(bool, i64)>, base: i64) -> bool {
    let n = parts.len() - rest.len();
    0 <= n <= parts.len() && rest == parts.skip(n)
        && (forall|i: int| 0 <= i < n ==> !(#[trigger] parts[i]).0)
        && base == preview_addends(parts, n)
}

pub proof fn preview_prefix_advance(parts: Seq<(bool, i64)>, rest: Seq<(bool, i64)>, base: i64, n: i64)
    requires preview_prefix(parts, rest, base), rest.len() > 0, rest[0] == (false, n),
    ensures preview_prefix(parts, rest.skip(1), vstd::wrapping::i64_specs::wrapping_add(base, n)),
{
    let consumed = parts.len() - rest.len();
    assert(rest.skip(1) =~= parts.skip(consumed + 1));
    assert(parts[consumed] == rest[0]);
    reveal_with_fuel(preview_addends, 1);
}

pub open spec fn space_total(s: (i128, i128, i128, i128)) -> int {
    s.0 as int + s.1 + s.2 + s.3
}

pub open spec fn scaled_space(room: int, total: int, part: int) -> int {
    let room = vstd::math::max(0, room);
    if total <= room { part } else { room * part / total }
}

#[verifier::nonlinear]
pub proof fn scaled_space_fits(room: int, s: (i128, i128, i128, i128))
    requires 0 <= room < space_total(s), 0 <= s.0, 0 <= s.1, 0 <= s.2, 0 <= s.3,
    ensures {
        let d = space_total(s);
        let (a, b, c, e) = (room * s.0 / d, room * s.1 / d, room * s.2 / d, room * s.3 / d);
        0 <= a && 0 <= b && 0 <= c && 0 <= e && a + b + c + e <= room
    },
{
    use vstd::arithmetic::div_mod::{lemma_fundamental_div_mod, lemma_div_pos_is_pos};
    let d = space_total(s);
    let (a, b, c, e) = (room * s.0, room * s.1, room * s.2, room * s.3);
    lemma_fundamental_div_mod(a, d);
    lemma_fundamental_div_mod(b, d);
    lemma_fundamental_div_mod(c, d);
    lemma_fundamental_div_mod(e, d);
    lemma_div_pos_is_pos(a, d);
    lemma_div_pos_is_pos(b, d);
    lemma_div_pos_is_pos(c, d);
    lemma_div_pos_is_pos(e, d);
    assert((a / d + b / d + c / d + e / d) * d <= room * d);
}

pub open spec fn list_cursor(cursor: int, count: int) -> int {
    vstd::math::max(0, vstd::math::min(cursor, vstd::math::max(0, count - 1)))
}

pub open spec fn awk_white(b: u8) -> bool { b == b' ' || b == b'\t' || b == b'\n' }

pub open spec fn awk_boundary(s: Seq<u8>, i: int) -> bool {
    awk_white(s[i - 1]) && !awk_white(s[i])
}

pub open spec fn rune_sep<const AWK: bool>(c: char, sep: char) -> bool {
    if AWK { c == ' ' || c == '\t' || c == '\n' } else { c == sep }
}

pub open spec fn rune_cut<const AWK: bool>(s: Seq<char>, sep: char, at: int) -> bool {
    rune_sep::<AWK>(s[at - 1], sep) && (!AWK || !rune_sep::<true>(s[at], ' '))
}

pub open spec fn rune_leading<const AWK: bool>(s: Seq<char>, start: int) -> bool {
    0 <= start <= s.len() && if AWK {
        (forall|i: int| 0 <= i < start ==> rune_sep::<true>(#[trigger] s[i], ' '))
            && (start < s.len() ==> !rune_sep::<true>(s[start], ' '))
    } else { start == 0 }
}

#[verifier::opaque]
pub open spec fn rune_field<const AWK: bool>(s: Seq<char>, sep: char, lo: int, hi: int) -> bool {
    0 <= lo <= hi <= s.len() && (lo < hi || !AWK && lo == s.len())
        && (hi < s.len() ==> rune_cut::<AWK>(s, sep, hi))
        && (forall|i: int| lo < i < hi ==> !(#[trigger] rune_cut::<AWK>(s, sep, i)))
}

#[verifier::opaque]
pub open spec fn rune_partition<const AWK: bool>(s: Seq<char>, sep: char,
    fields: Seq<(usize, usize)>, start: int, end: int) -> bool
    decreases fields.len(),
{
    0 <= start <= end <= s.len() && if fields.len() == 0 { start == end } else {
        let (lo, hi) = fields.last();
        hi == end && rune_field::<AWK>(s, sep, lo as int, end)
            && (fields.len() > 1 ==> fields.drop_last().last().0 < lo)
            && rune_partition::<AWK>(s, sep, fields.drop_last(), start, lo as int)
    }
}

pub open spec fn rune_fields<const AWK: bool>(s: Seq<char>, sep: char,
    fields: Seq<(usize, usize)>) -> bool {
    exists|start: int| rune_leading::<AWK>(s, start)
        && #[trigger] rune_partition::<AWK>(s, sep, fields, start, s.len() as int)
        && (!AWK ==> fields.len() > 0 && (fields.last().0 == fields.last().1
            <==> s.len() == 0 || rune_sep::<false>(s.last(), sep)))
}

pub proof fn prove_rune_field<const AWK: bool>(s: Seq<char>, sep: char, lo: int, at: int, hi: int)
    requires
        0 <= lo < s.len(), lo <= at <= s.len(),
        forall|i: int| lo <= i < at ==> !rune_sep::<AWK>(#[trigger] s[i], sep),
        at < s.len() ==> rune_sep::<AWK>(s[at], sep),
        AWK ==> !rune_sep::<true>(s[lo], ' '),
        if at == s.len() { hi == at } else if AWK {
            at < hi <= s.len() && (hi < s.len() ==> !rune_sep::<true>(s[hi], ' '))
                && (forall|i: int| at < i < hi ==> rune_sep::<true>(#[trigger] s[i], ' '))
        } else { hi == at + 1 },
    ensures rune_field::<AWK>(s, sep, lo, hi),
{
    reveal(rune_field);
    if hi < s.len() && AWK { assert(rune_sep::<true>(s[hi-1], ' ')); }
    assert forall|i: int| lo < i < hi implies !(#[trigger] rune_cut::<AWK>(s, sep, i)) by {
        if i <= at { assert(!rune_sep::<AWK>(s[i-1], sep)); }
        else { assert(rune_sep::<true>(s[i], ' ')); }
    }
}

pub proof fn rune_partition_extend<const AWK: bool>(s: Seq<char>, sep: char,
    fields: Seq<(usize, usize)>, start: int, lo: int, hi: int)
    requires fields.len() > 0, rune_partition::<AWK>(s, sep, fields.drop_last(), start, lo),
        fields.last().0 == lo, fields.last().1 == hi, rune_field::<AWK>(s, sep, lo, hi),
        fields.len() > 1 ==> fields[fields.len() - 2].0 < lo,
    ensures rune_partition::<AWK>(s, sep, fields, start, hi),
{
    reveal_with_fuel(rune_partition, 1);
    reveal(rune_field);
    if fields.len() > 1 { assert(fields.drop_last().last() == fields[fields.len() - 2]); }
}

pub open spec fn utf8_tail(b: u8) -> bool { 0x80 <= b <= 0xbf }

pub open spec fn utf8_second(a: u8, b: u8) -> bool {
    utf8_tail(b) && (a == 0xe0 ==> b >= 0xa0) && (a == 0xed ==> b <= 0x9f)
        && (a == 0xf0 ==> b >= 0x90) && (a == 0xf4 ==> b <= 0x8f)
}

pub open spec fn utf8_multi(s: Seq<u8>, i: int, n: int) -> bool {
    0 <= i && i + n <= s.len() && utf8_second(s[i], s[i + 1])
        && (n == 2 && 0xc2 <= s[i] <= 0xdf
            || n == 3 && 0xe0 <= s[i] <= 0xef && utf8_tail(s[i + 2])
            || n == 4 && 0xf0 <= s[i] <= 0xf4 && utf8_tail(s[i + 2]) && utf8_tail(s[i + 3]))
}

pub proof fn utf8_suffix_start(s: Seq<u8>, i: int, end: int)
    requires 0 <= i < end <= s.len(), !utf8_tail(s[i]),
        forall|j: int| i < j < end ==> utf8_tail(#[trigger] s[j]),
    ensures forall|j: int| 0 <= j < end - 1 && #[trigger] utf8_multi(s, j, end - j) ==> j == i,
{
    assert forall|j: int| 0 <= j < end - 1 && #[trigger] utf8_multi(s, j, end - j) implies j == i by {
        if i < j {
            assert(utf8_tail(s[j]));
        } else if j < i {
            if i == j + 1 { assert(utf8_tail(s[j + 1])); }
            else if i == j + 2 { assert(utf8_tail(s[j + 2])); }
            else { assert(i == j + 3 && utf8_tail(s[j + 3])); }
        }
    }
}

pub open spec fn ansi_csi_start(b: u8) -> bool {
    b == b'\\' || b == b'[' || b == b'(' || b == b')'
}

pub open spec fn ansi_csi_param(b: u8) -> bool {
    digit(b) || b == b';' || b == b':' || b == b'?'
}

pub open spec fn ansi_csi_letter(b: u8) -> bool {
    b'A' <= b <= b'Z' || b'a' <= b <= b'z' || b == b'@'
}

pub open spec fn ansi_csi_span(s: Seq<u8>, i: int, end: int) -> bool {
    i + 3 <= end <= s.len() && ansi_csi_start(s[i + 1]) && ansi_csi_letter(s[end - 1])
        && (forall|j: int| i + 2 <= j < end - 1 ==> ansi_csi_param(#[trigger] s[j]))
}

pub open spec fn osc_terminator(b: u8) -> bool { b == 7 || b == 27 }

pub open spec fn ansi_osc_span(s: Seq<u8>, i: int, end: int) -> bool {
    s[i + 1] == b']' && i + 6 <= end <= s.len() && exists|p: int, q: int| #![trigger s[p], s[q]]
        i + 2 < p && p + 2 <= q < end && digits_between(s, i + 2, p)
        && sgr_separator(s[p]) && s[p + 1] >= 32
        && (forall|j: int| p + 2 <= j < q ==> !osc_terminator(#[trigger] s[j]))
        && (s[q] == 7 && end == q + 1 || s[q] == 27 && end == q + 2 && s[q + 1] == b'\\'
            || s[q] == 27 && end == q + 1 && p == i + 3 && q == i + 5
                && s[i + 2] == b'8' && s[p] == b';' && s[p + 1] == b';')
}

pub open spec fn ansi_candidate(b: u8) -> bool {
    b == b'\n' || b == 14 || b == 15 || b == 8 || b == 27
}

pub open spec fn ansi_action(s: Seq<u8>, i: int) -> bool {
    s[i] == b'\n' || s[i] == 14 || s[i] == 15
        || s[i] == 8 && i > 0 && s[i - 1] != b'\n'
        || s[i] == 27 && i + 1 < s.len() && s[i + 1] != b'\n'
}

pub open spec fn before_ansi_action(s: Seq<u8>, i: int) -> bool {
    forall|j: int| 0 <= j < i ==> !(#[trigger] ansi_action(s, j))
}

#[verifier::opaque]
pub open spec fn ansi_span(s: Seq<u8>, start: int, end: int) -> bool {
    let last = end - 1;
    (before_ansi_action(s, last) && ansi_action(s, last)
        && (if s[last] == 8 {
            start < last <= start + 4
                && if start < last - 1 { utf8_multi(s, start, last - start) }
                   else { forall|j: int| 0 <= j < last - 1 ==> !(#[trigger] utf8_multi(s, j, last - j)) }
        } else { start == last && (s[last] == b'\n' || s[last] == 14 || s[last] == 15) }))
    || (before_ansi_action(s, start) && s[start] == 27 && ansi_action(s, start)
        && (ansi_csi_span(s, start, end) || ansi_osc_span(s, start, end)
            || utf8_multi(s, start + 1, end - start - 1)
            || end == start + 2 && !utf8_multi(s, start + 1, 2)
                && !utf8_multi(s, start + 1, 3) && !utf8_multi(s, start + 1, 4)))
}

pub proof fn ansi_backspace_witness(s: Seq<u8>, start: int, i: int)
    requires 0 <= start < i < s.len(), i <= start + 4, s[i] == 8, s[i - 1] != b'\n',
        before_ansi_action(s, i),
        start < i - 1 ==> utf8_multi(s, start, i - start),
        forall|j: int| 0 <= j < i - 1 && #[trigger] utf8_multi(s, j, i - j) ==> start == j,
    ensures ansi_span(s, start, i + 1),
{ reveal(ansi_span); }

pub proof fn osc_witness(s: Seq<u8>, i: int, p: int, q: int, end: int)
    requires s[i + 1] == b']', i + 6 <= end <= s.len(),
        i + 2 < p && p + 2 <= q < end, digits_between(s, i + 2, p),
        sgr_separator(s[p]), s[p + 1] >= 32,
        forall|j: int| p + 2 <= j < q ==> !osc_terminator(#[trigger] s[j]),
        s[q] == 7 && end == q + 1 || s[q] == 27 && end == q + 2 && s[q + 1] == b'\\'
            || s[q] == 27 && end == q + 1 && p == i + 3 && q == i + 5
                && s[i + 2] == b'8' && s[p] == b';' && s[p + 1] == b';',
    ensures ansi_osc_span(s, i, end),
{}

pub open spec fn sgr_separator(b: u8) -> bool { b == b';' || b == b':' }

pub open spec fn sgr_result(s: Seq<u8>, end: int, n: i64, sep: Option<u8>, rest: Seq<u8>) -> bool {
    0 <= end <= s.len()
    && (forall|j: int| 0 <= j < end ==> !sgr_separator(#[trigger] s[j]))
    && (if end == s.len() { sep.is_none() && rest.len() == 0 }
        else { sgr_separator(s[end]) && sep == Some(s[end]) && rest == s.skip(end + 1) })
    && if end == 0 || !digits_between(s, 0, end) { n == -1 }
       else { n == sgr_decimal(s, end) }
}

pub open spec fn sgr_decimal(s: Seq<u8>, end: int) -> i64
    decreases end
{
    if end <= 0 { 0 } else {
        vstd::wrapping::i64_specs::wrapping_add(
            vstd::wrapping::i64_specs::wrapping_mul(sgr_decimal(s, end - 1), 10),
            (s[end - 1] as int - b'0') as i64,
        )
    }
}

pub open spec fn digits_between(s: Seq<u8>, lo: int, hi: int) -> bool {
    forall|i: int| lo <= i < hi ==> digit(#[trigger] s[i])
}

// Mathematical magnitude, with no finite-width or overflow semantics.
pub open spec fn decimal(s: Seq<u8>, start: int, end: int) -> int
    decreases end - start
{
    if start >= end { 0 }
    else { 10 * decimal(s, start, end - 1) + s[end - 1] as int - b'0' }
}

pub proof fn decimal_grows(s: Seq<u8>, start: int, mid: int, end: int)
    requires start <= mid <= end, decimal(s, start, mid) >= 0,
        digits_between(s, mid, end),
    ensures decimal(s, start, end) >= decimal(s, start, mid),
    decreases end - mid,
{
    if mid < end {
        decimal_grows(s, start, mid, end - 1);
        assert(digit(s[end - 1]));
        reveal_with_fuel(decimal, 2);
    }
}

pub open spec fn signed_start(s: Seq<u8>) -> int {
    if s.len() > 0 && (s[0] == b'+' || s[0] == b'-') { 1 } else { 0 }
}

pub open spec fn signed_value(s: Seq<u8>) -> int {
    let n = decimal(s, signed_start(s), s.len() as int);
    if s.len() > 0 && s[0] == b'-' { -n } else { n }
}

pub open spec fn csi_parameter(b: u8) -> bool { 0x20 <= b <= 0x3f }

pub open spec fn csi_final(s: Seq<u8>, i: int) -> bool {
    0x40 <= s[i] <= 0x7e || s[i] == b'$' && i > 2 && digits_between(s, 2, i)
}

pub open spec fn no_csi_final(s: Seq<u8>, end: int) -> bool {
    forall|i: int| 2 <= i < end ==> !(#[trigger] csi_final(s, i))
}

pub open spec fn all_csi_parameters(s: Seq<u8>, end: int) -> bool {
    forall|i: int| 2 <= i < end ==> csi_parameter(#[trigger] s[i])
}

pub open spec fn string_terminator(s: Seq<u8>, i: int) -> bool {
    s[i] == 27 || s[i] == 7 && s[1] == b']'
}

pub open spec fn before_string_terminator(s: Seq<u8>, end: int) -> bool {
    forall|i: int| 2 <= i < end ==> !(#[trigger] string_terminator(s, i))
}

}
