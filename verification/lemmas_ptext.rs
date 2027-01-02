use vstd::prelude::*;

verus! {

pub assume_specification<T, const N: usize>[ <[T]>::as_chunks::<N> ](s: &[T]) -> (r: (&[[T; N]], &[T]))
    requires N > 0,
    ensures
        N as int * r.0.len() + r.1.len() == s.len(),
        r.1.len() < N,
        r.1@ == s@.subrange(N as int * r.0.len(), s.len() as int),
        forall|i: int| 0 <= i < r.0.len() ==> (#[trigger] r.0@[i])@ == s@.subrange(N*i, N*i + N),
;

pub open spec fn rune_start(b: u8) -> bool {
    b < 0x80 || b >= 0xc0
}

pub open spec fn start_count(s: Seq<u8>, n: int) -> int
    decreases n,
{
    if n <= 0 { 0 } else { start_count(s, n - 1) + (if rune_start(s[n - 1]) { 1int } else { 0int }) }
}

pub proof fn chunk_count(s: Seq<u8>, chunk: Seq<u8>, i: int, n: int)
    requires 0 <= i, i + chunk.len() <= s.len(), 0 <= n <= chunk.len(),
        chunk == s.subrange(i, i + chunk.len()),
    ensures start_count(s, i + n) == start_count(s, i) + start_count(chunk, n),
        0 <= start_count(chunk, n) <= n,
    decreases n,
{
    if n > 0 {
        chunk_count(s, chunk, i, n - 1);
        assert(chunk[n - 1] == s[i + n - 1]);
    }
}

proof fn pop_lane(n: u64, flag: nat)
    requires flag <= 1, n % 256 == flag * 128,
    ensures vstd::bits::nat_count_ones(n as nat) ==
        flag + vstd::bits::nat_count_ones((n >> 8u64) as nat),
{
    use vstd::bits::nat_count_ones;
    assert((n >> 8u64) == n / 256u64) by (bit_vector);
    let high = (n / 256) as nat;
    let k = (2 * high + flag) as nat;
    assert(n == k * 128);
    assert(nat_count_ones(k * 128) == nat_count_ones(k)) by {
        assert(nat_count_ones(k * 128) == nat_count_ones(k * 64));
        assert(nat_count_ones(k * 64) == nat_count_ones(k * 32));
        assert(nat_count_ones(k * 32) == nat_count_ones(k * 16));
        assert(nat_count_ones(k * 16) == nat_count_ones(k * 8));
        assert(nat_count_ones(k * 8) == nat_count_ones(k * 4));
        assert(nat_count_ones(k * 4) == nat_count_ones(k * 2));
        assert(nat_count_ones(k * 2) == nat_count_ones(k));
    }
    assert(nat_count_ones(k) == flag + nat_count_ones(high));
}

// The continuation mask has a single possible set bit per byte. This lemma
// removes one byte at a time from the library's mathematical popcount.
proof fn pop_lanes(mask: u64, chunk: Seq<u8>, n: int)
    requires
        0 <= n <= 8, chunk.len() == n,
        mask & !0x8080_8080_8080_8080u64 == 0,
        forall|i: u64| i < 8 ==> #[trigger] lane(mask, i) ==
            if i < n && !rune_start(chunk[i as int]) { 0x80u8 } else { 0u8 },
    ensures
        vstd::bits::nat_count_ones(mask as nat) + start_count(chunk, n) == n,
    decreases n,
{
    if n == 0 {
        assert forall|i: u64| i < 8 implies #[trigger] lane(mask, i) == 0 by {}
        assert(mask == 0) by (bit_vector) requires
            lane(mask, 0) == 0, lane(mask, 1) == 0, lane(mask, 2) == 0, lane(mask, 3) == 0,
            lane(mask, 4) == 0, lane(mask, 5) == 0, lane(mask, 6) == 0, lane(mask, 7) == 0;
    } else {
        let rest = mask >> 8u64;
        let bytes = chunk.drop_first();
        assert(rest & !0x8080_8080_8080_8080u64 == 0) by (bit_vector)
            requires mask & !0x8080_8080_8080_8080u64 == 0, rest == mask >> 8u64;
        assert forall|i: u64| i < 8 implies #[trigger] lane(rest, i) ==
            if i < n - 1 && !rune_start(bytes[i as int]) { 0x80u8 } else { 0u8 } by {
            if i == 7 {
                assert(lane(rest, i) == 0) by (bit_vector) requires i == 7, rest == mask >> 8u64;
            } else {
                assert(lane(rest, i) == lane(mask, (i + 1) as u64)) by (bit_vector)
                    requires i < 7, rest == mask >> 8u64;
                if i < n - 1 { assert(bytes[i as int] == chunk[i as int + 1]); }
            }
        }
        pop_lanes(rest, bytes, n - 1);
        let flag = if rune_start(chunk[0]) { 0nat } else { 1nat };
        assert(mask % 256u64 == lane(mask, 0) as u64) by (bit_vector);
        pop_lane(mask, flag);
        assert(bytes == chunk.subrange(1, n));
        chunk_count(chunk, bytes, 1, n - 1);
        assert(start_count(chunk, 1) + flag == 1) by { reveal_with_fuel(start_count, 2); }
    }
}

pub open spec fn lane(word: u64, i: u64) -> u8 {
    (word >> (i * 8) as u64) as u8
}

pub proof fn popcount_chunk(chunk: Seq<u8>, word: u64, mask: u64)
    requires
        chunk.len() == 8,
        word == vstd::bytes::spec_u64_from_le_bytes(chunk),
        mask == word & !(word << 1u64) & 0x8080_8080_8080_8080u64,
    ensures vstd::bits::nat_count_ones(mask as nat) + start_count(chunk, 8) == 8,
{
    use vstd::bytes::*;
    lemma_auto_spec_u64_to_from_le_bytes();
    spec_u64_to_le_bytes_to_open(word);
    assert(chunk == spec_u64_to_le_bytes_open(word));
    assert forall|i: u64| i < 8 implies #[trigger] lane(mask, i) ==
        if !rune_start(chunk[i as int]) { 0x80u8 } else { 0u8 } by {
        if i == 0 {
            assert(chunk[0] == (word & 0xffu64) as u8);
            assert(lane(word, 0) == (word & 0xffu64) as u8) by (bit_vector);
        } else if i == 1 {
            assert(chunk[1] == ((word >> 8u64) & 0xffu64) as u8);
            assert(lane(word, 1) == ((word >> 8u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 2 {
            assert(chunk[2] == ((word >> 16u64) & 0xffu64) as u8);
            assert(lane(word, 2) == ((word >> 16u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 3 {
            assert(chunk[3] == ((word >> 24u64) & 0xffu64) as u8);
            assert(lane(word, 3) == ((word >> 24u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 4 {
            assert(chunk[4] == ((word >> 32u64) & 0xffu64) as u8);
            assert(lane(word, 4) == ((word >> 32u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 5 {
            assert(chunk[5] == ((word >> 40u64) & 0xffu64) as u8);
            assert(lane(word, 5) == ((word >> 40u64) & 0xffu64) as u8) by (bit_vector);
        } else if i == 6 {
            assert(chunk[6] == ((word >> 48u64) & 0xffu64) as u8);
            assert(lane(word, 6) == ((word >> 48u64) & 0xffu64) as u8) by (bit_vector);
        } else {
            assert(chunk[7] == ((word >> 56u64) & 0xffu64) as u8);
            assert(lane(word, 7) == ((word >> 56u64) & 0xffu64) as u8) by (bit_vector);
        }
        assert(lane(mask, i) == if !(lane(word, i) < 0x80 || lane(word, i) >= 0xc0) { 0x80u8 } else { 0 })
            by (bit_vector) requires i < 8,
                mask == word & !(word << 1u64) & 0x8080_8080_8080_8080u64;
    }
    assert(mask & !0x8080_8080_8080_8080u64 == 0) by (bit_vector)
        requires mask == word & !(word << 1u64) & 0x8080_8080_8080_8080u64;
    pop_lanes(mask, chunk, 8);
}

pub open spec fn rune_hit_mask(lanes: Seq<bool>) -> u16
    recommends lanes.len() == 8,
{
    (lanes[0] as u16) | ((lanes[1] as u16) << 1) | ((lanes[2] as u16) << 2) | ((lanes[3] as u16) << 3)
        | ((lanes[4] as u16) << 4) | ((lanes[5] as u16) << 5) | ((lanes[6] as u16) << 6) | ((lanes[7] as u16) << 7)
}

pub proof fn unpack_rune_hit_mask(lanes: Seq<bool>, mask: u16)
    requires lanes.len() == 8, mask == rune_hit_mask(lanes),
    ensures mask < 256, forall|i: u16| i < 8 ==> (#[trigger] (mask >> i) & 1 == 1) == lanes[i as int],
{
    let m0 = lanes[0] as u16;
    let m1 = lanes[1] as u16;
    let m2 = lanes[2] as u16;
    let m3 = lanes[3] as u16;
    let m4 = lanes[4] as u16;
    let m5 = lanes[5] as u16;
    let m6 = lanes[6] as u16;
    let m7 = lanes[7] as u16;
    let packed = m0 | (m1 << 1) | (m2 << 2) | (m3 << 3) | (m4 << 4) | (m5 << 5) | (m6 << 6) | (m7 << 7);
    assert(packed < 256) by (bit_vector)
        requires packed == m0 | (m1 << 1) | (m2 << 2) | (m3 << 3) | (m4 << 4) | (m5 << 5) | (m6 << 6) | (m7 << 7),
            m0 <= 1, m1 <= 1, m2 <= 1, m3 <= 1, m4 <= 1, m5 <= 1, m6 <= 1, m7 <= 1;
    assert forall|i: u16| i < 8 implies (#[trigger] (mask >> i) & 1 == 1) == lanes[i as int] by {
        let m = lanes[i as int] as u16;
        let selected = if i == 0 { m0 } else if i == 1 { m1 } else if i == 2 { m2 } else if i == 3 { m3 }
            else if i == 4 { m4 } else if i == 5 { m5 } else if i == 6 { m6 } else { m7 };
        assert(m == selected);
        assert((mask >> i) & 1 == selected) by (bit_vector)
            requires i < 8, mask == m0 | (m1 << 1) | (m2 << 2) | (m3 << 3) | (m4 << 4) | (m5 << 5) | (m6 << 6) | (m7 << 7),
                m0 <= 1, m1 <= 1, m2 <= 1, m3 <= 1, m4 <= 1, m5 <= 1, m6 <= 1, m7 <= 1,
                selected == if i == 0 { m0 } else if i == 1 { m1 } else if i == 2 { m2 } else if i == 3 { m3 }
                    else if i == 4 { m4 } else if i == 5 { m5 } else if i == 6 { m6 } else { m7 };
    }
}

pub open spec fn rune_scan_index(j: int, n: int, forward: bool) -> int {
    if forward { j } else { n - 1 - j }
}

pub(crate) open spec fn rune_candidate(c: char, a: char, b: char, fold: bool) -> bool {
    c == a || c == b || (fold && c >= crate::text_search::MIN_FOLD_CANDIDATE)
}

pub open spec fn ascii_match(c: char, case_sensitive: bool, b: u8) -> bool {
    c as int == b as int || !case_sensitive && b'a' <= b <= b'z' && c as int == b as int - 32
}

pub open spec fn lf_count<T>(s: Seq<T>, n: int, lf: T) -> int
    decreases n,
{
    if n <= 0 { 0 } else { lf_count(s, n - 1, lf) + (if s[n - 1] == lf { 1int } else { 0int }) }
}

pub proof fn lf_monotone<T>(s: Seq<T>, a: int, b: int, lf: T)
    requires 0 <= a <= b <= s.len(),
    ensures lf_count(s, a, lf) <= lf_count(s, b, lf),
    decreases b - a,
{
    if a < b { lf_monotone(s, a, b - 1, lf); }
}

pub open spec fn logical_line(line: &[char], terminated: bool) -> bool {
    (terminated ==> line.len() > 0 && line@[line.len() - 1] == '\n')
        && forall|i: int| 0 <= i < line.len() - if terminated { 1int } else { 0int }
            ==> #[trigger] line@[i] != '\n'
}

pub proof fn check_logical_line(s: Seq<char>, line: Seq<char>, start: int, end: int, terminated: bool)
    requires
        0 <= start <= end <= s.len(), line == s.subrange(start, end),
        terminated ==> start < end && s[end - 1] == '\n',
        forall|i: int| start <= i < end - if terminated { 1int } else { 0int } ==> #[trigger] s[i] != '\n',
    ensures
        terminated ==> line.len() > 0 && line[line.len() - 1] == '\n',
        forall|i: int| 0 <= i < line.len() - if terminated { 1int } else { 0int }
            ==> #[trigger] line[i] != '\n',
{
    assert forall|i: int| 0 <= i < line.len() - if terminated { 1int } else { 0int }
        implies #[trigger] line[i] != '\n' by { assert(line[i] == s[start + i]); }
}

pub open spec fn flatten_lines(s: Seq<&[char]>, n: int) -> Seq<char>
    decreases n,
{
    if n <= 0 { Seq::empty() } else { flatten_lines(s, n - 1) + s[n - 1]@ }
}

pub proof fn flatten_push(s: Seq<&[char]>, line: &[char], n: int)
    requires 0 <= n <= s.len(),
    ensures flatten_lines(s.push(line), n) =~= flatten_lines(s, n),
    decreases n,
{
    if n > 0 { flatten_push(s, line, n - 1); }
}

/// CTFE checks every adjacent pair in production. This lemma lifts that
/// linear check to the pairwise range ordering used by binary search. A
/// table of run starts is the special case with singleton ranges.
pub proof fn adjacent_ranges_ordered(ranges: Seq<(u32, u32)>, i: int, j: int)
    requires
        forall|k: int| 0 <= k < ranges.len() ==> (#[trigger] ranges[k]).0 <= ranges[k].1,
        forall|k: int| 0 < k < ranges.len() ==> ranges[k - 1].1 < (#[trigger] ranges[k]).0,
        0 <= i < j < ranges.len(),
    ensures ranges[i].1 < ranges[j].0,
    decreases j - i,
{
    if i + 1 < j {
        adjacent_ranges_ordered(ranges, i, j - 1);
        assert(ranges[j - 1].0 <= ranges[j - 1].1);
    }
}

pub open spec fn graphic_ranges(s: Seq<(u32, u32)>) -> bool {
    (forall|i: int| 0 <= i < s.len() ==> (#[trigger] s[i]).0 <= s[i].1)
        && (forall|i: int, j: int| 0 <= i < j < s.len() ==> (#[trigger] s[i]).1 < (#[trigger] s[j]).0)
}

pub open spec fn disjoint_ranges<A, B>(s: Seq<(u32, u32, A, B)>) -> bool {
    (forall|i: int| 0 <= i < s.len() ==> (#[trigger] s[i]).0 <= s[i].1)
        && (forall|i: int, j: int| 0 <= i < j < s.len() ==> (#[trigger] s[i]).1 < (#[trigger] s[j]).0)
}

pub open spec fn normalized(pages: Seq<u8>, data: Seq<[u8; 256]>, r: char) -> char {
    let cp = r as int;
    if cp >= 0x10000 {
        r
    } else {
        let b = data[pages[cp / 256] as int]@[cp % 256];
        if b == 0 { r } else { b as char }
    }
}


pub open spec fn first_dot(s: Seq<u8>, i: int) -> bool {
    0 <= i <= s.len() && (i == s.len() || s[i] == b'.')
        && forall|j: int| 0 <= j < i ==> #[trigger] s[j] != b'.'
}

pub open spec fn dot(s: Seq<u8>) -> int {
    choose|i: int| first_dot(s, i)
}

pub proof fn dot_exists(s: Seq<u8>)
    ensures first_dot(s, dot(s)),
    decreases s.len(),
{
    if s.len() == 0 || s[0] == b'.' {
        assert(first_dot(s, 0));
    } else {
        let rest = s.drop_first();
        dot_exists(rest);
        let i = dot(rest) + 1;
        assert forall|j: int| 0 <= j < i implies #[trigger] s[j] != b'.' by {
            if j > 0 { assert(s[j] == rest[j - 1]); }
        }
        assert(first_dot(s, i));
    }
}

pub proof fn dot_unique(s: Seq<u8>, i: int, j: int)
    requires first_dot(s, i), first_dot(s, j),
    ensures i == j,
{
    if i < j { assert(s[i] == b'.'); }
    if j < i { assert(s[j] == b'.'); }
}

pub open spec fn unsigned_decimal(s: Seq<u8>, start: int, end: int) -> int
    decreases end - start,
{
    if end <= start { 0 } else { 10 * unsigned_decimal(s, start, end - 1) + s[end - 1] as int - b'0' }
}

pub open spec fn sign_length(s: Seq<u8>) -> int {
    if s.len() > 0 && (s[0] == b'+' || s[0] == b'-') { 1 } else { 0 }
}

pub open spec fn decimal(s: Seq<u8>) -> int {
    let mag = unsigned_decimal(s, sign_length(s), s.len() as int);
    if s.len() > 0 && s[0] == b'-' { -mag } else { mag }
}

pub open spec fn decimal_isize(s: Seq<u8>) -> bool {
    sign_length(s) < s.len()
        && (forall|i: int| sign_length(s) <= i < s.len() ==> b'0' <= #[trigger] s[i] <= b'9')
        && isize::MIN <= decimal(s) <= isize::MAX
}

pub proof fn decimal_grows(s: Seq<u8>, start: int, lo: int, hi: int)
    requires 0 <= start <= lo <= hi <= s.len(),
        0 <= unsigned_decimal(s, start, lo),
        forall|i: int| lo <= i < hi ==> b'0' <= #[trigger] s[i] <= b'9',
    ensures unsigned_decimal(s, start, hi) >= unsigned_decimal(s, start, lo),
    decreases hi - lo,
{
    if lo < hi { decimal_grows(s, start, lo, hi - 1); }
}

pub open spec fn parsed_decimal(s: Seq<u8>) -> int {
    if decimal_isize(s) { decimal(s) } else { 0 }
}

pub open spec fn version_component(s: Seq<u8>) -> int {
    parsed_decimal(s.take(dot(s)))
}

pub open spec fn after_dot(s: Seq<u8>) -> Seq<u8> {
    s.skip(vstd::math::min(dot(s) + 1, s.len() as int))
}

pub open spec fn version_key(s: Seq<u8>, field: int) -> int
    decreases field,
{
    if s.len() == 0 { 0 }
    else if field <= 0 { version_component(s) }
    else { version_key(after_dot(s), field - 1) }
}

pub open spec fn version_less(a: Seq<u8>, b: Seq<u8>) -> bool {
    exists|i: int| i >= 0 && version_key(a, i) < version_key(b, i)
        && forall|j: int| 0 <= j < i ==> version_key(a, j) == version_key(b, j)
}

pub proof fn version_order_transitive(a: Seq<u8>, b: Seq<u8>, c: Seq<u8>)
    requires version_less(a, b), version_less(b, c),
    ensures version_less(a, c),
{
    let i = choose|i: int| i >= 0 && version_key(a, i) < version_key(b, i)
        && forall|j: int| 0 <= j < i ==> version_key(a, j) == version_key(b, j);
    let j = choose|j: int| j >= 0 && version_key(b, j) < version_key(c, j)
        && forall|k: int| 0 <= k < j ==> version_key(b, k) == version_key(c, k);
    let k = vstd::math::min(i, j);
    assert(version_key(a, k) < version_key(c, k));
    assert forall|l: int| 0 <= l < k implies version_key(a, l) == version_key(c, l) by {}
    assert(version_less(a, c));
}

pub open spec fn version_keys_equal(a: Seq<u8>, b: Seq<u8>) -> bool {
    forall|j: int| 0 <= j ==> version_key(a, j) == version_key(b, j)
}

pub open spec fn version_le(a: Seq<u8>, b: Seq<u8>) -> bool {
    version_less(a, b) || version_keys_equal(a, b)
}

pub proof fn version_preorder(a: Seq<u8>, b: Seq<u8>, c: Seq<u8>)
    requires version_le(a, b), version_le(b, c),
    ensures version_le(a, c), version_le(a, a),
{
    if version_less(a, b) && version_less(b, c) {
        version_order_transitive(a, b, c);
    } else if version_less(a, b) {
        let i = choose|i: int| i >= 0 && version_key(a, i) < version_key(b, i)
            && forall|j: int| 0 <= j < i ==> version_key(a, j) == version_key(b, j);
        assert(version_key(a, i) < version_key(c, i));
        assert forall|j: int| 0 <= j < i implies version_key(a, j) == version_key(c, j) by {}
        assert(version_less(a, c));
    } else if version_less(b, c) {
        let i = choose|i: int| i >= 0 && version_key(b, i) < version_key(c, i)
            && forall|j: int| 0 <= j < i ==> version_key(b, j) == version_key(c, j);
        assert(version_key(a, i) < version_key(c, i));
        assert forall|j: int| 0 <= j < i implies version_key(a, j) == version_key(c, j) by {}
        assert(version_less(a, c));
    } else {
        assert(version_keys_equal(a, c));
    }
}

pub proof fn version_order_antisymmetric(a: Seq<u8>, b: Seq<u8>)
    requires version_less(a, b),
    ensures !version_less(b, a),
{
    if version_less(b, a) {
        version_order_transitive(a, b, a);
        let i = choose|i: int| i >= 0 && version_key(a, i) < version_key(a, i)
            && forall|j: int| 0 <= j < i ==> version_key(a, j) == version_key(a, j);
        assert(version_key(a, i) < version_key(a, i));
    }
}


// UTF-8 first-scalar restrictions expressed using the leading and second
// bytes, so a boundary scan need not assemble a codepoint.
pub open spec fn second_allowed(a: u8, b: u8) -> bool {
    0x80 <= b <= 0xbf
        && (a == 0xe0 ==> b >= 0xa0) && (a == 0xed ==> b < 0xa0)
        && (a == 0xf0 ==> b >= 0x90) && (a == 0xf4 ==> b < 0x90)
}

pub open spec fn multibyte_width(a: u8) -> int {
    if 0xc2 <= a <= 0xdf { 2 }
    else if 0xe0 <= a <= 0xef { 3 }
    else if 0xf0 <= a <= 0xf4 { 4 }
    else { 0 }
}

pub proof fn utf8_prefix(s: Seq<u8>)
    requires 0 < s.len(),
    ensures vstd::utf8::valid_first_scalar(s) <==> s[0] < 0x80 || {
        let n = multibyte_width(s[0]);
        2 <= n <= s.len() && second_allowed(s[0], s[1])
            && (n >= 3 ==> vstd::utf8::is_continuation_byte(s[2]))
            && (n == 4 ==> vstd::utf8::is_continuation_byte(s[3]))
    },
    vstd::utf8::valid_first_scalar(s) && s[0] >= 0x80 ==>
        vstd::utf8::length_of_first_scalar(s) == multibyte_width(s[0]),
{
    use vstd::utf8::*;
    let a = s[0];
    let b = if s.len() > 1 { s[1] } else { 0u8 };
    let c = if s.len() > 2 { s[2] } else { 0u8 };
    let d = if s.len() > 3 { s[3] } else { 0u8 };
    if a < 0x80 {
        assert(codepoint_width_1(a) < 0x80) by (bit_vector) requires a < 0x80;
    }
    if is_leading_byte_width_2(a) && is_continuation_byte(b) {
        let cp = codepoint_width_2(a, b);
        assert(cp <= 0x7ff && ((0x80 <= cp) == (a >= 0xc2u8))) by (bit_vector)
            requires 0xc0u8 <= a <= 0xdfu8, 0x80u8 <= b <= 0xbfu8,
                cp == ((a as u32 & 0x1f) << 6) | (b as u32 & 0x3f);
    }
    if is_leading_byte_width_3(a) && is_continuation_byte(b) && is_continuation_byte(c) {
        let cp = codepoint_width_3(a, b, c);
        assert(cp <= 0xffff && ((0x800 <= cp && !(0xd800 <= cp <= 0xdfff))
            == ((a != 0xe0u8 || b >= 0xa0u8) && (a != 0xedu8 || b < 0xa0u8)))) by (bit_vector)
            requires 0xe0u8 <= a <= 0xefu8, 0x80u8 <= b <= 0xbfu8, 0x80u8 <= c <= 0xbfu8,
                cp == ((a as u32 & 0xf) << 12) | ((b as u32 & 0x3f) << 6) | (c as u32 & 0x3f);
    }
    if is_leading_byte_width_4(a) && is_continuation_byte(b) && is_continuation_byte(c) && is_continuation_byte(d) {
        let cp = codepoint_width_4(a, b, c, d);
        assert((0x10000 <= cp <= 0x10ffff)
            == (a <= 0xf4u8 && (a != 0xf0u8 || b >= 0x90u8) && (a != 0xf4u8 || b < 0x90u8))) by (bit_vector)
            requires 0xf0u8 <= a <= 0xf7u8, 0x80u8 <= b <= 0xbfu8,
                0x80u8 <= c <= 0xbfu8, 0x80u8 <= d <= 0xbfu8,
                cp == ((a as u32 & 7) << 18) | ((b as u32 & 0x3f) << 12)
                    | ((c as u32 & 0x3f) << 6) | (d as u32 & 0x3f);
    }
}

pub proof fn valid_rune_count(s: Seq<u8>)
    requires vstd::utf8::valid_utf8(s),
    ensures start_count(s, s.len() as int) == vstd::utf8::decode_utf8(s).len(),
    decreases s.len(),
{
    use vstd::utf8::*;
    if s.len() > 0 {
        reveal(valid_utf8);
        let n = length_of_first_scalar(s);
        let rest = pop_first_scalar(s);
        let valid = valid_first_scalar(s);
        assert(valid && 1 <= n <= 4 && n <= s.len());
        assert(rune_start(s[0]));
        utf8_prefix(s);
        assert(n >= 2 ==> !rune_start(s[1]));
        assert(n >= 3 ==> !rune_start(s[2]));
        assert(n == 4 ==> !rune_start(s[3]));
        assert(start_count(s, n) == 1) by { reveal_with_fuel(start_count, 5); }
        chunk_count(s, rest, n, rest.len() as int);
        valid_rune_count(rest);
        reveal(decode_utf8);
    }
}

pub open spec fn scalar_step(s: Seq<u8>) -> int {
    if s.len() == 0 { 0 }
    else if vstd::utf8::valid_first_scalar(s) { vstd::utf8::length_of_first_scalar(s) }
    else { 1 }
}

pub assume_specification[ char::from_u32 ](cp: u32) -> (c: Option<char>)
    ensures
        c.is_some() <==> vstd::utf8::is_scalar(cp),
        c.is_some() ==> c.unwrap() as u32 == cp,
;

pub open spec fn go_prefix_offset(s: Seq<u8>, count: int) -> int
    decreases count,
{
    if count <= 0 || s.len() == 0 { 0 }
    else { scalar_step(s) + go_prefix_offset(s.skip(scalar_step(s)), count - 1) }
}

pub open spec fn decoded_count(s: Seq<u8>) -> int
    decreases s.len(),
{
    if s.len() == 0 {
        0
    } else {
        1 + decoded_count(s.skip(scalar_step(s)))
    }
}

pub proof fn valid_prefix_boundary(s: Seq<u8>, n: int)
    requires vstd::utf8::valid_utf8(s), n >= 0,
    ensures vstd::utf8::is_char_boundary(s, go_prefix_offset(s, n)),
        0 <= go_prefix_offset(s, n) <= s.len(),
    decreases n,
{
    use vstd::utf8::*;
    if n > 0 && s.len() > 0 {
        reveal(valid_utf8);
        let k = length_of_first_scalar(s);
        assert(1 <= k <= s.len());
        assert(s.skip(k) =~= pop_first_scalar(s));
        valid_prefix_boundary(pop_first_scalar(s), n - 1);
    }
}


pub open spec fn prefix_width(widths: Seq<int>, end: int) -> int
    decreases end,
{
    if end <= 0 { 0 } else { prefix_width(widths, end - 1) + widths[end - 1] }
}

pub open spec fn cluster_partition(cuts: Seq<int>, widths: Seq<int>, len: int) -> bool {
    cuts.len() == widths.len() + 1 && cuts[0] == 0 && cuts.last() == len
    && (forall|i: int| 0 <= i < widths.len() ==> 0 <= #[trigger] cuts[i] < cuts[i + 1] <= len)
    && (forall|i: int| 0 <= i < widths.len() ==> 0 <= #[trigger] widths[i])
}


pub assume_specification<T: Clone>[ <[T]>::to_vec ](s: &[T]) -> (v: Vec<T>)
    ensures
        v.len() == s.len(),
        forall|i: int| 0 <= i < s.len() ==> cloned::<T>(s@[i], #[trigger] v@[i]),
;

pub open spec fn flatten_wrapped(s: Seq<Vec<char>>, from: int, to: int) -> Seq<char>
    decreases to - from,
{
    if to <= from { Seq::empty() } else { flatten_wrapped(s, from, to - 1) + s[to - 1]@ }
}

pub proof fn flatten_wrapped_push(s: Seq<Vec<char>>, line: Vec<char>, from: int, to: int)
    requires 0 <= from <= to <= s.len(),
    ensures flatten_wrapped(s.push(line), from, to) =~= flatten_wrapped(s, from, to),
    decreases to - from,
{
    if to > from { flatten_wrapped_push(s, line, from, to - 1); }
}


pub proof fn flatten_wrapped_split(s: Seq<Vec<char>>, mid: int, end: int)
    requires 0 <= mid <= end <= s.len(),
    ensures
        flatten_wrapped(s, 0, end) =~=
            flatten_wrapped(s.take(mid), 0, mid) + flatten_wrapped(s, mid, end),
    decreases end - mid,
{
    if mid < end {
        flatten_wrapped_split(s, mid, end - 1);
    } else {
        take_preserves_flatten_wrapped(s, mid, mid);
    }
}

proof fn take_preserves_flatten_wrapped(s: Seq<Vec<char>>, n: int, k: int)
    requires 0 <= k <= n <= s.len(),
    ensures flatten_wrapped(s.take(n), 0, k) =~= flatten_wrapped(s, 0, k),
    decreases k,
{
    if k > 0 { take_preserves_flatten_wrapped(s, n, k - 1); }
}

pub proof fn flatten_lines_prefix(s: Seq<&[char]>, from: int, to: int)
    requires 0 <= from <= to <= s.len(),
    ensures flatten_lines(s, from).is_prefix_of(flatten_lines(s, to)),
    decreases to - from,
{
    if from < to {
        flatten_lines_prefix(s, from, to - 1);
        assert(flatten_lines(s, to - 1).is_prefix_of(flatten_lines(s, to)));
    }
}

pub assume_specification[ String::with_capacity ](capacity: usize) -> (s: String)
    ensures s@ == Seq::<char>::empty(),
;

pub open spec fn kebab(s: Seq<char>, lower: spec_fn(char) -> char, n: int) -> Seq<char>
    decreases n,
{
    if n <= 0 { Seq::empty() }
    else {
        let c = s[n - 1];
        let stem = kebab(s, lower, n - 1);
        let piece = if n > 1 && 'A' <= c <= 'Z' { seq!['-', lower(c)] } else { seq![lower(c)] };
        stem + piece
    }
}

} // verus!
