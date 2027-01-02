use vstd::prelude::*;
use crate::parse::{BorderCode, HexPlan, Range, TermType};
use crate::quote::Quote;

verus! {

pub open spec fn digit(b: u8) -> bool { b'0' <= b <= b'9' }

pub assume_specification<T>[std::hint::black_box::<T>](value: T) -> (out: T)
    ensures out == value;

pub assume_specification[i64::saturating_mul](a: i64, b: i64) -> (out: i64)
    ensures out == vstd::math::min(i64::MAX as int, vstd::math::max(i64::MIN as int, (a as int) * b));

pub(crate) open spec fn quote_mark(style: Quote) -> u8 {
    match style { Quote::Nu => b'"', _ => b'\'' }
}

pub(crate) open spec fn fragment(b: u8, style: Quote) -> Seq<u8> {
    match (style, b) {
        (Quote::Posix, b'\'') => seq![b'\'', b'\\', b'\'', b'\''],
        (Quote::Fish, b'\\' | b'\'') | (Quote::Nu, b'\\' | b'"') => seq![b'\\', b],
        _ => seq![b],
    }
}

#[verifier::opaque]
pub(crate) open spec fn encoded(s: Seq<u8>, style: Quote) -> Seq<u8>
    decreases s.len(),
{
    if s.len() == 0 { Seq::empty() }
    else { encoded(s.drop_last(), style) + fragment(s.last(), style) }
}

pub(crate) open spec fn quoted(s: Seq<u8>, style: Quote) -> Seq<u8> {
    seq![quote_mark(style)] + encoded(s, style) + seq![quote_mark(style)]
}

pub(crate) proof fn encoded_push(s: Seq<u8>, b: u8, style: Quote)
    ensures encoded(s.push(b), style) == encoded(s, style) + fragment(b, style),
{
    reveal(encoded);
    assert(s.push(b).drop_last() =~= s);
}

pub(crate) proof fn encoded_front(s: Seq<u8>)
    ensures if s.len() == 0 { encoded(s, Quote::Posix) == Seq::<u8>::empty() }
        else { encoded(s, Quote::Posix) == fragment(s[0], Quote::Posix) + encoded(s.skip(1), Quote::Posix) },
    decreases s.len(),
{
    reveal(encoded);
    if s.len() > 0 {
        if s.len() == 1 {
            assert(s.drop_last() =~= Seq::<u8>::empty());
            assert(s.skip(1) =~= Seq::<u8>::empty());
            assert(encoded(s, Quote::Posix) =~= fragment(s[0], Quote::Posix) + encoded(s.skip(1), Quote::Posix));
        } else {
            let t = s.drop_last();
            encoded_front(t);
            assert(t.skip(1) =~= s.skip(1).drop_last());
            assert(encoded(s, Quote::Posix) =~= fragment(s[0], Quote::Posix) + encoded(s.skip(1), Quote::Posix));
        }
    }
}

pub(crate) open spec fn word_rest(s: Seq<u8>, original: Seq<u8>, p: int, end: int, decoded: Seq<u8>) -> bool {
    decoded.len() <= original.len() && decoded == original.take(decoded.len() as int)
        && s.subrange(p, end) == encoded(original.skip(decoded.len() as int), Quote::Posix)
}

pub(crate) proof fn advance_word(s: Seq<u8>, original: Seq<u8>, p: int, end: int, decoded: Seq<u8>)
    requires 0 <= p < end <= s.len(), word_rest(s, original, p, end, decoded),
    ensures
        decoded.len() < original.len(),
        {
            let b = original[decoded.len() as int];
            let part = fragment(b, Quote::Posix);
            p + part.len() <= end && s.subrange(p, p + part.len()) == part
                && word_rest(s, original, p + part.len(), end, decoded.push(b))
        },
{
    let n = decoded.len() as int;
    let rest = original.skip(n);
    encoded_front(rest);
    assert(s.subrange(p, end).len() > 0);
    assert(rest.len() > 0);
    let part = fragment(rest[0], Quote::Posix);
    assert(s.subrange(p, end) == part + encoded(rest.skip(1), Quote::Posix));
    assert(p + part.len() <= end);
    assert(s.subrange(p, p + part.len()) =~= part);
    assert(rest.skip(1) =~= original.skip(n + 1));
    let tail = encoded(rest.skip(1), Quote::Posix);
    assert(s.subrange(p + part.len(), end) =~= tail) by {
        assert forall|j: int| 0 <= j < tail.len() implies s.subrange(p + part.len(), end)[j] == tail[j] by {
            assert(s.subrange(p, end)[j + part.len()] == (part + tail)[j + part.len()]);
        }
    };
    assert(decoded.push(rest[0]) =~= original.take(n + 1));
}

pub open spec fn env_separator(s: Seq<u8>, index: Option<usize>) -> bool {
    let leading = s.len() > 0 && s[0] == b'=';
    match index {
        Some(i) if i == 0 => leading && forall|j: int| 1 <= j < s.len() ==> #[trigger] s[j] != b'=',
        Some(i) => 0 < i < s.len() && s[i as int] == b'='
            && forall|j: int| (if leading { 1int } else { 0int }) <= j < i ==> #[trigger] s[j] != b'=',
        None => !leading && forall|j: int| 0 <= j < s.len() ==> #[trigger] s[j] != b'=',
    }
}

pub open spec fn env_valid(s: Seq<u8>) -> bool {
    s.len() > 0 && forall|i: int| 0 <= i < s.len() ==> #[trigger] s[i] != 0
}

pub open spec fn env_index(s: Seq<u8>) -> Option<usize> {
    choose|i: Option<usize>| env_separator(s, i)
}

pub proof fn env_index_unique(s: Seq<u8>, i: Option<usize>)
    requires env_separator(s, i), ensures env_index(s) == i,
{
    let k = env_index(s);
    assert(env_separator(s, k));
    match (i, k) {
        (Some(i), Some(k)) => {
            if 0 < i < k || k == 0 && i > 0 { assert(s[i as int] == b'='); }
            if 0 < k < i || i == 0 && k > 0 { assert(s[k as int] == b'='); }
        }
        (Some(i), None) => assert(s[i as int] == b'='),
        (None, Some(k)) => assert(s[k as int] == b'='),
        (None, None) => {},
    }
}

pub open spec fn env_key(s: Seq<u8>) -> Option<Seq<u8>> {
    if !env_valid(s) { None }
    else { match env_index(s) { Some(k) => Some(s.take(k as int)), None => None } }
}

pub open spec fn env_seen(entries: Seq<Seq<u8>>, start: int, key: Seq<u8>) -> bool {
    exists|j: int| start <= j < entries.len() && #[trigger] env_key(entries[j]) == Some(key)
}

pub open spec fn env_keep(entries: Seq<Seq<u8>>, i: int) -> bool {
    env_valid(entries[i]) && match env_key(entries[i]) {
        None => true,
        Some(key) => !env_seen(entries, i + 1, key),
    }
}

#[verifier::opaque]
pub open spec fn env_retained(entries: Seq<Seq<u8>>, i: int) -> Seq<Seq<u8>>
    decreases entries.len() - i,
{
    if i >= entries.len() { Seq::empty() }
    else if env_keep(entries, i) { seq![entries[i]] + env_retained(entries, i + 1) }
    else { env_retained(entries, i + 1) }
}

pub proof fn env_seen_step(entries: Seq<Seq<u8>>, i: int, key: Seq<u8>)
    requires 0 <= i < entries.len(),
    ensures env_seen(entries, i, key) == (env_key(entries[i]) == Some(key) || env_seen(entries, i + 1, key)),
{
    if env_seen(entries, i, key) {
        let j = choose|j: int| i <= j < entries.len() && #[trigger] env_key(entries[j]) == Some(key);
        if j == i { assert(env_key(entries[i]) == Some(key)); }
        else { assert(env_seen(entries, i + 1, key)); }
    }
}

pub proof fn env_retained_step(entries: Seq<Seq<u8>>, i: int)
    requires 0 <= i < entries.len(),
    ensures env_retained(entries, i).reverse() == if env_keep(entries, i) {
        env_retained(entries, i + 1).reverse().push(entries[i])
    } else { env_retained(entries, i + 1).reverse() },
{
    reveal(env_retained);
    if env_keep(entries, i) {
        assert(env_retained(entries, i).reverse() =~= env_retained(entries, i + 1).reverse().push(entries[i]));
    }
}

pub open spec fn bare_space(s: Seq<u8>, i: int) -> bool {
    s[i] == b' ' && (i == 0 || s[i - 1] != b'\\')
}

pub open spec fn query_change(s: Seq<u8>, i: int) -> bool {
    s[i] == b'\t' || s[i] == b' ' && i > 0 && s[i - 1] == b'\\'
}

pub open spec fn query_piece(s: Seq<u8>, end: int, changed: bool) -> bool {
    0 <= end <= s.len() && (end < s.len() ==> bare_space(s, end))
        && (forall|i: int| 0 <= i < end ==> !#[trigger] bare_space(s, i))
        && (changed == exists|i: int| 0 <= i < end && #[trigger] query_change(s, i))
}

pub open spec fn query_text(s: Seq<u8>, end: int) -> Seq<u8>
    decreases end,
{
    if end <= 0 { Seq::empty() }
    else if s[end - 1] == b' ' && end >= 2 && s[end - 2] == b'\\' {
        query_text(s, end - 2).push(b' ')
    } else { query_text(s, end - 1).push(if s[end - 1] == b'\t' { b' ' } else { s[end - 1] }) }
}

pub open spec fn operator(s: Seq<u8>, fuzzy: bool) -> (usize, usize, TermType, bool) {
    let inverted = s.len() > 0 && s[0] == b'!';
    let start = if inverted { 1int } else { 0int };
    let suffix = s.len() > start + 1 && s.last() == b'$';
    let end = (s.len() as int) - if suffix { 1int } else { 0int };
    let literal = start < end && s[start] == b'\'';
    let prefix = start < end && s[start] == b'^';
    let boundary = literal && start + 2 < end && s[end - 1] == b'\'';
    let typ = if boundary { TermType::ExactBoundary }
        else if literal { if fuzzy && !inverted { TermType::Exact } else { TermType::Fuzzy } }
        else if prefix && suffix { TermType::Equal }
        else if prefix { TermType::Prefix }
        else if suffix { TermType::Suffix }
        else if fuzzy && !inverted { TermType::Fuzzy }
        else { TermType::Exact };
    ((start + if literal || prefix { 1int } else { 0int }) as usize,
        (end - if boundary { 1int } else { 0int }) as usize, typ, inverted)
}

pub open spec fn http_marker(s: Seq<u8>, p: int) -> bool {
    p + 5 <= s.len() && s[p] == b' ' && s[p + 1] == b'H' && s[p + 2] == b'T' && s[p + 3] == b'T' && s[p + 4] == b'P'
}

pub open spec fn get_prefix(s: Seq<u8>) -> bool {
    s.len() >= 5 && s[0] == b'G' && s[1] == b'E' && s[2] == b'T' && s[3] == b' ' && s[4] == b'/'
}

pub open spec fn query_parameter_byte(b: u8) -> bool { b'a' <= b <= b'z' || digit(b) || b == b'=' || b == b'&' }

pub open spec fn get_query(s: Seq<u8>, query: Seq<u8>) -> bool {
    get_prefix(s) && (if query.len() == 0 { http_marker(s, 5) }
    else { s.len() >= 6 && s[5] == b'?' && http_marker(s, query.len() as int + 6)
        && query == s.subrange(6, query.len() as int + 6)
        && forall|i: int| 0 <= i < query.len() ==> query_parameter_byte(#[trigger] query[i]) })
}

pub open spec fn identifier_head(b: u8) -> bool {
    b'a' <= b <= b'z' || b'A' <= b <= b'Z' || b == b'_'
}

pub open spec fn identifier_byte(b: u8) -> bool { identifier_head(b) || digit(b) }

pub open spec fn shell_identifier(s: Seq<u8>) -> bool {
    s.len() > 0 && identifier_head(s[0]) && forall|i: int| 0 <= i < s.len() ==> identifier_byte(#[trigger] s[i])
}

pub open spec fn tmux_fragment(b: u8, final_byte: bool) -> Seq<u8> {
    if b == b'#' { seq![b'#', b'#'] }
    else if b == b';' && final_byte { seq![b'\\', b';'] }
    else { seq![b] }
}

#[verifier::opaque]
pub open spec fn tmux_escaped(s: Seq<u8>, n: int) -> Seq<u8>
    decreases n,
{
    if n <= 0 { Seq::empty() }
    else { tmux_escaped(s, n - 1) + tmux_fragment(s[n - 1], n == s.len()) }
}

pub open spec fn tmux_footprint(dim: int, window: int, percent: bool) -> int {
    use vstd::math::{max, min};
    let product = min(i64::MAX as int, max(i64::MIN as int, window * dim));
    let cells = if percent { if product < 0 { -((-product) / 100) } else { product / 100 } } else { dim };
    max(3, min(window, cells))
}

pub open spec fn line_break(b: u8, cr: bool) -> bool { b == b'\n' || cr && b == b'\r' }

pub open spec fn body_bounds(s: Seq<u8>, lo: int, hi: int, cr: bool) -> bool {
    0 <= lo <= hi <= s.len()
        && (lo < hi ==> !line_break(s[lo], cr) && !line_break(s[hi - 1], cr))
        && forall|i: int| 0 <= i < lo || hi <= i < s.len() ==> line_break(#[trigger] s[i], cr)
}

pub open spec fn trimmed_body(s: Seq<u8>, out: Seq<u8>, cr: bool) -> bool {
    exists|lo: int, hi: int| #[trigger] body_bounds(s, lo, hi, cr) && out == s.subrange(lo, hi)
}

#[verifier::opaque]
pub open spec fn encoded_env(entries: Seq<Seq<u8>>, count: int) -> Seq<u8>
    decreases count,
{
    if count <= 0 { Seq::empty() }
    else {
        let prev = encoded_env(entries, count - 1);
        if entries[count - 1].contains(0) { prev } else { prev + (seq![0u8] + entries[count - 1]) }
    }
}

pub open spec fn action_closer(b: u8) -> Option<u8> {
    match b {
        b'(' => Some(b')'), b'[' => Some(b']'), b'{' => Some(b'}'), b'<' => Some(b'>'),
        b'~' | b'!' | b'@' | b'#' | b'$' | b'%' | b'^' | b'&' | b'*' | b';' | b'/' | b'|' => Some(b),
        _ => None,
    }
}

pub open spec fn closes_action(s: Seq<u8>, b: u8, i: int) -> bool {
    0 < i < s.len() && s[i] == b && (i + 1 == s.len() || s[i + 1] == b',' || s[i + 1] == b'+')
}

pub open spec fn action_end(s: Seq<u8>, end: Option<usize>) -> bool {
    if s.len() == 0 { end.is_none() }
    else if s[0] == b':' { end == Some(s.len() as usize) }
    else if let Some(b) = action_closer(s[0]) {
        match end {
            Some(n) => closes_action(s, b, n as int - 1)
                && forall|i: int| 0 < i < n - 1 ==> !#[trigger] closes_action(s, b, i),
            None => forall|i: int| 0 < i < s.len() ==> !#[trigger] closes_action(s, b, i),
        }
    } else { end.is_none() }
}

pub open spec fn preview_sep(b: u8) -> bool { b == b':' || b == b',' }

pub open spec fn first_preview(s: Seq<u8>, from: int, end: int, separator: bool) -> bool {
    0 <= from <= end <= s.len()
        && (end < s.len() ==> preview_sep(s[end]) == separator)
        && forall|i: int| from <= i < end ==> preview_sep(#[trigger] s[i]) != separator
}

pub open spec fn alternative_stop(b: u8) -> bool { b == b'<' || b == b')' }

pub open spec fn alternative_at(s: Seq<u8>, p: int, open: int, close: int) -> bool {
    0 <= p < open - 1 < close - 1 < s.len() - 1 && open + 1 < close < s.len()
        && s[p] == b'<' && b'1' <= s[p + 1] <= b'9' && s[open] == b'(' && s[close] == b')'
        && (forall|i: int| p + 1 <= i < open ==> digit(#[trigger] s[i]))
        && (forall|i: int| open + 1 <= i < close ==> !alternative_stop(#[trigger] s[i]))
}

pub open spec fn preview_size(s: Seq<u8>) -> bool {
    let end = s.len() as int - if s.len() > 0 && s.last() == b'%' { 1int } else { 0int };
    end > 0 && forall|i: int| 0 <= i < end ==> digit(#[trigger] s[i])
}

pub open spec fn preview_header(s: Seq<u8>) -> bool {
    s.len() >= 2 && s[0] == b'~' && (s.len() == 2 || s[1] != b'0')
        && forall|i: int| 1 <= i < s.len() ==> digit(#[trigger] s[i])
}

pub open spec fn simple_offset_tail(s: Seq<u8>, from: int) -> bool {
    if from == s.len() { true }
    else {
        let p = from + if s[from] == b'-' { 1int } else { 0int };
        p + 1 < s.len() && s[p] == b'/' && b'1' <= s[p + 1] <= b'9'
            && (forall|i: int| p + 1 <= i < s.len() ==> digit(#[trigger] s[i]))
    }
}

#[verifier::opaque]
pub open spec fn preview_offsets(s: Seq<u8>, from: int) -> bool
    decreases s.len() - from,
{
    if 0 <= from && from + 1 < s.len() && (s[from] == b'+' || s[from] == b'-') && digit(s[from + 1]) {
        let next = run_end(s, from + 1, false, false);
        from < next <= s.len() && preview_offsets(s, next)
    } else { simple_offset_tail(s, from) }
}

pub open spec fn preview_offset(s: Seq<u8>) -> bool {
    if s.len() >= 2 && s[0] == b'+' && s[1] == b'{' {
        let end = if s.len() > 2 && s[2] == b'n' { 3int }
            else {
                let p = if s.len() > 2 && s[2] == b'-' { 3int } else { 2int };
                let i = run_end(s, p, false, false);
                if p < i { i } else { s.len() as int }
            };
        end < s.len() && s[end] == b'}' && preview_offsets(s, end + 1)
    } else { preview_offsets(s, 0) }
}

pub(crate) open spec fn border_code(s: Seq<char>, optional: bool) -> Option<BorderCode> {
    if s == "line"@ { Some(BorderCode::Line) }
    else if s == "inline"@ { Some(BorderCode::Inline) }
    else if s == "rounded"@ { Some(BorderCode::Rounded) }
    else if s == "sharp"@ { Some(BorderCode::Sharp) }
    else if s == "bold"@ { Some(BorderCode::Bold) }
    else if s == "block"@ { Some(BorderCode::Block) }
    else if s == "thinblock"@ { Some(BorderCode::ThinBlock) }
    else if s == "double"@ { Some(BorderCode::Double) }
    else if s == "dashed"@ { Some(BorderCode::Dashed) }
    else if s == "horizontal"@ { Some(BorderCode::Horizontal) }
    else if s == "vertical"@ { Some(BorderCode::Vertical) }
    else if s == "top"@ { Some(BorderCode::Top) }
    else if s == "bottom"@ { Some(BorderCode::Bottom) }
    else if s == "left"@ { Some(BorderCode::Left) }
    else if s == "right"@ { Some(BorderCode::Right) }
    else if s == "none"@ { Some(BorderCode::NoBorder) }
    else if s.len() == 0 && optional { Some(BorderCode::Default) }
    else { None }
}

pub open spec fn radix_digit(b: u8, hexadecimal: bool) -> bool {
    digit(b) || hexadecimal && (b'a' <= b <= b'f' || b'A' <= b <= b'F')
}

pub open spec fn digit_lexeme(s: Seq<u8>, lo: int, hi: int, hex: bool, separators: bool) -> bool {
    0 <= lo <= hi <= s.len()
        && (lo < hi ==> radix_digit(s[lo], hex) && radix_digit(s[hi - 1], hex))
        && forall|i: int| lo <= i < hi ==> radix_digit(#[trigger] s[i], hex)
            || separators && lo < i < hi - 1 && s[i] == b'_'
                && radix_digit(s[i - 1], hex) && radix_digit(s[i + 1], hex)
}

pub open spec fn digit_span(s: Seq<u8>, lo: int, hi: int, hex: bool, separators: bool) -> bool {
    digit_lexeme(s, lo, hi, hex, separators)
        && (hi < s.len() ==> !radix_digit(s[hi], hex))
        && (lo < hi && hi + 1 < s.len() && separators && s[hi] == b'_' ==> !radix_digit(s[hi + 1], hex))
}

pub open spec fn run_end(s: Seq<u8>, lo: int, hex: bool, separators: bool) -> int {
    choose|hi: int| digit_span(s, lo, hi, hex, separators)
}

pub proof fn run_choice(s: Seq<u8>, lo: int, hi: int, hex: bool, separators: bool)
    requires digit_span(s, lo, hi, hex, separators),
    ensures run_end(s, lo, hex, separators) == hi,
{
    let other = run_end(s, lo, hex, separators);
    assert(digit_span(s, lo, other, hex, separators));
    if hi < other {
        assert(radix_digit(s[hi], hex) || s[hi] == b'_' && lo < hi < other - 1 && separators && radix_digit(s[hi + 1], hex));
    }
    if other < hi {
        assert(radix_digit(s[other], hex) || s[other] == b'_' && lo < other < hi - 1 && separators && radix_digit(s[other + 1], hex));
    }
}

pub open spec fn numeric_sign(s: Seq<u8>, i: int) -> int {
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') { i + 1 } else { i }
}

pub open spec fn float_lexeme(s: Seq<u8>) -> Option<Option<(usize, usize, usize)>> {
    let p = numeric_sign(s, 0);
    let hex = p + 1 < s.len() && s[p] == b'0' && (s[p + 1] == b'x' || s[p + 1] == b'X');
    let start = if hex { p + 2 } else { p };
    let base_sep = hex && start < s.len() && s[start] == b'_';
    let left = start + if base_sep { 1int } else { 0int };
    let dot = run_end(s, left, hex, true);
    let point = dot < s.len() && s[dot] == b'.';
    let end = if point { run_end(s, dot + 1, hex, true) } else { dot };
    if dot == left && (base_sep || !point || end == dot + 1) { None }
    else if !hex && end == s.len() { Some(None) }
    else if end < s.len() && (if hex { s[end] == b'p' || s[end] == b'P' } else { s[end] == b'e' || s[end] == b'E' }) {
        let exp = numeric_sign(s, end + 1);
        if exp < s.len() && run_end(s, exp, false, true) == s.len() {
            if hex { Some(Some((start as usize, end as usize, (end + 1) as usize))) } else { Some(None) }
        } else { None }
    } else { None }
}

pub open spec fn mantissa_byte(b: u8) -> bool { radix_digit(b, true) || b == b'.' || b == b'_' }

pub open spec fn nibble(b: u8) -> int {
    if digit(b) { b - b'0' }
    else if b'a' <= b <= b'f' { b - b'a' + 10 }
    else if b'A' <= b <= b'F' { b - b'A' + 10 }
    else { 0 }
}

pub open spec fn hex_value(s: Seq<u8>, end: int) -> int
    decreases end,
{
    if end <= 0 { 0 }
    else if radix_digit(s[end - 1], true) { 16 * hex_value(s, end - 1) + nibble(s[end - 1]) }
    else { hex_value(s, end - 1) }
}

pub open spec fn hex_dot(s: Seq<u8>, end: int) -> bool {
    exists|j: int| 0 <= j < end && #[trigger] s[j] == b'.'
}

pub open spec fn hex_tail_nonzero(s: Seq<u8>, cut: int, end: int) -> bool {
    exists|j: int| cut <= j < end && nibble(#[trigger] s[j]) != 0
}

pub open spec fn hex_prefix(s: Seq<u8>, cut: int, end: int, n: u64) -> bool {
    0 <= cut <= end <= s.len() && hex_value(s, cut) == n
        && (n < 0x100000000000000int ==> cut == end)
        && forall|j: int| 0 <= j < cut ==> #[trigger] hex_value(s, j) < 0x100000000000000int
}

pub open spec fn saturate_i32(n: int) -> int {
    vstd::math::min(i32::MAX as int, vstd::math::max(i32::MIN as int, n))
}

#[verifier::opaque]
pub open spec fn hex_shift(s: Seq<u8>, end: int, cut: int) -> int
    decreases end,
{
    if end <= 0 { 0 }
    else {
        let i = end - 1;
        let after = hex_dot(s, i);
        let delta = if !radix_digit(s[i], true) { 0int }
            else if i < cut && after { -4int }
            else if i >= cut && !after { 4int }
            else { 0int };
        saturate_i32(hex_shift(s, i, cut) + delta)
    }
}

pub proof fn hex_shift_extend(s: Seq<u8>, end: int, cut: int)
    requires 0 <= end <= cut,
    ensures hex_shift(s, end, cut) == hex_shift(s, end, cut + 1),
    decreases end,
{
    reveal(hex_shift);
    if end > 0 { hex_shift_extend(s, end - 1, cut); }
}

pub open spec fn lower_bits(n: u64, drop: u64) -> u64 {
    n & ((1u64 << drop) - 1) as u64
}

pub open spec fn rounded_hex(n: u64, drop: u64, sticky: bool) -> int {
    let whole = n >> drop;
    let rem = lower_bits(n, drop);
    let half = 1u64 << (drop - 1) as u64;
    whole as int + if rem > half || rem == half && (sticky || whole % 2 == 1) { 1int } else { 0int }
}

pub(crate) open spec fn hex_plan(bits: int, shift: int) -> HexPlan {
    let count = vstd::math::max(0, vstd::math::max(bits - 53, -1074 - shift));
    if shift + bits - 1 > 1023 { HexPlan::Overflow }
    else if count >= 64 { HexPlan::Zero }
    else { HexPlan::Scale { drop: count as u64, exponent: (shift + count) as i32 } }
}

pub open spec fn magnitude(s: Seq<u8>, start: int, end: int) -> int
    decreases end - start
{
    if end <= start { 0 } else { 10 * magnitude(s, start, end - 1) + s[end - 1] - b'0' }
}

pub proof fn magnitude_monotone(s: Seq<u8>, start: int, lo: int, hi: int)
    requires 0 <= start <= lo <= hi <= s.len(),
        forall|i: int| start <= i < hi ==> digit(#[trigger] s[i]),
    ensures 0 <= magnitude(s, start, lo) <= magnitude(s, start, hi),
    decreases hi - start,
{
    if hi > start {
        assert(digit(s[hi - 1]));
        magnitude_monotone(s, start, if lo == hi { hi - 1 } else { lo }, hi - 1);
    }
}

pub open spec fn number(s: Seq<u8>, negative_ok: bool, max: int, min_magnitude: int) -> Option<int> {
    let negative = s.len() > 0 && s[0] == b'-';
    let start = if s.len() > 0 && (negative || s[0] == b'+') { 1int } else { 0int };
    let mag = magnitude(s, start, s.len() as int);
    if (!negative || negative_ok) && start < s.len()
        && (forall|i: int| start <= i < s.len() ==> digit(#[trigger] s[i]))
        && mag <= if negative { min_magnitude } else { max }
    { Some(if negative { -mag } else { mag }) } else { None }
}

pub open spec fn signed(s: Seq<u8>) -> Option<int> {
    number(s, true, i64::MAX as int, -(i64::MIN as int))
}

pub open spec fn ascii_bytes(s: Seq<char>) -> Seq<u8> {
    Seq::new(s.len(), |i: int| s[i] as u8)
}

pub open spec fn decimal_rendered(s: Seq<char>, n: i64) -> bool {
    let start = if n < 0 { 1int } else { 0int };
    start < s.len() && (n < 0 ==> s[0] == '-')
        && (forall|i: int| start <= i < s.len() ==> '0' <= #[trigger] s[i] <= '9')
        && (s[start] == '0' ==> n == 0 && s.len() == 1)
        && signed(ascii_bytes(s)) == Some(n as int)
}

pub open spec fn ten_power(n: int) -> int decreases n {
    if n <= 0 { 1 } else { 10 * ten_power(n - 1) }
}

pub proof fn ten_power_positive(n: int)
    requires n >= 0, ensures ten_power(n) > 0, decreases n,
{
    if n > 0 { ten_power_positive(n - 1); }
}

#[verifier::nonlinear]
pub proof fn prepend_digit(s: Seq<u8>, d: u8, len: int)
    requires 0 <= len <= s.len(),
    ensures magnitude(seq![d] + s, 0, len + 1) == (d as int - b'0') * ten_power(len) + magnitude(s, 0, len),
    decreases len,
{
    let joined = seq![d] + s;
    if len > 0 {
        prepend_digit(s, d, len - 1);
        assert(joined[len] == s[len - 1]);
        assert(ten_power(len) == 10 * ten_power(len - 1));
        assert(magnitude(joined, 0, len + 1) == 10 * magnitude(joined, 0, len) + joined[len] - b'0');
    } else {
        assert(joined[0] == d);
        assert(magnitude(joined, 0, 0) == 0);
        assert(magnitude(joined, 0, 1) == d as int - b'0');
    }
}

#[verifier::nonlinear]
pub proof fn rebalance_decimal(value: int, remaining: int, q: int, d: int, p: int, mag: int, next: int)
    requires value == remaining * p + mag, remaining == 10 * q + d, next == 10 * p,
    ensures value == q * next + (d * p + mag),
{ }

pub proof fn rebase_magnitude(a: Seq<u8>, start: int, stop: int)
    requires 0 <= start <= stop <= a.len(),
    ensures magnitude(a, start, stop) == magnitude(a.skip(start), 0, stop - start),
    decreases stop - start,
{
    if stop > start {
        rebase_magnitude(a, start, stop - 1);
        assert(a[stop - 1] == a.skip(start)[stop - start - 1]);
    }
}

pub open spec fn range_singleton(r: Range) -> bool {
    r.begin == -1 || (r.begin != 0 && r.begin == r.end)
}

pub open spec fn omitted_bound(s: Seq<char>, n: i64) -> bool {
    if n == 0 { s.len() == 0 } else { decimal_rendered(s, n) }
}

pub open spec fn append_field(a: Option<Seq<Range>>, b: Option<Range>) -> Option<Seq<Range>> {
    match (a, b) { (Some(a), Some(b)) => Some(a.push(b)), _ => None }
}

#[verifier::opaque]
pub open spec fn displayed_list(rs: Seq<Range>) -> Option<Seq<Range>>
    decreases rs.len(),
{
    if rs.len() == 0 { None }
    else if rs.len() == 1 {
        match displayed_range(rs[0]) { Some(r) => Some(seq![r]), None => None }
    } else { append_field(displayed_list(rs.drop_last()), displayed_range(rs.last())) }
}

pub proof fn displayed_push(rs: Seq<Range>, r: Range)
    ensures displayed_list(rs.push(r)) == if rs.len() == 0 {
        match displayed_range(r) { Some(r) => Some(seq![r]), None => None }
    } else { append_field(displayed_list(rs), displayed_range(r)) },
{
    reveal(displayed_list);
    assert(rs.push(r).drop_last() =~= rs);
}

pub open spec fn displayed_range(r: Range) -> Option<Range> {
    if range_singleton(r) { Some(normalized(r.begin, r.begin)) }
    else if r.begin < 0 && r.end > 0 { None }
    else { Some(normalized(r.begin, r.end)) }
}

pub proof fn no_decimal_separators(s: Seq<char>, n: i64, i: int)
    requires omitted_bound(s, n), 0 <= i < s.len(),
    ensures s[i] != '.' && s[i] != ',' && s[i] != '+',
{
    if n < 0 && i == 0 { } else { assert('0' <= s[i] <= '9'); }
}

pub proof fn ascii_join(a: Seq<char>, b: Seq<char>)
    ensures ascii_bytes(a + b) == ascii_bytes(a) + ascii_bytes(b),
{
    assert(ascii_bytes(a + b) =~= ascii_bytes(a) + ascii_bytes(b));
}

pub proof fn rendered_singleton(s: Seq<char>, r: Range)
    requires range_singleton(r), decimal_rendered(s, r.begin),
    ensures nth_field(ascii_bytes(s)) == displayed_range(r),
        forall|i: int| 0 <= i < s.len() ==> #[trigger] ascii_bytes(s)[i] != b',',
{
    let a = ascii_bytes(s);
    assert forall|i: int| 0 <= i < s.len() implies #[trigger] s[i] != '.' && s[i] != ',' && s[i] != '+' by {
        no_decimal_separators(s, r.begin, i);
    };
    assert forall|i: int| 0 <= i < a.len() implies #[trigger] a[i] != b'.' && a[i] != b'+' && a[i] != b',' by {
        if r.begin < 0 && i == 0 { assert(s[i] == '-'); } else { assert('0' <= s[i] <= '9'); }
    };
    dot_choice(a, a.len() as int);
}

pub proof fn rendered_interval(s: Seq<char>, a: Seq<char>, b: Seq<char>, r: Range)
    requires !range_singleton(r), omitted_bound(a, r.begin), omitted_bound(b, r.end),
        s == a + seq!['.', '.'] + b,
    ensures nth_field(ascii_bytes(s)) == displayed_range(r),
        forall|i: int| 0 <= i < s.len() ==> #[trigger] ascii_bytes(s)[i] != b',',
{
    let bytes = ascii_bytes(s);
    assert forall|i: int| 0 <= i < s.len() implies #[trigger] s[i] != ',' by {
        if i < a.len() { no_decimal_separators(a, r.begin, i); }
        else if i >= a.len() + 2 { no_decimal_separators(b, r.end, i - a.len() - 2); }
    };
    assert forall|i: int| 0 <= i < bytes.len() implies #[trigger] bytes[i] != b'+' && bytes[i] != b',' && (i < a.len() ==> bytes[i] != b'.') by {
        if i < a.len() {
            assert(s[i] == a[i]);
            if r.begin < 0 && i == 0 { assert(a[i] == '-'); } else { assert('0' <= a[i] <= '9'); }
        } else if i < a.len() + 2 { assert(s[i] == '.'); }
        else {
            let j = i - a.len() - 2;
            assert(s[i] == b[j]);
            if r.end < 0 && j == 0 { assert(b[j] == '-'); } else { assert('0' <= b[j] <= '9'); }
        }
    };
    dot_choice(bytes, a.len() as int);
    assert(bytes.take(a.len() as int) =~= ascii_bytes(a));
    assert(bytes.skip(a.len() as int + 2) =~= ascii_bytes(b));
}

pub open spec fn normalized(a: i64, b: i64) -> Range {
    Range { begin: if a == 1 && b != 1 { 0 } else { a }, end: if b == -1 { 0 } else { b } }
}

pub open spec fn first(s: Seq<u8>, needle: u8, i: int) -> bool {
    0 <= i <= s.len() && (i < s.len() ==> s[i] == needle)
        && forall|j: int| 0 <= j < i ==> #[trigger] s[j] != needle
}

pub open spec fn dots(s: Seq<u8>, i: int) -> bool {
    0 <= i <= s.len() && (i < s.len() ==> i + 1 < s.len() && s[i] == b'.' && s[i + 1] == b'.')
        && forall|j: int| 0 <= j < i && j + 1 < s.len() ==> #[trigger] s[j] != b'.' || s[j + 1] != b'.'
}

pub open spec fn dot(s: Seq<u8>) -> int { choose|i: int| dots(s, i) }

pub proof fn dot_choice(s: Seq<u8>, i: int)
    requires dots(s, i),
    ensures dot(s) == i,
{
    assert(dots(s, i));
    let j = dot(s);
    assert(dots(s, j));
    if i < j { assert(s[i] == b'.'); }
    if j < i { assert(s[j] == b'.'); }
}

pub open spec fn nonzero(s: Seq<u8>) -> Option<i64> {
    match signed(s) { Some(n) if n != 0 => Some(n as i64), _ => None }
}

pub open spec fn bound(s: Seq<u8>) -> Option<i64> {
    if s.len() == 0 { Some(0) } else { nonzero(s) }
}

pub open spec fn comma(s: Seq<u8>) -> int { choose|i: int| first(s, b',', i) }

pub proof fn comma_exists(s: Seq<u8>)
    ensures first(s, b',', comma(s)),
    decreases s.len(),
{
    if s.len() == 0 || s[0] == b',' {
        assert(first(s, b',', 0));
        comma_choice(s, 0);
    } else {
        let rest = s.drop_first();
        comma_exists(rest);
        let i = comma(rest) + 1;
        assert forall|j: int| 0 <= j < i implies #[trigger] s[j] != b',' by {
            if j > 0 { assert(s[j] == rest[j - 1]); }
        };
        comma_choice(s, i);
    }
}

pub proof fn comma_choice(s: Seq<u8>, i: int)
    requires first(s, b',', i), ensures comma(s) == i,
{
    let j = comma(s);
    assert(first(s, b',', j));
    if i < j { assert(s[i] == b','); }
    if j < i { assert(s[j] == b','); }
}

pub open spec fn nth_field(s: Seq<u8>) -> Option<Range> {
    if exists|i: int| 0 <= i < s.len() && #[trigger] s[i] == b'+' { None } else { range(s) }
}

pub open spec fn add_ranges(prefix: Seq<Range>, suffix: Option<Seq<Range>>) -> Option<Seq<Range>> {
    match suffix { Some(rest) => Some(prefix + rest), None => None }
}

#[verifier::opaque]
pub open spec fn nth(s: Seq<u8>) -> Option<Seq<Range>>
    decreases s.len(),
{
    let i = comma(s);
    if 0 <= i < s.len() {
        match nth_field(s.take(i)) {
            Some(r) => add_ranges(seq![r], nth(s.skip(i + 1))),
            None => None,
        }
    } else {
        match nth_field(s) { Some(r) => Some(seq![r]), None => None }
    }
}

pub proof fn nth_one(s: Seq<u8>)
    requires forall|i: int| 0 <= i < s.len() ==> #[trigger] s[i] != b',',
    ensures nth(s) == match nth_field(s) { Some(r) => Some(seq![r]), None => None },
{
    reveal(nth);
    comma_choice(s, s.len() as int);
}

pub proof fn nth_append(a: Seq<u8>, b: Seq<u8>)
    requires forall|i: int| 0 <= i < b.len() ==> #[trigger] b[i] != b',',
    ensures nth(a + seq![b','] + b) == append_field(nth(a), nth_field(b)),
    decreases a.len(),
{
    reveal(nth);
    comma_exists(a);
    let i = comma(a);
    let s = a + seq![b','] + b;
    assert forall|j: int| 0 <= j < i implies #[trigger] s[j] != b',' by { assert(s[j] == a[j]); };
    assert(s[i] == b',');
    comma_choice(s, i);
    assert(s.take(i) =~= a.take(i));
    if i < a.len() {
        let suffix = a.skip(i + 1);
        nth_append(suffix, b);
        assert(s.skip(i + 1) =~= suffix + seq![b','] + b);
        if let (Some(h), Some(t), Some(r)) = (nth_field(a.take(i)), nth(suffix), nth_field(b)) {
            assert((seq![h] + t).push(r) =~= seq![h] + t.push(r));
        }
    } else {
        assert(a.take(i) =~= a);
        assert(s.skip(i + 1) =~= b);
        nth_one(b);
        if let (Some(h), Some(r)) = (nth_field(a), nth_field(b)) {
            assert(seq![h].push(r) =~= seq![h] + seq![r]);
        }
    }
}

pub proof fn nth_step(s: Seq<u8>, i: int, prefix: Seq<Range>, field: Option<Range>)
    requires first(s, b',', i), field == nth_field(s.take(i)),
    ensures
        field.is_none() ==> add_ranges(prefix, nth(s)).is_none(),
        field.is_some() && i == s.len() ==> add_ranges(prefix, nth(s)) == Some(prefix.push(field.unwrap())),
        field.is_some() && i < s.len() ==>
            add_ranges(prefix, nth(s)) == add_ranges(prefix.push(field.unwrap()), nth(s.skip(i + 1))),
{
    reveal(nth);
    comma_choice(s, i);
    if i == s.len() { assert(s.take(i) =~= s); }
    if let Some(r) = field {
        assert(prefix + seq![r] =~= prefix.push(r));
        if i < s.len() {
            if let Some(rest) = nth(s.skip(i + 1)) {
                assert(prefix + (seq![r] + rest) =~= prefix.push(r) + rest);
            }
        }
    }
}

pub open spec fn range(s: Seq<u8>) -> Option<Range> {
    let i = dot(s);
    if i == s.len() {
        match nonzero(s) { Some(n) => Some(normalized(n, n)), None => None }
    } else {
        match (bound(s.take(i)), bound(s.skip(i + 2))) {
            (Some(a), Some(b)) if !(a < 0 && b > 0) => Some(normalized(a, b)),
            _ => None,
        }
    }
}


fn posix_round_trip(entry: &[u8]) -> (out: Option<Vec<u8>>)
    requires entry.len() <= usize::MAX - 2,
    ensures out.is_some() && out.unwrap()@ == entry@,
{
    let quoted = crate::quote::quote_bytes(entry, Quote::Posix);
    crate::quote::scan_posix_word(&quoted, Ghost(entry@))
}

}
